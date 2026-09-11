//! Owner-scoped onboarding deletion contribution (FR-SEC-007, ADR-0001, ADR-0007, CL-001).
//!
//! A valid deletion instruction deletes or irreversibly de-identifies copied resolution
//! [`AccountBindingId`] together with the owner-owned screen-document resolution so the
//! copied binding cannot survive the CL-001 30-day active-store deadline (90-day backup).
//! Draft and compatibility-unavailable resolutions store no binding and are still
//! deleted as owner personal data. Persistence stays behind an owner-scoped port: this
//! layer never issues SQL, imports SQLx, or reads another owner's rows. Lookup authority
//! is [`ProductUserId`] only. Binding is never deletion lookup authority, never reassigned
//! through this API, never retained as a deleted-binding registry key, and never written
//! into retention or deletion audit details.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::{OnboardingAuditPolicy, OnboardingDataActionOutcome};
use super::ports::onboarding_audit::{OnboardingAuditCorrelationId, OnboardingAuditError};

/// Owner-authenticated deletion instruction. Lookup authority is [`ProductUserId`] only.
///
/// `AccountBindingId` is deliberately absent: it is never deletion lookup authority, never
/// reassigned through this API, and never retained as a deleted-binding registry key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeletionContributionCommand {
    product_user_id: ProductUserId,
    correlation_id: Option<OnboardingAuditCorrelationId>,
}

impl DeletionContributionCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
    ) -> Self {
        Self {
            product_user_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> Option<OnboardingAuditCorrelationId> {
        self.correlation_id
    }
}

impl fmt::Debug for DeletionContributionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeletionContributionCommand")
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// Idempotent cleanup/de-identification result for one owner.
///
/// Implementations MUST delete or irreversibly de-identify owner-owned screen-document
/// resolutions together with any copied `screen_document_resolutions.account_binding_id`
/// so that binding does not survive the CL-001 owner deletion deadline. Draft and
/// compatibility-unavailable rows have no stored binding and MUST still be removed as
/// owner personal data. Retry MUST NOT restore removed values, reassign a deleted
/// binding to another owner, or invent a deleted-binding registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionCleanupOutcome {
    Cleaned,
    AlreadyCleaned,
    NotApplicable,
}

/// Owner-scoped persistence failures. Credential-safe: no binding, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OnboardingDeletionRepositoryError {
    #[error("onboarding deletion repository is unavailable")]
    Unavailable,
    #[error("stored onboarding deletion state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that applies one owner's onboarding deletion contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - delete or irreversibly de-identify that owner's screen-document resolutions together
///   with any copied [`AccountBindingId`] (issued rows store binding; draft and
///   compatibility-unavailable rows store none);
/// - leave no binding in retention/deletion audit details, outbox payloads, or error
///   details;
/// - never assign a previously stored binding to another [`ProductUserId`];
/// - never persist a permanent deleted-binding registry;
/// - never use `AccountBindingId` as owner lookup authority;
/// - treat a repeated instruction as success (idempotent).
#[async_trait]
pub trait OnboardingDeletionRepository: Send + Sync {
    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError>;
}

/// Public result of one owner deletion contribution.
///
/// Binding cannot be represented here: issued resolution copies are gone with the
/// resolution row, and draft/compatibility rows never stored one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OnboardingDeletionContribution {
    outcome: OnboardingDataActionOutcome,
    cleanup: DeletionCleanupOutcome,
}

impl OnboardingDeletionContribution {
    #[must_use]
    pub const fn outcome(self) -> OnboardingDataActionOutcome {
        self.outcome
    }

    #[must_use]
    pub const fn cleanup(self) -> DeletionCleanupOutcome {
        self.cleanup
    }
}

impl fmt::Debug for OnboardingDeletionContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OnboardingDeletionContribution")
            .field("outcome", &self.outcome)
            .field("cleanup", &self.cleanup)
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeletionContributionError {
    #[error("onboarding deletion is unavailable")]
    Unavailable,
    #[error("stored onboarding deletion state is invalid")]
    CorruptStoredState,
    #[error("onboarding deletion audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Applies the module-owned deletion contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct DeletionContribution {
    repository: Arc<dyn OnboardingDeletionRepository>,
    audit_policy: OnboardingAuditPolicy,
}

impl DeletionContribution {
    #[must_use]
    pub fn new(
        repository: Arc<dyn OnboardingDeletionRepository>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            repository,
            audit_policy,
        }
    }

    /// Apply one owner's deletion instruction.
    ///
    /// Cleanup is idempotent. Unknown owners are indistinguishable from already-applied
    /// deletions (non-enumerating). Binding is never accepted as input, returned as output,
    /// written into retention or deletion audit details, or retained as a reuse registry.
    /// A successful cleanup records a deletion action whose details cannot carry binding
    /// and whose durable fact is unlinked (`product_user_id` omitted) so the
    /// deletion-action row cannot recreate the deleted owner's personal identifier.
    pub async fn contribute(
        &self,
        command: DeletionContributionCommand,
    ) -> Result<OnboardingDeletionContribution, DeletionContributionError> {
        let cleanup = self
            .repository
            .cleanup_and_deidentify(command.product_user_id())
            .await
            .map_err(map_repository_error)?;

        let outcome = contribution_outcome(cleanup);
        self.audit_policy
            .record_deletion_action(command.correlation_id(), outcome)
            .await
            .map_err(map_audit_error)?;

        Ok(OnboardingDeletionContribution { outcome, cleanup })
    }
}

fn contribution_outcome(cleanup: DeletionCleanupOutcome) -> OnboardingDataActionOutcome {
    match cleanup {
        DeletionCleanupOutcome::AlreadyCleaned | DeletionCleanupOutcome::NotApplicable => {
            OnboardingDataActionOutcome::AlreadyApplied
        }
        DeletionCleanupOutcome::Cleaned => OnboardingDataActionOutcome::Completed,
    }
}

fn map_repository_error(error: OnboardingDeletionRepositoryError) -> DeletionContributionError {
    match error {
        OnboardingDeletionRepositoryError::Unavailable => DeletionContributionError::Unavailable,
        OnboardingDeletionRepositoryError::CorruptStoredState => {
            DeletionContributionError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: OnboardingAuditError) -> DeletionContributionError {
    match error {
        OnboardingAuditError::Unavailable => DeletionContributionError::AuditPersistenceUnavailable,
        OnboardingAuditError::InvalidRecord => DeletionContributionError::CorruptStoredState,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use shared_kernel::AccountBindingId;

    use super::super::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
    };
    use super::*;

    const OWNER_SEED: u8 = 0x11;
    const BINDING_SEED: u8 = 0x21;

    #[derive(Clone)]
    struct FakeDeletionRepository {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError>,
    }

    #[async_trait]
    impl OnboardingDeletionRepository for FakeDeletionRepository {
        async fn cleanup_and_deidentify(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError> {
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.result
        }
    }

    struct RecordingAudit {
        records: Arc<Mutex<Vec<AppendOnboardingAuditRecord>>>,
        result: Result<OnboardingAuditAppended, OnboardingAuditError>,
    }

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn owner_id() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(OWNER_SEED))
    }

    fn leaked_binding() -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(BINDING_SEED))
            .expect("UUIDv4 binding")
    }

    fn correlation_id() -> OnboardingAuditCorrelationId {
        OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x31))
    }

    fn command() -> DeletionContributionCommand {
        DeletionContributionCommand::new(owner_id(), Some(correlation_id()))
    }

    struct Harness {
        service: DeletionContribution,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        audits: Arc<Mutex<Vec<AppendOnboardingAuditRecord>>>,
    }

    fn service(
        result: Result<DeletionCleanupOutcome, OnboardingDeletionRepositoryError>,
        audit_result: Result<OnboardingAuditAppended, OnboardingAuditError>,
    ) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeDeletionRepository {
            seen: Arc::clone(&seen),
            result,
        });
        let audit_policy = OnboardingAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::clone(&audits),
                result: audit_result,
            }),
            "onboarding-audit-v1",
        )
        .expect("audit policy");
        Harness {
            service: DeletionContribution::new(repository, audit_policy),
            seen,
            audits,
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory deletion future unexpectedly pending"),
        }
    }

    fn assert_audit_has_no_binding(records: &[AppendOnboardingAuditRecord]) {
        let leaked = leaked_binding().to_canonical_uuid_text();
        for record in records {
            assert!(record.details.iter().all(|detail| {
                detail.key() != "account_binding_id"
                    && detail.value().as_str() != leaked
                    && !detail.value().as_str().contains("account_binding")
            }));
            let rendered = format!("{record:?}");
            assert!(!rendered.contains(&leaked));
            assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
        }
    }

    #[test]
    fn contribute_deletes_resolution_binding_and_audits_without_binding() {
        let harness = service(
            Ok(DeletionCleanupOutcome::Cleaned),
            Ok(OnboardingAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("deleted");

        assert_eq!(
            contribution.outcome(),
            OnboardingDataActionOutcome::Completed
        );
        assert_eq!(contribution.cleanup(), DeletionCleanupOutcome::Cleaned);
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );

        let records = harness.audits.lock().expect("audits lock");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "data_deletion");
        assert_eq!(records[0].reason.as_str(), "owner_deletion");
        assert_eq!(records[0].outcome.as_str(), "completed");
        assert_eq!(records[0].product_user_id, None);
        assert_eq!(records[0].correlation_id, Some(correlation_id()));
        assert_eq!(records[0].document_id, None);
        assert_eq!(records[0].assignment_id, None);
        assert_eq!(records[0].details.len(), 1);
        assert_eq!(records[0].details[0].key(), "retention_action");
        assert_eq!(
            records[0].details[0].value().as_str(),
            "delete_or_deidentify"
        );
        assert_audit_has_no_binding(&records);
    }

    #[test]
    fn repeated_instruction_is_idempotent_and_already_applied() {
        let harness = service(
            Ok(DeletionCleanupOutcome::AlreadyCleaned),
            Ok(OnboardingAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("already cleaned");

        assert_eq!(
            contribution.outcome(),
            OnboardingDataActionOutcome::AlreadyApplied
        );
        assert_eq!(
            contribution.cleanup(),
            DeletionCleanupOutcome::AlreadyCleaned
        );
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0]
                .outcome
                .as_str(),
            "already_applied"
        );
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0].product_user_id,
            None
        );
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0].details[0]
                .value()
                .as_str(),
            "delete_or_deidentify"
        );
        assert_audit_has_no_binding(&harness.audits.lock().expect("audits lock"));
    }

    #[test]
    fn unknown_owner_is_non_enumerating_already_applied() {
        let harness = service(
            Ok(DeletionCleanupOutcome::NotApplicable),
            Ok(OnboardingAuditAppended),
        );

        let contribution = ready(harness.service.contribute(command())).expect("unknown owner");

        assert_eq!(
            contribution.outcome(),
            OnboardingDataActionOutcome::AlreadyApplied
        );
        assert_eq!(
            contribution.cleanup(),
            DeletionCleanupOutcome::NotApplicable
        );
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0]
                .outcome
                .as_str(),
            "already_applied"
        );
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0].product_user_id,
            None
        );
        assert_audit_has_no_binding(&harness.audits.lock().expect("audits lock"));
    }

    #[test]
    fn deletion_action_audit_leaves_no_product_user_id_link() {
        let cases = [
            DeletionCleanupOutcome::Cleaned,
            DeletionCleanupOutcome::AlreadyCleaned,
            DeletionCleanupOutcome::NotApplicable,
        ];
        for cleanup in cases {
            let harness = service(Ok(cleanup), Ok(OnboardingAuditAppended));
            ready(harness.service.contribute(command())).expect("deletion contribution");
            let records = harness.audits.lock().expect("audits lock");
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].product_user_id, None,
                "deletion-action audit must not recreate a ProductUserId link after cleanup"
            );
            assert_eq!(records[0].category.as_str(), "data_deletion");
            assert_eq!(records[0].reason.as_str(), "owner_deletion");
            assert_audit_has_no_binding(&records);
        }
    }

    #[test]
    fn retention_and_deletion_audit_builders_never_accept_binding_details() {
        let policy = OnboardingAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::new(Mutex::new(Vec::new())),
                result: Ok(OnboardingAuditAppended),
            }),
            "onboarding-audit-v1",
        )
        .expect("audit policy");
        let retention = policy
            .build_retention_action_record(
                owner_id(),
                Some(correlation_id()),
                OnboardingDataActionOutcome::Completed,
            )
            .expect("retention record");
        let deletion = policy
            .build_deletion_action_record(
                Some(correlation_id()),
                OnboardingDataActionOutcome::Completed,
            )
            .expect("deletion record");

        assert_eq!(retention.category.as_str(), "data_retention");
        assert_eq!(retention.reason.as_str(), "retention_policy");
        assert_eq!(retention.details[0].value().as_str(), "cleanup");
        assert_eq!(deletion.category.as_str(), "data_deletion");
        assert_eq!(deletion.reason.as_str(), "owner_deletion");
        assert_eq!(deletion.product_user_id, None);
        assert_eq!(retention.product_user_id, Some(owner_id()));
        assert_audit_has_no_binding(&[retention, deletion]);
    }

    #[test]
    fn unavailable_repository_fails_closed_without_audit() {
        let harness = service(
            Err(OnboardingDeletionRepositoryError::Unavailable),
            Ok(OnboardingAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::Unavailable)
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn corrupt_repository_state_fails_closed_without_audit() {
        let harness = service(
            Err(OnboardingDeletionRepositoryError::CorruptStoredState),
            Ok(OnboardingAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn unavailable_deletion_audit_fails_closed_after_cleanup() {
        let harness = service(
            Ok(DeletionCleanupOutcome::Cleaned),
            Err(OnboardingAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::AuditPersistenceUnavailable)
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
    }

    #[test]
    fn invalid_deletion_audit_record_fails_closed_after_cleanup() {
        let harness = service(
            Ok(DeletionCleanupOutcome::Cleaned),
            Err(OnboardingAuditError::InvalidRecord),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn command_and_cleanup_surface_cannot_carry_or_reassign_a_binding() {
        let contribution = OnboardingDeletionContribution {
            outcome: OnboardingDataActionOutcome::Completed,
            cleanup: DeletionCleanupOutcome::Cleaned,
        };
        let leaked = leaked_binding().to_canonical_uuid_text();
        let rendered = format!(
            "{:?} {:?} {:?} {:?} {:?}",
            command(),
            contribution,
            DeletionCleanupOutcome::Cleaned,
            DeletionContributionError::Unavailable,
            OnboardingDeletionRepositoryError::CorruptStoredState
        );

        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(&leaked));
        assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
        assert!(!rendered.contains("deleted-binding"));
        assert!(!rendered.contains("deleted_binding"));
        assert!(!rendered.contains("registry"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("hmac"));
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("11111111"));
    }
}
