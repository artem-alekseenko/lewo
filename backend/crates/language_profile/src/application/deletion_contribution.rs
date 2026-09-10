//! Owner-scoped language-profile deletion contribution (FR-SEC-007, FR-OFF-011, ADR-0001,
//! ADR-0007, CL-001).
//!
//! A valid deletion instruction deletes the profile head and its `AccountBindingId` mapping
//! and deletes or atomically compact/de-identifies full `profile_operations` so a copied
//! binding cannot survive the CL-001 owner deletion deadline. Operation tombstones remain
//! as FR-OFF-011 non-reuse integrity state without binding. Persistence stays behind an
//! owner-scoped port: this layer never issues SQL, imports SQLx, or reads another owner's
//! rows. Lookup authority is [`ProductUserId`] only. Deliberate reuse of a previously stored
//! binding for another [`ProductUserId`] cannot be expressed here, and no permanent
//! deleted-binding registry is introduced.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::{ProfileAuditPolicy, ProfileDataActionOutcome};
use super::compact_operations::OperationTombstoneContribution;
use super::ports::profile_audit::{ProfileAuditCorrelationId, ProfileAuditError};

/// Owner-authenticated deletion instruction. Lookup authority is [`ProductUserId`] only.
///
/// `AccountBindingId` is deliberately absent: it is never deletion lookup authority, never
/// reassigned through this API, and never retained as a deleted-binding registry key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeletionContributionCommand {
    product_user_id: ProductUserId,
    correlation_id: Option<ProfileAuditCorrelationId>,
}

impl DeletionContributionCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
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
    pub const fn correlation_id(self) -> Option<ProfileAuditCorrelationId> {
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
/// Implementations MUST delete the profile head together with its `AccountBindingId`
/// mapping and delete or atomically compact/de-identify full operations so copied
/// `profile_operations.account_binding_id` does not survive the owner deletion deadline.
/// Retained tombstones MUST NOT carry binding. Retry MUST NOT restore removed values,
/// reassign the deleted binding to another owner, or invent a deleted-binding registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionCleanupOutcome {
    Cleaned,
    AlreadyCleaned,
    NotApplicable,
}

/// Owner-scoped cleanup snapshot returned by the deletion persistence port.
///
/// Tombstones are the only retained operation contribution. The type has no binding,
/// digest, key ID, payload, outbox body, or deleted-binding registry.
#[derive(Clone, PartialEq, Eq)]
pub struct LanguageProfileDeletionCleanup {
    outcome: DeletionCleanupOutcome,
    tombstones: Vec<OperationTombstoneContribution>,
}

impl LanguageProfileDeletionCleanup {
    #[must_use]
    pub fn new(
        outcome: DeletionCleanupOutcome,
        tombstones: Vec<OperationTombstoneContribution>,
    ) -> Self {
        Self {
            outcome,
            tombstones,
        }
    }

    #[must_use]
    pub const fn outcome(&self) -> DeletionCleanupOutcome {
        self.outcome
    }

    #[must_use]
    pub fn tombstones(&self) -> &[OperationTombstoneContribution] {
        &self.tombstones
    }
}

impl fmt::Debug for LanguageProfileDeletionCleanup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LanguageProfileDeletionCleanup")
            .field("outcome", &self.outcome)
            .field("tombstones", &self.tombstones)
            .finish()
    }
}

/// Owner-scoped persistence failures. Credential-safe: no binding, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LanguageProfileDeletionRepositoryError {
    #[error("language profile deletion repository is unavailable")]
    Unavailable,
    #[error("stored language profile deletion state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that applies one owner's language-profile deletion contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - delete that owner's profile head and its `AccountBindingId` mapping;
/// - delete LanguageSet history owned by that head;
/// - delete or atomically compact/de-identify full `profile_operations` so copied
///   `account_binding_id` does not survive the CL-001 30-day owner deletion deadline;
/// - retain only binding-free `operation_nonreuse_tombstones` required by FR-OFF-011;
/// - leave no binding in audit details, outbox payloads, or error details;
/// - never assign a previously stored binding to another [`ProductUserId`];
/// - never persist a permanent deleted-binding registry;
/// - never use `AccountBindingId` as owner lookup authority;
/// - treat a repeated instruction as success (idempotent).
#[async_trait]
pub trait LanguageProfileDeletionRepository: Send + Sync {
    async fn cleanup_and_deidentify(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError>;
}

/// Public result of one owner deletion contribution.
///
/// Binding cannot be represented here: the deleted head mapping is gone, full operations
/// no longer carry a copied binding, and tombstones never stored one.
#[derive(Clone, PartialEq, Eq)]
pub struct LanguageProfileDeletionContribution {
    outcome: ProfileDataActionOutcome,
    cleanup: DeletionCleanupOutcome,
    tombstones: Vec<OperationTombstoneContribution>,
}

impl LanguageProfileDeletionContribution {
    #[must_use]
    pub const fn outcome(&self) -> ProfileDataActionOutcome {
        self.outcome
    }

    #[must_use]
    pub const fn cleanup(&self) -> DeletionCleanupOutcome {
        self.cleanup
    }

    #[must_use]
    pub fn tombstones(&self) -> &[OperationTombstoneContribution] {
        &self.tombstones
    }
}

impl fmt::Debug for LanguageProfileDeletionContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LanguageProfileDeletionContribution")
            .field("outcome", &self.outcome)
            .field("cleanup", &self.cleanup)
            .field("tombstones", &self.tombstones)
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeletionContributionError {
    #[error("language profile deletion is unavailable")]
    Unavailable,
    #[error("stored language profile deletion state is invalid")]
    CorruptStoredState,
    #[error("language profile deletion audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Applies the module-owned deletion contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct DeletionContribution {
    repository: Arc<dyn LanguageProfileDeletionRepository>,
    audit_policy: ProfileAuditPolicy,
}

impl DeletionContribution {
    #[must_use]
    pub fn new(
        repository: Arc<dyn LanguageProfileDeletionRepository>,
        audit_policy: ProfileAuditPolicy,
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
    /// written into audit details, or retained as a reuse registry. A successful cleanup
    /// records a deletion action whose details cannot carry binding.
    pub async fn contribute(
        &self,
        command: DeletionContributionCommand,
    ) -> Result<LanguageProfileDeletionContribution, DeletionContributionError> {
        let cleanup = self
            .repository
            .cleanup_and_deidentify(command.product_user_id())
            .await
            .map_err(map_repository_error)?;
        assert_owner_scoped(command.product_user_id(), &cleanup)?;

        let outcome = contribution_outcome(cleanup.outcome());
        self.audit_policy
            .record_deletion_action(command.product_user_id(), command.correlation_id(), outcome)
            .await
            .map_err(map_audit_error)?;

        Ok(LanguageProfileDeletionContribution {
            outcome,
            cleanup: cleanup.outcome(),
            tombstones: cleanup.tombstones,
        })
    }
}

fn contribution_outcome(cleanup: DeletionCleanupOutcome) -> ProfileDataActionOutcome {
    match cleanup {
        DeletionCleanupOutcome::AlreadyCleaned | DeletionCleanupOutcome::NotApplicable => {
            ProfileDataActionOutcome::AlreadyApplied
        }
        DeletionCleanupOutcome::Cleaned => ProfileDataActionOutcome::Completed,
    }
}

fn assert_owner_scoped(
    requested: ProductUserId,
    cleanup: &LanguageProfileDeletionCleanup,
) -> Result<(), DeletionContributionError> {
    match cleanup.outcome() {
        DeletionCleanupOutcome::NotApplicable if !cleanup.tombstones().is_empty() => {
            return Err(DeletionContributionError::CorruptStoredState);
        }
        DeletionCleanupOutcome::NotApplicable
        | DeletionCleanupOutcome::Cleaned
        | DeletionCleanupOutcome::AlreadyCleaned => {}
    }
    if cleanup
        .tombstones()
        .iter()
        .any(|tombstone| tombstone.product_user_id() != requested)
    {
        return Err(DeletionContributionError::CorruptStoredState);
    }
    Ok(())
}

fn map_repository_error(
    error: LanguageProfileDeletionRepositoryError,
) -> DeletionContributionError {
    match error {
        LanguageProfileDeletionRepositoryError::Unavailable => {
            DeletionContributionError::Unavailable
        }
        LanguageProfileDeletionRepositoryError::CorruptStoredState => {
            DeletionContributionError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: ProfileAuditError) -> DeletionContributionError {
    match error {
        ProfileAuditError::Unavailable => DeletionContributionError::AuditPersistenceUnavailable,
        ProfileAuditError::InvalidRecord => DeletionContributionError::CorruptStoredState,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use shared_kernel::{AccountBindingId, ServerInstant};

    use super::super::authorize_profile_operation::ProfileOperationId;
    use super::super::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended,
    };
    use super::*;

    const OWNER_SEED: u8 = 0x11;
    const OTHER_SEED: u8 = 0x99;
    const BINDING_SEED: u8 = 0x21;
    const EXPIRED_AT_MICROS: i64 = 1_700_000_000_000_000;

    #[derive(Clone)]
    struct FakeDeletionRepository {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileDeletionRepository for FakeDeletionRepository {
        async fn cleanup_and_deidentify(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError>
        {
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.result.clone()
        }
    }

    struct RecordingAudit {
        records: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        result: Result<ProfileAuditAppended, ProfileAuditError>,
    }

    #[async_trait]
    impl ProfileAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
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

    fn other_id() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(OTHER_SEED))
    }

    fn leaked_binding() -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(BINDING_SEED))
            .expect("UUIDv4 binding")
    }

    fn correlation_id() -> ProfileAuditCorrelationId {
        ProfileAuditCorrelationId::from_bytes(uuid_bytes(0x31))
    }

    fn command() -> DeletionContributionCommand {
        DeletionContributionCommand::new(owner_id(), Some(correlation_id()))
    }

    fn tombstone_for(product_user_id: ProductUserId) -> OperationTombstoneContribution {
        OperationTombstoneContribution::new(
            product_user_id,
            ProfileOperationId::from_bytes(uuid_bytes(0x61)),
            ServerInstant::from_unix_micros(EXPIRED_AT_MICROS),
        )
    }

    struct Harness {
        service: DeletionContribution,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
    }

    fn service(
        result: Result<LanguageProfileDeletionCleanup, LanguageProfileDeletionRepositoryError>,
        audit_result: Result<ProfileAuditAppended, ProfileAuditError>,
    ) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeDeletionRepository {
            seen: Arc::clone(&seen),
            result,
        });
        let audit_policy = ProfileAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::clone(&audits),
                result: audit_result,
            }),
            "profile-audit-v1",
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

    fn assert_audit_has_no_binding(records: &[AppendProfileAuditRecord]) {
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
    fn contribute_deletes_head_mapping_compacts_operations_and_audits_without_binding() {
        let cleanup = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::Cleaned,
            vec![tombstone_for(owner_id())],
        );
        let harness = service(Ok(cleanup.clone()), Ok(ProfileAuditAppended));

        let contribution = ready(harness.service.contribute(command())).expect("deleted");

        assert_eq!(contribution.outcome(), ProfileDataActionOutcome::Completed);
        assert_eq!(contribution.cleanup(), DeletionCleanupOutcome::Cleaned);
        assert_eq!(contribution.tombstones(), cleanup.tombstones());
        assert_eq!(contribution.tombstones()[0].product_user_id(), owner_id());
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );

        let records = harness.audits.lock().expect("audits lock");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "data_deletion");
        assert_eq!(records[0].reason.as_str(), "owner_deletion");
        assert_eq!(records[0].outcome.as_str(), "completed");
        assert_eq!(records[0].product_user_id, Some(owner_id()));
        assert_eq!(records[0].correlation_id, Some(correlation_id()));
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
        let cleanup = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::AlreadyCleaned,
            vec![tombstone_for(owner_id())],
        );
        let harness = service(Ok(cleanup), Ok(ProfileAuditAppended));

        let contribution = ready(harness.service.contribute(command())).expect("already cleaned");

        assert_eq!(
            contribution.outcome(),
            ProfileDataActionOutcome::AlreadyApplied
        );
        assert_eq!(
            contribution.cleanup(),
            DeletionCleanupOutcome::AlreadyCleaned
        );
        assert_eq!(contribution.tombstones().len(), 1);
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0]
                .outcome
                .as_str(),
            "already_applied"
        );
        assert_audit_has_no_binding(&harness.audits.lock().expect("audits lock"));
    }

    #[test]
    fn unknown_owner_is_non_enumerating_already_applied() {
        let cleanup =
            LanguageProfileDeletionCleanup::new(DeletionCleanupOutcome::NotApplicable, Vec::new());
        let harness = service(Ok(cleanup), Ok(ProfileAuditAppended));

        let contribution = ready(harness.service.contribute(command())).expect("unknown owner");

        assert_eq!(
            contribution.outcome(),
            ProfileDataActionOutcome::AlreadyApplied
        );
        assert_eq!(
            contribution.cleanup(),
            DeletionCleanupOutcome::NotApplicable
        );
        assert!(contribution.tombstones().is_empty());
        assert_eq!(
            harness.audits.lock().expect("audits lock")[0]
                .outcome
                .as_str(),
            "already_applied"
        );
    }

    #[test]
    fn tombstones_have_no_binding_and_are_still_owner_scoped() {
        let tombstone = tombstone_for(owner_id());
        let rendered = format!("{tombstone:?}");

        assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
        assert!(!rendered.contains("AccountBindingId"));
        assert!(!rendered.contains(&leaked_binding().to_canonical_uuid_text()));
        assert_eq!(tombstone.product_user_id(), owner_id());
    }

    #[test]
    fn unknown_owner_cannot_claim_retained_tombstones() {
        let mixed = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::NotApplicable,
            vec![tombstone_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn foreign_tombstone_fails_closed_without_audit() {
        let mixed = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::Cleaned,
            vec![tombstone_for(other_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(DeletionContributionError::CorruptStoredState)
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn unavailable_repository_fails_closed_without_audit() {
        let harness = service(
            Err(LanguageProfileDeletionRepositoryError::Unavailable),
            Ok(ProfileAuditAppended),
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
    fn unavailable_deletion_audit_fails_closed_after_cleanup() {
        let cleanup = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::Cleaned,
            vec![tombstone_for(owner_id())],
        );
        let harness = service(Ok(cleanup), Err(ProfileAuditError::Unavailable));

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
    fn command_and_cleanup_surface_cannot_carry_or_reassign_a_binding() {
        let cleanup = LanguageProfileDeletionCleanup::new(
            DeletionCleanupOutcome::Cleaned,
            vec![tombstone_for(owner_id())],
        );
        let contribution = LanguageProfileDeletionContribution {
            outcome: ProfileDataActionOutcome::Completed,
            cleanup: DeletionCleanupOutcome::Cleaned,
            tombstones: cleanup.tombstones().to_vec(),
        };
        let leaked = leaked_binding().to_canonical_uuid_text();
        let rendered = format!(
            "{:?} {:?} {:?} {:?} {:?}",
            command(),
            cleanup,
            contribution,
            DeletionContributionError::Unavailable,
            LanguageProfileDeletionRepositoryError::CorruptStoredState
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
