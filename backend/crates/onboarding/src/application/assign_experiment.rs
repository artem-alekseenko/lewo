//! Sticky layout-experiment assignment (FR-EXP-004, FR-EXP-005).
//!
//! Confirmed adult eligibility is the only assignable state. Ineligible, unknown, and
//! unavailable adult decisions return guided onboarding without creating or delivering an
//! assignment (RISK-009/020). Assignment is SHA-256 over the length-prefixed
//! `ProductUserId`, experiment ID, experiment version, and assignment-rule version,
//! mapped to buckets `0..=9999` and the persisted 50/50 weights. A stored version-1 row
//! is never recomputed. Assignment is not exposure (RISK-007).
//!
//! Adult eligibility is accepted as a typed command input from identity resolution
//! (T087). This module does not import `identity_access`. Feature enablement remains
//! a caller concern (FR-EXP-001). New assignment persistence and sticky reuse share
//! one repository operation that refuses unless the experiment is Active in that
//! same transaction, so a stop after the assignment-service snapshot cannot create
//! or deliver experimental assignment (T154, FR-EXP-015).

use std::fmt;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::{
    OnboardingAssignedVariant, OnboardingAuditPolicy, OnboardingGuidedFallbackReason,
};
use super::ports::assignment_repository::{
    EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
    ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
    ExperimentAssignmentVariant, PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
};
use super::ports::experiment_configuration_repository::{
    ExperimentConfiguration, ExperimentConfigurationRepository,
    ExperimentConfigurationRepositoryError, ExperimentVariantWeights,
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
};
use super::ports::onboarding_audit::{
    OnboardingAuditAssignmentId, OnboardingAuditCorrelationId, OnboardingAuditDocumentId,
    OnboardingAuditError,
};

/// Reviewed eligibility-policy version stored with a new sticky assignment.
pub const ADULT_ELIGIBILITY_POLICY_VERSION: &str = "adult-confirmed-v1";

const EXPERIMENT_VERSION_AUDIT: &str = "1";
const ASSIGNMENT_BUCKET_MODULUS: u64 = 10_000;

/// Independent adult experiment-eligibility input for assignment.
///
/// Only [`Self::Confirmed`] may receive an assignment. Every other state is guided
/// without assignment and never blocks ordinary onboarding (FR-EXP-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdultExperimentEligibility {
    Confirmed,
    Ineligible,
    Unknown,
    Unavailable,
}

impl AdultExperimentEligibility {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Ineligible => "ineligible",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn is_assignable(self) -> bool {
        matches!(self, Self::Confirmed)
    }

    #[must_use]
    pub const fn guided_fallback_reason(self) -> Option<OnboardingGuidedFallbackReason> {
        match self {
            Self::Confirmed => None,
            Self::Ineligible => Some(OnboardingGuidedFallbackReason::NotEligible),
            Self::Unknown => Some(OnboardingGuidedFallbackReason::EligibilityUnknown),
            Self::Unavailable => Some(OnboardingGuidedFallbackReason::EligibilityUnavailable),
        }
    }
}

/// Owner-authenticated assignment command.
///
/// Document and correlation identifiers are optional association keys for audit only.
/// They are never assignment authority and are never required to decide stickiness.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AssignExperimentCommand {
    product_user_id: ProductUserId,
    adult_eligibility: AdultExperimentEligibility,
    document_id: Option<OnboardingAuditDocumentId>,
    correlation_id: Option<OnboardingAuditCorrelationId>,
}

impl AssignExperimentCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        adult_eligibility: AdultExperimentEligibility,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
    ) -> Self {
        Self {
            product_user_id,
            adult_eligibility,
            document_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn adult_eligibility(self) -> AdultExperimentEligibility {
        self.adult_eligibility
    }

    #[must_use]
    pub const fn document_id(self) -> Option<OnboardingAuditDocumentId> {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> Option<OnboardingAuditCorrelationId> {
        self.correlation_id
    }
}

impl fmt::Debug for AssignExperimentCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AssignExperimentCommand")
            .field("product_user_id", &"REDACTED")
            .field("adult_eligibility", &self.adult_eligibility)
            .field("document_id", &self.document_id)
            .field("correlation_id", &self.correlation_id)
            .finish()
    }
}

/// Sticky assignment decision. Guided fallback never carries an assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignExperimentOutcome {
    Assigned(ExperimentAssignment),
    GuidedWithoutAssignment {
        reason: OnboardingGuidedFallbackReason,
    },
}

impl AssignExperimentOutcome {
    #[must_use]
    pub const fn assignment(&self) -> Option<&ExperimentAssignment> {
        match self {
            Self::Assigned(assignment) => Some(assignment),
            Self::GuidedWithoutAssignment { .. } => None,
        }
    }
}

/// Fail-closed assignment errors. Storage and owner details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AssignExperimentError {
    #[error("experiment assignment is unavailable")]
    Unavailable,
}

/// Coordinates sticky SHA-256 assignment and guided-without-assignment fallback.
#[derive(Clone)]
pub struct AssignExperiment {
    assignments: Arc<dyn ExperimentAssignmentRepository>,
    experiment_configuration: Arc<dyn ExperimentConfigurationRepository>,
    audit_policy: OnboardingAuditPolicy,
}

impl AssignExperiment {
    #[must_use]
    pub fn new(
        assignments: Arc<dyn ExperimentAssignmentRepository>,
        experiment_configuration: Arc<dyn ExperimentConfigurationRepository>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            assignments,
            experiment_configuration,
            audit_policy,
        }
    }

    /// Obtain or reuse the version-1 sticky assignment, or return guided fallback.
    #[must_use = "assignment success or failure must be handled"]
    pub async fn assign(
        &self,
        command: AssignExperimentCommand,
    ) -> Result<AssignExperimentOutcome, AssignExperimentError> {
        if let Some(reason) = command.adult_eligibility.guided_fallback_reason() {
            return self.record_guided_fallback(command, reason).await;
        }

        let configuration = self
            .experiment_configuration
            .load_language_profile_onboarding_experiment()
            .await
            .map_err(map_configuration_repository_error)?
            .ok_or(AssignExperimentError::Unavailable)?;
        if !configuration.lifecycle.is_active() {
            return self
                .record_guided_fallback(command, OnboardingGuidedFallbackReason::ExperimentInactive)
                .await;
        }

        self.persist_sticky_assignment(command, &configuration)
            .await
    }

    async fn persist_sticky_assignment(
        &self,
        command: AssignExperimentCommand,
        configuration: &ExperimentConfiguration,
    ) -> Result<AssignExperimentOutcome, AssignExperimentError> {
        let candidate = persist_command(&command, configuration)?;
        let outcome = self
            .assignments
            .persist_language_profile_onboarding_assignment(candidate)
            .await
            .map_err(map_assignment_repository_error)?;
        let assignment = match outcome {
            PersistExperimentAssignmentOutcome::Inserted(assignment)
            | PersistExperimentAssignmentOutcome::AlreadyPresent(assignment) => assignment,
            PersistExperimentAssignmentOutcome::ExperimentInactive => {
                return self
                    .record_guided_fallback(
                        command,
                        OnboardingGuidedFallbackReason::ExperimentInactive,
                    )
                    .await;
            }
        };
        self.record_assignment_audit(command, &assignment).await?;
        Ok(AssignExperimentOutcome::Assigned(assignment))
    }

    async fn record_guided_fallback(
        &self,
        command: AssignExperimentCommand,
        reason: OnboardingGuidedFallbackReason,
    ) -> Result<AssignExperimentOutcome, AssignExperimentError> {
        self.audit_policy
            .record_guided_fallback(
                command.product_user_id,
                command.document_id,
                command.correlation_id,
                reason,
            )
            .await
            .map_err(map_audit_error)?;
        Ok(AssignExperimentOutcome::GuidedWithoutAssignment { reason })
    }

    async fn record_assignment_audit(
        &self,
        command: AssignExperimentCommand,
        assignment: &ExperimentAssignment,
    ) -> Result<(), AssignExperimentError> {
        self.audit_policy
            .record_assignment(
                command.product_user_id,
                OnboardingAuditAssignmentId::from_bytes(assignment.assignment_id.as_bytes()),
                command.document_id,
                command.correlation_id,
                assigned_variant(assignment.variant),
                EXPERIMENT_VERSION_AUDIT,
            )
            .await
            .map_err(map_audit_error)
    }
}

fn persist_command(
    command: &AssignExperimentCommand,
    configuration: &ExperimentConfiguration,
) -> Result<PersistExperimentAssignment, AssignExperimentError> {
    let digest = assignment_digest(
        command.product_user_id,
        configuration.experiment_id.as_str(),
        configuration.experiment_version.as_i32(),
        configuration.assignment_rule_version.as_str(),
    );
    let bucket = bucket_from_digest(&digest);
    let variant = variant_from_bucket(bucket, configuration.weights);
    Ok(PersistExperimentAssignment::new(
        command.product_user_id,
        LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion,
        variant,
        ExperimentAssignmentBucket::try_from_stored(bucket)
            .map_err(|_| AssignExperimentError::Unavailable)?,
        configuration.assignment_rule_version.clone(),
        EligibilityPolicyVersion::try_from_stored(ADULT_ELIGIBILITY_POLICY_VERSION)
            .map_err(|_| AssignExperimentError::Unavailable)?,
    ))
}

/// SHA-256 over length-prefixed ProductUserId, experiment ID, version, and rule version.
fn assignment_digest(
    product_user_id: ProductUserId,
    experiment_id: &str,
    experiment_version: i32,
    assignment_rule_version: &str,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    write_len_prefixed(&mut hasher, product_user_id.as_bytes());
    write_len_prefixed(&mut hasher, experiment_id.as_bytes());
    write_len_prefixed(&mut hasher, &experiment_version.to_be_bytes());
    write_len_prefixed(&mut hasher, assignment_rule_version.as_bytes());
    hasher.finalize().into()
}

fn write_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u32).to_be_bytes());
    hasher.update(bytes);
}

fn bucket_from_digest(digest: &[u8; 32]) -> i32 {
    let mut high = [0_u8; 8];
    high.copy_from_slice(&digest[..8]);
    i32::try_from(u64::from_be_bytes(high) % ASSIGNMENT_BUCKET_MODULUS)
        .expect("bucket modulo 10000 fits i32")
}

fn variant_from_bucket(
    bucket: i32,
    weights: ExperimentVariantWeights,
) -> ExperimentAssignmentVariant {
    if bucket < weights.guided_weight_bps() {
        ExperimentAssignmentVariant::Guided
    } else {
        ExperimentAssignmentVariant::Compact
    }
}

fn assigned_variant(variant: ExperimentAssignmentVariant) -> OnboardingAssignedVariant {
    match variant {
        ExperimentAssignmentVariant::Guided => OnboardingAssignedVariant::Guided,
        ExperimentAssignmentVariant::Compact => OnboardingAssignedVariant::Compact,
    }
}

fn map_assignment_repository_error(
    _error: ExperimentAssignmentRepositoryError,
) -> AssignExperimentError {
    AssignExperimentError::Unavailable
}

fn map_configuration_repository_error(
    _error: ExperimentConfigurationRepositoryError,
) -> AssignExperimentError {
    AssignExperimentError::Unavailable
}

fn map_audit_error(error: OnboardingAuditError) -> AssignExperimentError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            AssignExperimentError::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::ports::assignment_repository::ExperimentAssignmentId;
    use crate::application::ports::experiment_configuration_repository::{
        AssignmentRuleVersion, ExperimentLifecycle, ExperimentOutcomeWindow,
        ExperimentReviewWindow, ExperimentStopReason, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, OUTCOME_WINDOW, REVIEW_WINDOW,
        TOTAL_WEIGHT_BPS,
    };
    use crate::application::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
    };

    struct MemoryAssignments {
        rows: Mutex<HashMap<[u8; 16], ExperimentAssignment>>,
        load_calls: Mutex<u32>,
        persist_calls: Mutex<u32>,
        load_error: Mutex<Option<ExperimentAssignmentRepositoryError>>,
        persist_error: Mutex<Option<ExperimentAssignmentRepositoryError>>,
        next_id: Mutex<u8>,
        persist_configuration: Mutex<Option<Arc<MemoryExperimentConfig>>>,
        before_persist: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    }

    impl MemoryAssignments {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                load_calls: Mutex::new(0),
                persist_calls: Mutex::new(0),
                load_error: Mutex::new(None),
                persist_error: Mutex::new(None),
                next_id: Mutex::new(0x30),
                persist_configuration: Mutex::new(None),
                before_persist: Mutex::new(None),
            })
        }

        fn gate_persist_on(&self, configuration: Arc<MemoryExperimentConfig>) {
            *self
                .persist_configuration
                .lock()
                .expect("persist configuration") = Some(configuration);
        }

        fn before_persist(&self, hook: impl Fn() + Send + Sync + 'static) {
            *self.before_persist.lock().expect("before persist") = Some(Arc::new(hook));
        }
    }

    #[async_trait]
    impl ExperimentAssignmentRepository for MemoryAssignments {
        async fn load_language_profile_onboarding_assignment(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
            *self.load_calls.lock().expect("load calls") += 1;
            if let Some(error) = *self.load_error.lock().expect("load error") {
                return Err(error);
            }
            Ok(self
                .rows
                .lock()
                .expect("rows")
                .get(product_user_id.as_bytes())
                .cloned())
        }

        async fn persist_language_profile_onboarding_assignment(
            &self,
            command: PersistExperimentAssignment,
        ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError>
        {
            *self.persist_calls.lock().expect("persist calls") += 1;
            if let Some(hook) = self.before_persist.lock().expect("before persist").clone() {
                hook();
            }
            if let Some(error) = *self.persist_error.lock().expect("persist error") {
                return Err(error);
            }
            if let Some(configuration) = self
                .persist_configuration
                .lock()
                .expect("persist configuration")
                .clone()
            {
                let active = configuration
                    .configuration
                    .lock()
                    .expect("configuration")
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.lifecycle.is_active());
                if !active {
                    return Ok(PersistExperimentAssignmentOutcome::ExperimentInactive);
                }
            }
            let mut rows = self.rows.lock().expect("rows");
            if let Some(existing) = rows.get(command.product_user_id.as_bytes()).cloned() {
                return Ok(PersistExperimentAssignmentOutcome::AlreadyPresent(existing));
            }
            let mut next_id = self.next_id.lock().expect("next id");
            let assignment_id = ExperimentAssignmentId::from_bytes(uuid_bytes(*next_id));
            *next_id = next_id.saturating_add(1);
            let assignment = ExperimentAssignment::new(
                assignment_id,
                command.product_user_id,
                command.experiment_id,
                command.experiment_version,
                command.variant,
                command.bucket,
                command.assignment_rule_version.clone(),
                command.eligibility_policy_version.clone(),
                ServerInstant::from_unix_micros(1_700_000_000_000_000),
            );
            rows.insert(*command.product_user_id.as_bytes(), assignment.clone());
            Ok(PersistExperimentAssignmentOutcome::Inserted(assignment))
        }
    }

    struct MemoryExperimentConfig {
        configuration: Mutex<Option<ExperimentConfiguration>>,
        error: Mutex<Option<ExperimentConfigurationRepositoryError>>,
        load_calls: Mutex<u32>,
    }

    impl MemoryExperimentConfig {
        fn with(configuration: ExperimentConfiguration) -> Arc<Self> {
            Arc::new(Self {
                configuration: Mutex::new(Some(configuration)),
                error: Mutex::new(None),
                load_calls: Mutex::new(0),
            })
        }

        fn replace(&self, configuration: ExperimentConfiguration) {
            *self.configuration.lock().expect("configuration") = Some(configuration);
        }

        fn missing() -> Arc<Self> {
            Arc::new(Self {
                configuration: Mutex::new(None),
                error: Mutex::new(None),
                load_calls: Mutex::new(0),
            })
        }
    }

    #[async_trait]
    impl ExperimentConfigurationRepository for MemoryExperimentConfig {
        async fn load_language_profile_onboarding_experiment(
            &self,
        ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>
        {
            *self.load_calls.lock().expect("config loads") += 1;
            if let Some(error) = *self.error.lock().expect("config error") {
                return Err(error);
            }
            Ok(self.configuration.lock().expect("configuration").clone())
        }
    }

    struct RecordingAudit {
        records: Mutex<Vec<AppendOnboardingAuditRecord>>,
        error: Mutex<Option<OnboardingAuditError>>,
    }

    impl RecordingAudit {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                records: Mutex::new(Vec::new()),
                error: Mutex::new(None),
            })
        }
    }

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            if let Some(error) = *self.error.lock().expect("audit error") {
                return Err(error);
            }
            self.records.lock().expect("records").push(record);
            Ok(OnboardingAuditAppended)
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x11))
    }

    fn other_owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x12))
    }

    fn document() -> OnboardingAuditDocumentId {
        OnboardingAuditDocumentId::from_bytes(uuid_bytes(0x41))
    }

    fn correlation() -> OnboardingAuditCorrelationId {
        OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x51))
    }

    fn rule_version() -> AssignmentRuleVersion {
        AssignmentRuleVersion::try_from_stored("layout-v1").expect("reviewed rule version")
    }

    fn reviewed_configuration() -> ExperimentConfiguration {
        configuration_with(ExperimentLifecycle::Active {
            started_at: ServerInstant::from_unix_micros(1),
        })
    }

    fn configuration_with(lifecycle: ExperimentLifecycle) -> ExperimentConfiguration {
        ExperimentConfiguration::new(
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            lifecycle,
            ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY,
            rule_version(),
            ExperimentOutcomeWindow::try_from_stored(OUTCOME_WINDOW).unwrap(),
            ExperimentReviewWindow::try_from_stored(REVIEW_WINDOW).unwrap(),
            ServerInstant::from_unix_micros(2),
        )
    }

    fn stopped_lifecycle() -> ExperimentLifecycle {
        ExperimentLifecycle::Stopped {
            started_at: ServerInstant::from_unix_micros(1),
            stopped_at: ServerInstant::from_unix_micros(2),
            stop_reason: ExperimentStopReason::try_from_stored("protection_regression")
                .expect("stop"),
        }
    }

    fn ended_lifecycle() -> ExperimentLifecycle {
        ExperimentLifecycle::Ended {
            started_at: ServerInstant::from_unix_micros(1),
            stopped_at: ServerInstant::from_unix_micros(2),
        }
    }

    fn command(adult: AdultExperimentEligibility) -> AssignExperimentCommand {
        AssignExperimentCommand::new(owner(), adult, Some(document()), Some(correlation()))
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory assignment future unexpectedly pending"),
        }
    }

    fn service(
        assignments: Arc<MemoryAssignments>,
        configuration: Arc<MemoryExperimentConfig>,
        audit: Arc<RecordingAudit>,
    ) -> AssignExperiment {
        assignments.gate_persist_on(configuration.clone());
        AssignExperiment::new(
            assignments,
            configuration,
            OnboardingAuditPolicy::new(audit, "onboarding-audit-v1").expect("policy"),
        )
    }

    fn detail_pairs(record: &AppendOnboardingAuditRecord) -> Vec<(&str, &str)> {
        record
            .details
            .iter()
            .map(|item| (item.key(), item.value().as_str()))
            .collect()
    }

    fn expected_bucket(product_user_id: ProductUserId, rule: &str) -> i32 {
        bucket_from_digest(&assignment_digest(
            product_user_id,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            rule,
        ))
    }

    #[test]
    fn confirmed_adult_persists_sha256_assignment_and_records_assignment_audit() {
        let assignments = MemoryAssignments::new();
        let audit = RecordingAudit::new();
        let result = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("assigned");

        let assigned = result.assignment().expect("assignment delivered");
        let bucket = expected_bucket(owner(), "layout-v1");
        assert_eq!(assigned.bucket.as_i32(), bucket);
        assert_eq!(
            assigned.variant,
            variant_from_bucket(bucket, ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY)
        );
        assert_eq!(
            assigned.eligibility_policy_version.as_str(),
            ADULT_ELIGIBILITY_POLICY_VERSION
        );
        assert_eq!(assigned.assignment_rule_version.as_str(), "layout-v1");
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);
        let records = audit.records.lock().expect("audit");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "assignment_decision");
        assert_eq!(records[0].outcome.as_str(), "assigned");
        assert_eq!(records[0].reason.as_str(), "sticky_assignment");
        assert_eq!(
            records[0].assignment_id,
            Some(OnboardingAuditAssignmentId::from_bytes(
                assigned.assignment_id.as_bytes()
            ))
        );
        assert_eq!(
            detail_pairs(&records[0])[0],
            ("assignment_decision", "assigned")
        );
        assert_eq!(
            detail_pairs(&records[0])[2],
            ("experiment_version", EXPERIMENT_VERSION_AUDIT)
        );
    }

    #[test]
    fn confirmed_adult_reuses_sticky_row_without_recompute() {
        let assignments = MemoryAssignments::new();
        let first_audit = RecordingAudit::new();
        let first = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                first_audit,
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("first assign");
        let first_assignment = first.assignment().expect("first").clone();

        let reuse_audit = RecordingAudit::new();
        let reused = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                reuse_audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("reuse");

        let reused_assignment = reused.assignment().expect("reused");
        assert_eq!(
            reused_assignment.assignment_id,
            first_assignment.assignment_id
        );
        assert_eq!(reused_assignment.variant, first_assignment.variant);
        assert_eq!(reused_assignment.bucket, first_assignment.bucket);
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 2);
        assert_eq!(*assignments.load_calls.lock().expect("load"), 0);
        assert_eq!(reuse_audit.records.lock().expect("audit").len(), 1);
        assert_eq!(
            reuse_audit.records.lock().expect("audit")[0]
                .outcome
                .as_str(),
            "assigned"
        );
    }

    #[test]
    fn non_confirmed_adult_is_guided_without_assignment_and_does_not_persist() {
        let cases = [
            (
                AdultExperimentEligibility::Ineligible,
                OnboardingGuidedFallbackReason::NotEligible,
                "not_eligible",
            ),
            (
                AdultExperimentEligibility::Unknown,
                OnboardingGuidedFallbackReason::EligibilityUnknown,
                "eligibility_unknown",
            ),
            (
                AdultExperimentEligibility::Unavailable,
                OnboardingGuidedFallbackReason::EligibilityUnavailable,
                "eligibility_unavailable",
            ),
        ];
        for (adult, reason, reason_text) in cases {
            let assignments = MemoryAssignments::new();
            let configuration = MemoryExperimentConfig::with(reviewed_configuration());
            let audit = RecordingAudit::new();
            let result = ready(
                service(assignments.clone(), configuration.clone(), audit.clone())
                    .assign(command(adult)),
            )
            .expect("guided fallback");

            assert_eq!(
                result,
                AssignExperimentOutcome::GuidedWithoutAssignment { reason }
            );
            assert!(result.assignment().is_none());
            assert_eq!(*assignments.persist_calls.lock().expect("persist"), 0);
            assert_eq!(*assignments.load_calls.lock().expect("load"), 0);
            assert_eq!(*configuration.load_calls.lock().expect("config"), 0);
            let records = audit.records.lock().expect("audit");
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].outcome.as_str(), "guided_without_assignment");
            assert_eq!(records[0].reason.as_str(), reason_text);
            assert_eq!(records[0].assignment_id, None);
            assert_eq!(
                detail_pairs(&records[0]),
                vec![
                    ("assignment_decision", "guided_without_assignment"),
                    ("fallback_kind", "guided"),
                ]
            );
        }
    }

    #[test]
    fn dormant_sticky_row_is_not_delivered_without_confirmed_eligibility() {
        let assignments = MemoryAssignments::new();
        let first_audit = RecordingAudit::new();
        ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                first_audit,
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("seed sticky row");
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);

        let fallback_audit = RecordingAudit::new();
        let result = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                fallback_audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Unknown)),
        )
        .expect("guided");

        assert!(result.assignment().is_none());
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);
        assert_eq!(
            fallback_audit.records.lock().expect("audit")[0]
                .outcome
                .as_str(),
            "guided_without_assignment"
        );
        assert_eq!(assignments.rows.lock().expect("rows").len(), 1);
    }

    #[test]
    fn assignment_digest_is_deterministic_and_depends_on_user_and_rule() {
        let first = assignment_digest(
            owner(),
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            "layout-v1",
        );
        let again = assignment_digest(
            owner(),
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            "layout-v1",
        );
        assert_eq!(first, again);
        assert_ne!(
            first,
            assignment_digest(
                other_owner(),
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
                "layout-v1",
            )
        );
        assert_ne!(
            first,
            assignment_digest(
                owner(),
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
                "layout-v2",
            )
        );
        assert_ne!(
            first,
            assignment_digest(
                owner(),
                "other-experiment",
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
                "layout-v1",
            )
        );
        assert_ne!(
            first,
            assignment_digest(
                owner(),
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
                2,
                "layout-v1"
            )
        );
        assert_eq!(
            i64::from(TOTAL_WEIGHT_BPS),
            ASSIGNMENT_BUCKET_MODULUS as i64
        );
        assert!(
            (0..=9_999).contains(&bucket_from_digest(&first)),
            "bucket must stay in 0..=9999"
        );
    }

    #[test]
    fn fifty_fifty_weights_split_buckets_at_five_thousand() {
        assert_eq!(
            variant_from_bucket(0, ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY),
            ExperimentAssignmentVariant::Guided
        );
        assert_eq!(
            variant_from_bucket(4_999, ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY),
            ExperimentAssignmentVariant::Guided
        );
        assert_eq!(
            variant_from_bucket(5_000, ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY),
            ExperimentAssignmentVariant::Compact
        );
        assert_eq!(
            variant_from_bucket(9_999, ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY),
            ExperimentAssignmentVariant::Compact
        );
    }

    #[test]
    fn inactive_lifecycle_does_not_create_assignment() {
        let cases = [
            ExperimentLifecycle::Draft,
            stopped_lifecycle(),
            ended_lifecycle(),
        ];
        for lifecycle in cases {
            let assignments = MemoryAssignments::new();
            let configuration = MemoryExperimentConfig::with(configuration_with(lifecycle));
            let audit = RecordingAudit::new();
            let result = ready(
                service(assignments.clone(), configuration.clone(), audit.clone())
                    .assign(command(AdultExperimentEligibility::Confirmed)),
            )
            .expect("guided without assignment");

            assert_eq!(
                result,
                AssignExperimentOutcome::GuidedWithoutAssignment {
                    reason: OnboardingGuidedFallbackReason::ExperimentInactive,
                }
            );
            assert_eq!(*assignments.persist_calls.lock().expect("persist"), 0);
            assert_eq!(assignments.rows.lock().expect("rows").len(), 0);
            assert_eq!(*configuration.load_calls.lock().expect("config"), 1);
            let records = audit.records.lock().expect("audit");
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].outcome.as_str(), "guided_without_assignment");
            assert_eq!(records[0].reason.as_str(), "experiment_inactive");
            assert_eq!(records[0].assignment_id, None);
        }
    }

    #[test]
    fn stopped_lifecycle_does_not_deliver_existing_assignment() {
        let assignments = MemoryAssignments::new();
        ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                RecordingAudit::new(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("seed sticky row");
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);

        let fallback_audit = RecordingAudit::new();
        let result = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(configuration_with(stopped_lifecycle())),
                fallback_audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("guided after stop");

        assert_eq!(
            result,
            AssignExperimentOutcome::GuidedWithoutAssignment {
                reason: OnboardingGuidedFallbackReason::ExperimentInactive,
            }
        );
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);
        assert_eq!(assignments.rows.lock().expect("rows").len(), 1);
        assert_eq!(
            fallback_audit.records.lock().expect("audit")[0]
                .outcome
                .as_str(),
            "guided_without_assignment"
        );
    }

    #[test]
    fn missing_experiment_configuration_fails_closed_without_assignment() {
        let assignments = MemoryAssignments::new();
        let audit = RecordingAudit::new();
        let error = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::missing(),
                audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect_err("missing config");
        assert_eq!(error, AssignExperimentError::Unavailable);
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 0);
        assert!(audit.records.lock().expect("audit").is_empty());
    }

    #[test]
    fn repository_unavailable_fails_closed_without_audit() {
        let assignments = MemoryAssignments::new();
        *assignments.persist_error.lock().expect("persist error") =
            Some(ExperimentAssignmentRepositoryError::Unavailable);
        let audit = RecordingAudit::new();
        let error = ready(
            service(
                assignments,
                MemoryExperimentConfig::with(reviewed_configuration()),
                audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect_err("unavailable");
        assert_eq!(error, AssignExperimentError::Unavailable);
        assert!(audit.records.lock().expect("audit").is_empty());
    }

    #[test]
    fn audit_failure_after_insert_fails_closed_and_leaves_sticky_row() {
        let assignments = MemoryAssignments::new();
        let audit = RecordingAudit::new();
        *audit.error.lock().expect("audit error") = Some(OnboardingAuditError::Unavailable);
        let error = ready(
            service(
                assignments.clone(),
                MemoryExperimentConfig::with(reviewed_configuration()),
                audit.clone(),
            )
            .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect_err("audit unavailable");
        assert_eq!(error, AssignExperimentError::Unavailable);
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);
        assert_eq!(assignments.rows.lock().expect("rows").len(), 1);
        assert!(audit.records.lock().expect("audit").is_empty());
    }

    #[test]
    fn stop_after_assignment_lifecycle_read_before_persist_does_not_create_assignment() {
        let assignments = MemoryAssignments::new();
        let configuration = MemoryExperimentConfig::with(reviewed_configuration());
        let audit = RecordingAudit::new();
        assignments.before_persist({
            let configuration = configuration.clone();
            move || {
                configuration.replace(configuration_with(stopped_lifecycle()));
            }
        });
        let result = ready(
            service(assignments.clone(), configuration.clone(), audit.clone())
                .assign(command(AdultExperimentEligibility::Confirmed)),
        )
        .expect("guided after stop");

        assert_eq!(
            result,
            AssignExperimentOutcome::GuidedWithoutAssignment {
                reason: OnboardingGuidedFallbackReason::ExperimentInactive,
            }
        );
        assert_eq!(*configuration.load_calls.lock().expect("config"), 1);
        assert_eq!(*assignments.persist_calls.lock().expect("persist"), 1);
        assert_eq!(assignments.rows.lock().expect("rows").len(), 0);
        let records = audit.records.lock().expect("audit");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].outcome.as_str(), "guided_without_assignment");
        assert_eq!(records[0].reason.as_str(), "experiment_inactive");
        assert_eq!(records[0].assignment_id, None);
    }

    #[test]
    fn command_debug_redacts_owner() {
        let rendered = format!("{:?}", command(AdultExperimentEligibility::Confirmed));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.to_ascii_lowercase().contains("11111111"));
        assert!(!rendered.contains("AccountBindingId"));
    }
}
