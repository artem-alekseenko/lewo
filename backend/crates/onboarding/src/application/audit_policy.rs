//! Central onboarding audit policy (FR-SEC-004, FR-SEC-005).
//!
//! This module translates onboarding application decisions into bounded audit records.
//! Use cases never assemble category, outcome, reason, or detail strings themselves.
//! The policy API accepts only typed outcomes, opaque audit identifiers, and bounded
//! rule/version strings. `AccountBindingId`, bearer tokens, raw external subjects,
//! trust material, and selected language values cannot enter the policy surface.

use std::sync::Arc;

use shared_kernel::ProductUserId;

use super::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAssignmentId,
    OnboardingAuditCorrelationId, OnboardingAuditDetail, OnboardingAuditDetailValue,
    OnboardingAuditDocumentId, OnboardingAuditError, OnboardingAuditLabel, OnboardingAuditVersion,
};

const CATEGORY_UNSAFE_SCREEN_FALLBACK: &str = "unsafe_screen_fallback";
const CATEGORY_ASSIGNMENT_DECISION: &str = "assignment_decision";
const CATEGORY_TIMING_EVIDENCE: &str = "timing_evidence";
const CATEGORY_EVENT_OWNERSHIP_DENIAL: &str = "event_ownership_denial";
const CATEGORY_EXPERIMENT_SAFETY_STOP: &str = "experiment_safety_stop";
const CATEGORY_DATA_RETENTION: &str = "data_retention";
const CATEGORY_DATA_EXPORT: &str = "data_export";
const CATEGORY_DATA_DELETION: &str = "data_deletion";

const OUTCOME_REJECTED: &str = "rejected";
const OUTCOME_ASSIGNED: &str = "assigned";
const OUTCOME_GUIDED_WITHOUT_ASSIGNMENT: &str = "guided_without_assignment";
const OUTCOME_DIAGNOSTIC_ONLY: &str = "diagnostic_only";
const OUTCOME_REUSED: &str = "reused";
const OUTCOME_STOPPED: &str = "stopped";

const REASON_COMPATIBILITY_UNAVAILABLE: &str = "compatibility_unavailable";
const REASON_STICKY_ASSIGNMENT: &str = "sticky_assignment";
const REASON_EVENT_IDENTIFIER_REUSED: &str = "event_identifier_reused";
const REASON_RETENTION_POLICY: &str = "retention_policy";
const REASON_OWNER_EXPORT: &str = "owner_export";
const REASON_OWNER_DELETION: &str = "owner_deletion";

const FALLBACK_GUIDED: &str = "guided";
const ASSIGNMENT_ASSIGNED: &str = "assigned";
const EXPERIMENT_DECISION_SAFETY_STOPPED: &str = "safety_stopped";
const RETENTION_CLEANUP: &str = "cleanup";
const RETENTION_EXPORT: &str = "export";
const RETENTION_DELETE_OR_DEIDENTIFY: &str = "delete_or_deidentify";

/// Closed capability-failure codes admitted to compatibility-failure audit details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingCompatibilityFailure {
    CapabilityMismatch,
    RequiredSectionUnsupported,
    ForbiddenActionOrValue,
}

impl OnboardingCompatibilityFailure {
    /// Stable bounded error code; never includes a selected language or binding.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CapabilityMismatch => "capability_mismatch",
            Self::RequiredSectionUnsupported => "required_section_unsupported",
            Self::ForbiddenActionOrValue => "forbidden_action",
        }
    }
}

/// Assigned experiment variant recorded as a bounded fallback kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingAssignedVariant {
    Guided,
    Compact,
}

impl OnboardingAssignedVariant {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guided => FALLBACK_GUIDED,
            Self::Compact => "compact",
        }
    }
}

/// Closed guided-without-assignment reasons from the v1 experiment-delivery contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingGuidedFallbackReason {
    NotEligible,
    EligibilityUnknown,
    EligibilityUnavailable,
    ClientIncompatible,
    ExistingProfile,
    ExcludedByPolicy,
    ExperimentInactive,
}

impl OnboardingGuidedFallbackReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotEligible => "not_eligible",
            Self::EligibilityUnknown => "eligibility_unknown",
            Self::EligibilityUnavailable => "eligibility_unavailable",
            Self::ClientIncompatible => "client_incompatible",
            Self::ExistingProfile => "existing_profile",
            Self::ExcludedByPolicy => "excluded_by_policy",
            Self::ExperimentInactive => "experiment_inactive",
        }
    }
}

/// Closed diagnostic-only timing-evidence rejection reasons from the v1 event contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingTimingRejection {
    AnchorInvalid,
    AnchorExpired,
    AnchorBindingMismatch,
    ElapsedOutOfRange,
    DerivedTimeInFuture,
    RetryWindowExceeded,
    ClockDiscontinuity,
    AssignmentNotFound,
    VariantMismatch,
}

impl OnboardingTimingRejection {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AnchorInvalid => "anchor_invalid",
            Self::AnchorExpired => "anchor_expired",
            Self::AnchorBindingMismatch => "anchor_binding_mismatch",
            Self::ElapsedOutOfRange => "elapsed_out_of_range",
            Self::DerivedTimeInFuture => "derived_time_in_future",
            Self::RetryWindowExceeded => "retry_window_exceeded",
            Self::ClockDiscontinuity => "clock_discontinuity",
            Self::AssignmentNotFound => "assignment_not_found",
            Self::VariantMismatch => "variant_mismatch",
        }
    }
}

/// First immutable ingestion result preserved when an event identifier is reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingEventResultKind {
    Recorded,
    Counted,
    DiagnosticOnly,
}

impl OnboardingEventResultKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::Counted => "counted",
            Self::DiagnosticOnly => OUTCOME_DIAGNOSTIC_ONLY,
        }
    }
}

/// Closed protection-regression classes that stop new experimental delivery (FR-EXP-014).
///
/// [`Self::ProtectionRegression`] is the analysis-engine aggregate when a confirmed
/// count is present without a more specific class (T175/T177).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingExperimentStopReason {
    PrivacyRegression,
    ConsentRegression,
    SecurityRegression,
    ChildSafetyRegression,
    PaymentRegression,
    AccessibilityRegression,
    ProtectionRegression,
}

impl OnboardingExperimentStopReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrivacyRegression => "privacy",
            Self::ConsentRegression => "consent",
            Self::SecurityRegression => "security",
            Self::ChildSafetyRegression => "child_safety",
            Self::PaymentRegression => "payment",
            Self::AccessibilityRegression => "accessibility",
            Self::ProtectionRegression => "protection_regression",
        }
    }
}

/// Bounded result of an owner-scoped retention, export, or deletion contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingDataActionOutcome {
    Completed,
    AlreadyApplied,
    Failed,
}

impl OnboardingDataActionOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::AlreadyApplied => "already_applied",
            Self::Failed => "failed",
        }
    }
}

/// Central translator from onboarding decisions to redaction-safe audit records.
#[derive(Clone)]
pub struct OnboardingAuditPolicy {
    audit: Arc<dyn OnboardingAudit>,
    rule_version: OnboardingAuditVersion,
}

impl OnboardingAuditPolicy {
    /// Build a policy bound to one append-only audit writer and audit-rule version.
    pub fn new(
        audit: Arc<dyn OnboardingAudit>,
        rule_version: &str,
    ) -> Result<Self, OnboardingAuditError> {
        Ok(Self {
            audit,
            rule_version: OnboardingAuditVersion::new(rule_version.to_owned())?,
        })
    }

    /// Record a compatibility failure that yields an unsafe-screen fallback.
    ///
    /// Never carries an assignment identifier or account binding: a compatibility
    /// failure authorizes no mutation and issues no public binding.
    pub async fn record_compatibility_failure(
        &self,
        product_user_id: ProductUserId,
        document_id: OnboardingAuditDocumentId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        failure: OnboardingCompatibilityFailure,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_compatibility_failure_record(
            product_user_id,
            document_id,
            correlation_id,
            failure,
        )?)
        .await
    }

    /// Build a compatibility-failure record for a caller-owned transaction.
    pub fn build_compatibility_failure_record(
        &self,
        product_user_id: ProductUserId,
        document_id: OnboardingAuditDocumentId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        failure: OnboardingCompatibilityFailure,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(OnboardingAuditDetail::ErrorCode, failure.as_str())?,
            detail(OnboardingAuditDetail::FallbackKind, FALLBACK_GUIDED)?,
        ];
        self.build_record(
            CATEGORY_UNSAFE_SCREEN_FALLBACK,
            OUTCOME_REJECTED,
            REASON_COMPATIBILITY_UNAVAILABLE,
            Some(product_user_id),
            Some(document_id),
            None,
            correlation_id,
            details,
        )
    }

    /// Record a sticky experiment assignment.
    pub async fn record_assignment(
        &self,
        product_user_id: ProductUserId,
        assignment_id: OnboardingAuditAssignmentId,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        variant: OnboardingAssignedVariant,
        experiment_version: &str,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_assignment_record(
            product_user_id,
            assignment_id,
            document_id,
            correlation_id,
            variant,
            experiment_version,
        )?)
        .await
    }

    /// Build an assignment record using only bounded variant and version metadata.
    pub fn build_assignment_record(
        &self,
        product_user_id: ProductUserId,
        assignment_id: OnboardingAuditAssignmentId,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        variant: OnboardingAssignedVariant,
        experiment_version: &str,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(
                OnboardingAuditDetail::AssignmentDecision,
                ASSIGNMENT_ASSIGNED,
            )?,
            detail(OnboardingAuditDetail::FallbackKind, variant.as_str())?,
            detail(OnboardingAuditDetail::ExperimentVersion, experiment_version)?,
        ];
        self.build_record(
            CATEGORY_ASSIGNMENT_DECISION,
            OUTCOME_ASSIGNED,
            REASON_STICKY_ASSIGNMENT,
            Some(product_user_id),
            document_id,
            Some(assignment_id),
            correlation_id,
            details,
        )
    }

    /// Record guided onboarding outside the experiment with no assignment.
    pub async fn record_guided_fallback(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        reason: OnboardingGuidedFallbackReason,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_guided_fallback_record(
            product_user_id,
            document_id,
            correlation_id,
            reason,
        )?)
        .await
    }

    /// Build a guided-without-assignment record; `assignment_id` is always absent.
    pub fn build_guided_fallback_record(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        reason: OnboardingGuidedFallbackReason,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(
                OnboardingAuditDetail::AssignmentDecision,
                OUTCOME_GUIDED_WITHOUT_ASSIGNMENT,
            )?,
            detail(OnboardingAuditDetail::FallbackKind, FALLBACK_GUIDED)?,
        ];
        self.build_record(
            CATEGORY_ASSIGNMENT_DECISION,
            OUTCOME_GUIDED_WITHOUT_ASSIGNMENT,
            reason.as_str(),
            Some(product_user_id),
            document_id,
            None,
            correlation_id,
            details,
        )
    }

    /// Record a timing-evidence rejection that stays diagnostic-only.
    pub async fn record_timing_evidence_rejection(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        assignment_id: Option<OnboardingAuditAssignmentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        rejection: OnboardingTimingRejection,
        timing_rule_version: &str,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_timing_evidence_rejection_record(
            product_user_id,
            document_id,
            assignment_id,
            correlation_id,
            rejection,
            timing_rule_version,
        )?)
        .await
    }

    /// Build a diagnostic-only timing-rejection record with a closed reason vocabulary.
    pub fn build_timing_evidence_rejection_record(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        assignment_id: Option<OnboardingAuditAssignmentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        rejection: OnboardingTimingRejection,
        timing_rule_version: &str,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(OnboardingAuditDetail::TimingMode, OUTCOME_DIAGNOSTIC_ONLY)?,
            detail(
                OnboardingAuditDetail::TimingRuleVersion,
                timing_rule_version,
            )?,
            detail(OnboardingAuditDetail::ErrorCode, rejection.as_str())?,
        ];
        self.build_record(
            CATEGORY_TIMING_EVIDENCE,
            OUTCOME_DIAGNOSTIC_ONLY,
            rejection.as_str(),
            Some(product_user_id),
            document_id,
            assignment_id,
            correlation_id,
            details,
        )
    }

    /// Record changed-payload reuse of an onboarding event identifier.
    pub async fn record_event_reuse(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        assignment_id: Option<OnboardingAuditAssignmentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        first_result: OnboardingEventResultKind,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_event_reuse_record(
            product_user_id,
            document_id,
            assignment_id,
            correlation_id,
            first_result,
        )?)
        .await
    }

    /// Build an event-identifier-reused record that preserves the first bounded result.
    pub fn build_event_reuse_record(
        &self,
        product_user_id: ProductUserId,
        document_id: Option<OnboardingAuditDocumentId>,
        assignment_id: Option<OnboardingAuditAssignmentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        first_result: OnboardingEventResultKind,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(OnboardingAuditDetail::EventResult, first_result.as_str())?,
            detail(
                OnboardingAuditDetail::ErrorCode,
                REASON_EVENT_IDENTIFIER_REUSED,
            )?,
        ];
        self.build_record(
            CATEGORY_EVENT_OWNERSHIP_DENIAL,
            OUTCOME_REUSED,
            REASON_EVENT_IDENTIFIER_REUSED,
            Some(product_user_id),
            document_id,
            assignment_id,
            correlation_id,
            details,
        )
    }

    /// Record an experiment safety stop that forces guided delivery without new assignments.
    pub async fn record_experiment_stop(
        &self,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        reason: OnboardingExperimentStopReason,
        experiment_version: &str,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_experiment_stop_record(
            correlation_id,
            reason,
            experiment_version,
        )?)
        .await
    }

    /// Build a safety-stop record with no owner or assignment identifiers.
    pub fn build_experiment_stop_record(
        &self,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        reason: OnboardingExperimentStopReason,
        experiment_version: &str,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![
            detail(
                OnboardingAuditDetail::ExperimentDecision,
                EXPERIMENT_DECISION_SAFETY_STOPPED,
            )?,
            detail(OnboardingAuditDetail::ExperimentVersion, experiment_version)?,
            detail(OnboardingAuditDetail::FallbackKind, FALLBACK_GUIDED)?,
        ];
        self.build_record(
            CATEGORY_EXPERIMENT_SAFETY_STOP,
            OUTCOME_STOPPED,
            reason.as_str(),
            None,
            None,
            None,
            correlation_id,
            details,
        )
    }

    /// Record an owner-scoped retention cleanup contribution.
    pub async fn record_retention_action(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_retention_action_record(
            product_user_id,
            correlation_id,
            outcome,
        )?)
        .await
    }

    /// Build a retention record with no copied account binding in its details.
    pub fn build_retention_action_record(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        self.build_data_action_record(
            CATEGORY_DATA_RETENTION,
            REASON_RETENTION_POLICY,
            RETENTION_CLEANUP,
            Some(product_user_id),
            correlation_id,
            outcome,
        )
    }

    /// Record an owner-scoped export contribution.
    ///
    /// Details carry only the bounded retention action `export`. Copied
    /// `AccountBindingId` values from issued screen resolutions cannot enter this
    /// record (FR-SEC-006, ADR-0007).
    pub async fn record_export_action(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_export_action_record(
            product_user_id,
            correlation_id,
            outcome,
        )?)
        .await
    }

    /// Build an export record with no copied account binding in its details.
    pub fn build_export_action_record(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        self.build_data_action_record(
            CATEGORY_DATA_EXPORT,
            REASON_OWNER_EXPORT,
            RETENTION_EXPORT,
            Some(product_user_id),
            correlation_id,
            outcome,
        )
    }

    /// Record an owner-scoped deletion or irreversible de-identification contribution.
    ///
    /// The durable fact is unlinked: `product_user_id` is omitted. Cleanup already
    /// removed personal audit links; appending a linked deletion-action row would
    /// recreate the deleted owner's identifier (FR-SEC-007, data-model Retention).
    pub async fn record_deletion_action(
        &self,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<(), OnboardingAuditError> {
        self.append_record(self.build_deletion_action_record(correlation_id, outcome)?)
            .await
    }

    /// Build a deletion record with no personal owner link, deleted values, or binding.
    pub fn build_deletion_action_record(
        &self,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        self.build_data_action_record(
            CATEGORY_DATA_DELETION,
            REASON_OWNER_DELETION,
            RETENTION_DELETE_OR_DEIDENTIFY,
            None,
            correlation_id,
            outcome,
        )
    }

    async fn append_record(
        &self,
        record: AppendOnboardingAuditRecord,
    ) -> Result<(), OnboardingAuditError> {
        self.audit.append(record).await.map(|_| ())
    }

    fn build_data_action_record(
        &self,
        category: &str,
        reason: &str,
        action: &str,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        outcome: OnboardingDataActionOutcome,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        let details = vec![detail(OnboardingAuditDetail::RetentionAction, action)?];
        self.build_record(
            category,
            outcome.as_str(),
            reason,
            product_user_id,
            None,
            None,
            correlation_id,
            details,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_record(
        &self,
        category: &str,
        outcome: &str,
        reason: &str,
        product_user_id: Option<ProductUserId>,
        document_id: Option<OnboardingAuditDocumentId>,
        assignment_id: Option<OnboardingAuditAssignmentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        details: Vec<OnboardingAuditDetail>,
    ) -> Result<AppendOnboardingAuditRecord, OnboardingAuditError> {
        Ok(AppendOnboardingAuditRecord {
            category: OnboardingAuditLabel::new(category.to_owned())?,
            outcome: OnboardingAuditLabel::new(outcome.to_owned())?,
            reason: OnboardingAuditLabel::new(reason.to_owned())?,
            product_user_id,
            document_id,
            assignment_id,
            correlation_id,
            rule_version: self.rule_version.clone(),
            details,
        })
    }
}

fn detail(
    constructor: fn(OnboardingAuditDetailValue) -> OnboardingAuditDetail,
    value: &str,
) -> Result<OnboardingAuditDetail, OnboardingAuditError> {
    Ok(constructor(OnboardingAuditDetailValue::new(
        value.to_owned(),
    )?))
}

#[cfg(test)]
mod tests {
    use super::super::ports::onboarding_audit::OnboardingAuditAppended;
    use super::*;

    struct UnusedAudit;

    #[async_trait::async_trait]
    impl OnboardingAudit for UnusedAudit {
        async fn append(
            &self,
            _record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            Ok(OnboardingAuditAppended)
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn policy() -> OnboardingAuditPolicy {
        OnboardingAuditPolicy::new(Arc::new(UnusedAudit), "onboarding-audit-v1")
            .expect("valid policy")
    }

    fn ids() -> (
        ProductUserId,
        OnboardingAuditDocumentId,
        OnboardingAuditAssignmentId,
        OnboardingAuditCorrelationId,
    ) {
        (
            ProductUserId::from_bytes(uuid_bytes(0x11)),
            OnboardingAuditDocumentId::from_bytes(uuid_bytes(0x21)),
            OnboardingAuditAssignmentId::from_bytes(uuid_bytes(0x22)),
            OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x23)),
        )
    }

    fn detail_pairs(record: &AppendOnboardingAuditRecord) -> Vec<(&str, &str)> {
        record
            .details
            .iter()
            .map(|item| (item.key(), item.value().as_str()))
            .collect()
    }

    fn assert_no_sensitive_detail_keys(record: &AppendOnboardingAuditRecord) {
        for detail in &record.details {
            let key = detail.key();
            assert_ne!(key, "account_binding_id");
            assert_ne!(key, "selected_language");
            assert_ne!(key, "bearer_token");
            assert_ne!(key, "external_subject");
        }
    }

    #[test]
    fn onboarding_audit_policy_builds_compatibility_failure_without_assignment() {
        let policy = policy();
        let (owner, document, _, correlation) = ids();
        let record = policy
            .build_compatibility_failure_record(
                owner,
                document,
                Some(correlation),
                OnboardingCompatibilityFailure::CapabilityMismatch,
            )
            .expect("compatibility record");
        assert_eq!(record.category.as_str(), "unsafe_screen_fallback");
        assert_eq!(record.outcome.as_str(), "rejected");
        assert_eq!(record.reason.as_str(), "compatibility_unavailable");
        assert_eq!(record.product_user_id, Some(owner));
        assert_eq!(record.document_id, Some(document));
        assert_eq!(record.assignment_id, None);
        assert_eq!(
            detail_pairs(&record),
            vec![
                ("error_code", "capability_mismatch"),
                ("fallback_kind", "guided"),
            ]
        );
        assert_no_sensitive_detail_keys(&record);
    }

    #[test]
    fn onboarding_audit_policy_builds_assignment_and_guided_fallback() {
        let policy = policy();
        let (owner, document, assignment, correlation) = ids();
        let assigned = policy
            .build_assignment_record(
                owner,
                assignment,
                Some(document),
                Some(correlation),
                OnboardingAssignedVariant::Compact,
                "1",
            )
            .expect("assignment record");
        assert_eq!(assigned.category.as_str(), "assignment_decision");
        assert_eq!(assigned.outcome.as_str(), "assigned");
        assert_eq!(assigned.reason.as_str(), "sticky_assignment");
        assert_eq!(assigned.assignment_id, Some(assignment));
        assert_eq!(
            detail_pairs(&assigned),
            vec![
                ("assignment_decision", "assigned"),
                ("fallback_kind", "compact"),
                ("experiment_version", "1"),
            ]
        );

        let fallback = policy
            .build_guided_fallback_record(
                owner,
                Some(document),
                Some(correlation),
                OnboardingGuidedFallbackReason::EligibilityUnknown,
            )
            .expect("guided fallback record");
        assert_eq!(fallback.category.as_str(), "assignment_decision");
        assert_eq!(fallback.outcome.as_str(), "guided_without_assignment");
        assert_eq!(fallback.reason.as_str(), "eligibility_unknown");
        assert_eq!(fallback.assignment_id, None);
        assert_eq!(
            detail_pairs(&fallback),
            vec![
                ("assignment_decision", "guided_without_assignment"),
                ("fallback_kind", "guided"),
            ]
        );
        assert_no_sensitive_detail_keys(&assigned);
        assert_no_sensitive_detail_keys(&fallback);
    }

    #[test]
    fn onboarding_audit_policy_timing_rejection_uses_closed_diagnostic_vocabulary() {
        let policy = policy();
        let (owner, document, assignment, correlation) = ids();
        let cases = [
            OnboardingTimingRejection::AnchorInvalid,
            OnboardingTimingRejection::AnchorExpired,
            OnboardingTimingRejection::AnchorBindingMismatch,
            OnboardingTimingRejection::ElapsedOutOfRange,
            OnboardingTimingRejection::DerivedTimeInFuture,
            OnboardingTimingRejection::RetryWindowExceeded,
            OnboardingTimingRejection::ClockDiscontinuity,
            OnboardingTimingRejection::AssignmentNotFound,
            OnboardingTimingRejection::VariantMismatch,
        ];
        for rejection in cases {
            let record = policy
                .build_timing_evidence_rejection_record(
                    owner,
                    Some(document),
                    Some(assignment),
                    Some(correlation),
                    rejection,
                    "timing-anchor-v1",
                )
                .expect("timing rejection record");
            assert_eq!(record.category.as_str(), "timing_evidence");
            assert_eq!(record.outcome.as_str(), "diagnostic_only");
            assert_eq!(record.reason.as_str(), rejection.as_str());
            assert_eq!(
                detail_pairs(&record),
                vec![
                    ("timing_mode", "diagnostic_only"),
                    ("timing_rule_version", "timing-anchor-v1"),
                    ("error_code", rejection.as_str()),
                ]
            );
            assert_no_sensitive_detail_keys(&record);
        }
    }

    #[test]
    fn onboarding_audit_policy_event_reuse_preserves_first_bounded_result() {
        let policy = policy();
        let (owner, document, assignment, correlation) = ids();
        let record = policy
            .build_event_reuse_record(
                owner,
                Some(document),
                Some(assignment),
                Some(correlation),
                OnboardingEventResultKind::Counted,
            )
            .expect("event reuse record");
        assert_eq!(record.category.as_str(), "event_ownership_denial");
        assert_eq!(record.outcome.as_str(), "reused");
        assert_eq!(record.reason.as_str(), "event_identifier_reused");
        assert_eq!(
            detail_pairs(&record),
            vec![
                ("event_result", "counted"),
                ("error_code", "event_identifier_reused"),
            ]
        );
        assert_no_sensitive_detail_keys(&record);
    }

    #[test]
    fn onboarding_audit_policy_experiment_stop_forces_guided_without_owner_or_assignment() {
        let policy = policy();
        let (_, _, _, correlation) = ids();
        let record = policy
            .build_experiment_stop_record(
                Some(correlation),
                OnboardingExperimentStopReason::AccessibilityRegression,
                "1",
            )
            .expect("experiment stop record");
        assert_eq!(record.category.as_str(), "experiment_safety_stop");
        assert_eq!(record.outcome.as_str(), "stopped");
        assert_eq!(record.reason.as_str(), "accessibility");
        assert_eq!(record.product_user_id, None);
        assert_eq!(record.document_id, None);
        assert_eq!(record.assignment_id, None);
        assert_eq!(
            detail_pairs(&record),
            vec![
                ("experiment_decision", "safety_stopped"),
                ("experiment_version", "1"),
                ("fallback_kind", "guided"),
            ]
        );
        assert_no_sensitive_detail_keys(&record);
    }

    #[test]
    fn onboarding_audit_policy_retention_export_and_deletion_never_carry_binding_or_payload() {
        let policy = policy();
        let (owner, _, _, correlation) = ids();
        let retention = policy
            .build_retention_action_record(
                owner,
                Some(correlation),
                OnboardingDataActionOutcome::Completed,
            )
            .expect("retention record");
        let export = policy
            .build_export_action_record(
                owner,
                Some(correlation),
                OnboardingDataActionOutcome::Completed,
            )
            .expect("export record");
        let deletion = policy
            .build_deletion_action_record(Some(correlation), OnboardingDataActionOutcome::Failed)
            .expect("deletion record");
        let already_applied = policy
            .build_deletion_action_record(
                Some(correlation),
                OnboardingDataActionOutcome::AlreadyApplied,
            )
            .expect("already-applied deletion record");
        assert_eq!(retention.category.as_str(), "data_retention");
        assert_eq!(retention.reason.as_str(), "retention_policy");
        assert_eq!(export.category.as_str(), "data_export");
        assert_eq!(export.reason.as_str(), "owner_export");
        assert_eq!(export.outcome.as_str(), "completed");
        assert_eq!(deletion.category.as_str(), "data_deletion");
        assert_eq!(deletion.reason.as_str(), "owner_deletion");
        assert_eq!(already_applied.outcome.as_str(), "already_applied");
        assert_eq!(
            OnboardingDataActionOutcome::AlreadyApplied.as_str(),
            "already_applied"
        );
        assert_eq!(retention.assignment_id, None);
        assert_eq!(export.assignment_id, None);
        assert_eq!(deletion.assignment_id, None);
        assert_eq!(retention.document_id, None);
        assert_eq!(export.document_id, None);
        assert_eq!(deletion.document_id, None);
        assert_eq!(retention.product_user_id, Some(owner));
        assert_eq!(export.product_user_id, Some(owner));
        assert_eq!(deletion.product_user_id, None);
        assert_eq!(already_applied.product_user_id, None);
        assert_eq!(
            detail_pairs(&retention),
            vec![("retention_action", "cleanup")]
        );
        assert_eq!(detail_pairs(&export), vec![("retention_action", "export")]);
        assert_eq!(
            detail_pairs(&deletion),
            vec![("retention_action", "delete_or_deidentify")]
        );
        assert_no_sensitive_detail_keys(&retention);
        assert_no_sensitive_detail_keys(&export);
        assert_no_sensitive_detail_keys(&deletion);
        assert_no_sensitive_detail_keys(&already_applied);
    }

    #[test]
    fn onboarding_audit_policy_rejects_invalid_rule_version() {
        assert!(matches!(
            OnboardingAuditPolicy::new(Arc::new(UnusedAudit), ""),
            Err(OnboardingAuditError::InvalidRecord)
        ));
    }
}
