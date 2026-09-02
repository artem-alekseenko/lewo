//! Operation-compaction use case (CL-001, FR-OFF-011, FR-SEC-005, ADR-0007).
//!
//! Eligible full operation rows are replaced with the minimum active-account integrity
//! record. The application surface cannot carry `AccountBindingId`, digest, key ID,
//! normalized choices, result payload, or session/document/correlation identifiers, so
//! those values cannot transfer into the tombstone or into compaction audit details.
//! Owner and original expiry are preserved. After compaction the operation ID still never
//! becomes new, and no digest verification runs. The resulting owner-scoped tombstone is
//! the personal-data contribution later export and deletion consume.
//!
//! Eligibility uses authoritative server time minus the configured full-operation
//! retention horizon (CL-001 90-day analytics/dedup default). The persistence port must
//! apply that cutoff atomically and idempotently.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerClock, ServerInstant};
use thiserror::Error;

use super::audit_policy::{ProfileAuditPolicy, ProfileCompactionOutcome};
use super::authorize_profile_operation::ProfileOperationId;
use super::ports::profile_audit::{ProfileAuditError, ProfileAuditOperationId};

/// Approved CL-001 onboarding analytics/deduplication retention used as the default
/// full-operation compaction horizon. Composition supplies the centrally configured value.
pub const DEFAULT_FULL_OPERATION_RETENTION_MICROS: i64 = 90 * 24 * 60 * 60 * 1_000_000;

/// Owner-authenticated compaction request. Binding, digest, payload, and correlation
/// identifiers are deliberately absent and cannot be supplied as authority or tombstone
/// content.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CompactOperationCommand {
    product_user_id: ProductUserId,
    operation_id: ProfileOperationId,
}

impl CompactOperationCommand {
    #[must_use]
    pub const fn new(product_user_id: ProductUserId, operation_id: ProfileOperationId) -> Self {
        Self {
            product_user_id,
            operation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ProfileOperationId {
        self.operation_id
    }

    fn audit_operation_id(self) -> ProfileAuditOperationId {
        ProfileAuditOperationId::from_bytes(self.operation_id.as_bytes())
    }
}

impl fmt::Debug for CompactOperationCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompactOperationCommand")
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// Minimal active-account integrity record retained after compaction.
///
/// Export and deletion participate through these owner-scoped fields only. The type has
/// no binding, digest, key ID, language choices, result payload, or session/document/
/// correlation identifiers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OperationTombstoneContribution {
    product_user_id: ProductUserId,
    operation_id: ProfileOperationId,
    expired_at: ServerInstant,
}

impl OperationTombstoneContribution {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        operation_id: ProfileOperationId,
        expired_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            operation_id,
            expired_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ProfileOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn expired_at(self) -> ServerInstant {
        self.expired_at
    }
}

impl fmt::Debug for OperationTombstoneContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OperationTombstoneContribution")
            .field("identifiers", &"REDACTED")
            .field("expired_at", &self.expired_at)
            .finish()
    }
}

/// Persistence result of one atomic compaction attempt. Digest verification is forbidden
/// on this path; implementations copy owner and original expiry only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PersistedOperationCompaction {
    Compacted(OperationTombstoneContribution),
    AlreadyCompacted(OperationTombstoneContribution),
    NotYetEligible,
}

impl PersistedOperationCompaction {
    fn outcome(self) -> ProfileCompactionOutcome {
        match self {
            Self::Compacted(_) => ProfileCompactionOutcome::Compacted,
            Self::AlreadyCompacted(_) => ProfileCompactionOutcome::AlreadyCompacted,
            Self::NotYetEligible => ProfileCompactionOutcome::NotYetEligible,
        }
    }

    fn tombstone(self) -> Option<OperationTombstoneContribution> {
        match self {
            Self::Compacted(contribution) | Self::AlreadyCompacted(contribution) => {
                Some(contribution)
            }
            Self::NotYetEligible => None,
        }
    }
}

impl fmt::Debug for PersistedOperationCompaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compacted(contribution) => formatter
                .debug_tuple("Compacted")
                .field(contribution)
                .finish(),
            Self::AlreadyCompacted(contribution) => formatter
                .debug_tuple("AlreadyCompacted")
                .field(contribution)
                .finish(),
            Self::NotYetEligible => formatter.write_str("NotYetEligible"),
        }
    }
}

/// Bounded compaction persistence failures with no owner, binding, or payload details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OperationCompactionRepositoryError {
    #[error("operation compaction repository is unavailable")]
    Unavailable,
    #[error("profile operation was not found")]
    NotFound,
    #[error("operation compaction conflicted with existing state")]
    Conflict,
    #[error("stored operation compaction state is invalid")]
    CorruptStoredState,
}

/// Application-owned port for atomic, idempotent full-row → tombstone replacement.
///
/// Implementations MUST:
/// - insert `operation_id`, owner, and original `expired_at` only;
/// - drop copied binding, digest, key ID, normalized choices, result payload, and
///   session/document/correlation identifiers with the full row;
/// - refuse to compact an unexpired or not-yet-retained operation;
/// - perform no digest verification;
/// - keep the operation ID from becoming new while the account remains active.
#[async_trait]
pub trait OperationCompactionRepository: Send + Sync {
    async fn compact_to_tombstone(
        &self,
        command: CompactOperationCommand,
        eligible_before: ServerInstant,
    ) -> Result<PersistedOperationCompaction, OperationCompactionRepositoryError>;
}

/// Public result of one compaction attempt, including the export/deletion contribution
/// when a tombstone exists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CompactOperationResult {
    outcome: ProfileCompactionOutcome,
    tombstone: Option<OperationTombstoneContribution>,
}

impl CompactOperationResult {
    #[must_use]
    pub const fn outcome(self) -> ProfileCompactionOutcome {
        self.outcome
    }

    /// Owner-scoped tombstone contribution for export and deletion. Absent when the full
    /// row was not yet eligible. Never contains a binding.
    #[must_use]
    pub const fn tombstone(self) -> Option<OperationTombstoneContribution> {
        self.tombstone
    }
}

impl fmt::Debug for CompactOperationResult {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompactOperationResult")
            .field("outcome", &self.outcome)
            .field("tombstone", &self.tombstone)
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CompactOperationsError {
    #[error("operation compaction retention horizon is invalid")]
    InvalidRetentionHorizon,
    #[error("profile operation was not found")]
    ResourceNotFound,
    #[error("operation compaction conflicted with existing state")]
    Conflict,
    #[error("operation compaction is unavailable")]
    Unavailable,
    #[error("stored operation compaction state is invalid")]
    CorruptStoredState,
    #[error("operation compaction audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Atomically and idempotently replaces eligible full operations with non-reuse tombstones.
#[derive(Clone)]
pub struct CompactOperations {
    operations: Arc<dyn OperationCompactionRepository>,
    audit_policy: ProfileAuditPolicy,
    clock: Arc<dyn ServerClock + Send + Sync>,
    full_operation_retention_micros: i64,
}

impl CompactOperations {
    /// Build the use case. `full_operation_retention_micros` is the centrally configured
    /// CL-001 full-operation horizon; it must be strictly positive.
    pub fn new(
        operations: Arc<dyn OperationCompactionRepository>,
        audit_policy: ProfileAuditPolicy,
        clock: Arc<dyn ServerClock + Send + Sync>,
        full_operation_retention_micros: i64,
    ) -> Result<Self, CompactOperationsError> {
        if full_operation_retention_micros <= 0 {
            return Err(CompactOperationsError::InvalidRetentionHorizon);
        }
        Ok(Self {
            operations,
            audit_policy,
            clock,
            full_operation_retention_micros,
        })
    }

    /// Compact one owner-scoped operation using server time for the retention cutoff.
    ///
    /// Success always records a compaction audit without binding in the details. The
    /// audit is mandatory: if append fails after persistence, the call fails closed and
    /// an idempotent retry can audit `already_compacted`.
    pub async fn compact(
        &self,
        command: CompactOperationCommand,
    ) -> Result<CompactOperationResult, CompactOperationsError> {
        let eligible_before = self.eligible_before()?;
        let persisted = self
            .operations
            .compact_to_tombstone(command, eligible_before)
            .await
            .map_err(map_repository_error)?;
        if let Some(tombstone) = persisted.tombstone()
            && (tombstone.product_user_id() != command.product_user_id()
                || tombstone.operation_id() != command.operation_id())
        {
            return Err(CompactOperationsError::CorruptStoredState);
        }

        self.audit_policy
            .record_operation_compaction(
                command.product_user_id(),
                command.audit_operation_id(),
                None,
                persisted.outcome(),
            )
            .await
            .map_err(map_audit_error)?;

        Ok(CompactOperationResult {
            outcome: persisted.outcome(),
            tombstone: persisted.tombstone(),
        })
    }

    fn eligible_before(&self) -> Result<ServerInstant, CompactOperationsError> {
        self.clock
            .now()
            .as_unix_micros()
            .checked_sub(self.full_operation_retention_micros)
            .map(ServerInstant::from_unix_micros)
            .ok_or(CompactOperationsError::Unavailable)
    }
}

fn map_repository_error(error: OperationCompactionRepositoryError) -> CompactOperationsError {
    match error {
        OperationCompactionRepositoryError::Unavailable => CompactOperationsError::Unavailable,
        OperationCompactionRepositoryError::NotFound => CompactOperationsError::ResourceNotFound,
        OperationCompactionRepositoryError::Conflict => CompactOperationsError::Conflict,
        OperationCompactionRepositoryError::CorruptStoredState => {
            CompactOperationsError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: ProfileAuditError) -> CompactOperationsError {
    match error {
        ProfileAuditError::Unavailable => CompactOperationsError::AuditPersistenceUnavailable,
        ProfileAuditError::InvalidRecord => CompactOperationsError::CorruptStoredState,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::super::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended,
    };
    use super::*;

    const NOW_MICROS: i64 = 200 * 24 * 60 * 60 * 1_000_000;
    const ORIGINAL_EXPIRY_MICROS: i64 = NOW_MICROS - 93 * 24 * 60 * 60 * 1_000_000;

    #[derive(Clone)]
    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    #[derive(Clone)]
    struct FakeOperations {
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<(CompactOperationCommand, ServerInstant)>>>,
        result: Result<PersistedOperationCompaction, OperationCompactionRepositoryError>,
    }

    #[async_trait]
    impl OperationCompactionRepository for FakeOperations {
        async fn compact_to_tombstone(
            &self,
            command: CompactOperationCommand,
            eligible_before: ServerInstant,
        ) -> Result<PersistedOperationCompaction, OperationCompactionRepositoryError> {
            self.calls.lock().expect("calls lock").push("compact");
            self.seen
                .lock()
                .expect("seen lock")
                .push((command, eligible_before));
            self.result
        }
    }

    struct RecordingAudit {
        calls: Arc<Mutex<Vec<&'static str>>>,
        records: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        result: Result<ProfileAuditAppended, ProfileAuditError>,
    }

    #[async_trait]
    impl ProfileAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
            self.calls.lock().expect("calls lock").push("audit");
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    struct Harness {
        service: CompactOperations,
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<(CompactOperationCommand, ServerInstant)>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn command() -> CompactOperationCommand {
        CompactOperationCommand::new(
            ProductUserId::from_bytes(uuid_bytes(0x11)),
            ProfileOperationId::from_bytes(uuid_bytes(0x21)),
        )
    }

    fn contribution() -> OperationTombstoneContribution {
        let request = command();
        OperationTombstoneContribution::new(
            request.product_user_id(),
            request.operation_id(),
            ServerInstant::from_unix_micros(ORIGINAL_EXPIRY_MICROS),
        )
    }

    fn harness(
        persistence: Result<PersistedOperationCompaction, OperationCompactionRepositoryError>,
        audit_result: Result<ProfileAuditAppended, ProfileAuditError>,
    ) -> Harness {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let operations = Arc::new(FakeOperations {
            calls: Arc::clone(&calls),
            seen: Arc::clone(&seen),
            result: persistence,
        });
        let audit = Arc::new(RecordingAudit {
            calls: Arc::clone(&calls),
            records: Arc::clone(&audits),
            result: audit_result,
        });
        let policy = ProfileAuditPolicy::new(audit, "profile-audit-v1").expect("audit policy");
        let service = CompactOperations::new(
            operations,
            policy,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS))),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
        )
        .expect("compaction service");
        Harness {
            service,
            calls,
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
            Poll::Pending => panic!("in-memory compaction future unexpectedly pending"),
        }
    }

    fn expected_cutoff() -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS - DEFAULT_FULL_OPERATION_RETENTION_MICROS)
    }

    #[test]
    fn compact_uses_server_cutoff_replaces_full_row_and_audits_without_binding() {
        let harness = harness(
            Ok(PersistedOperationCompaction::Compacted(contribution())),
            Ok(ProfileAuditAppended),
        );
        let request = command();

        let result = ready(harness.service.compact(request)).expect("compacted");

        assert_eq!(result.outcome(), ProfileCompactionOutcome::Compacted);
        let tombstone = result.tombstone().expect("tombstone contribution");
        assert_eq!(tombstone.product_user_id(), request.product_user_id());
        assert_eq!(tombstone.operation_id(), request.operation_id());
        assert_eq!(
            tombstone.expired_at(),
            ServerInstant::from_unix_micros(ORIGINAL_EXPIRY_MICROS)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact", "audit"]
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [(request, expected_cutoff())]
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].category.as_str(), "operation_compaction");
        assert_eq!(audits[0].outcome.as_str(), "compacted");
        assert_eq!(audits[0].reason.as_str(), "retention_policy");
        assert_eq!(audits[0].product_user_id, Some(request.product_user_id()));
        assert_eq!(
            audits[0].operation_id.expect("operation audit").as_bytes(),
            request.operation_id().as_bytes()
        );
        assert_eq!(audits[0].correlation_id, None);
        assert_eq!(audits[0].details.len(), 1);
        assert_eq!(audits[0].details[0].key(), "retention_action");
        assert_eq!(audits[0].details[0].value().as_str(), "compact_operation");
    }

    #[test]
    fn compact_retry_is_idempotent_and_does_not_restore_removed_fields() {
        let harness = harness(
            Ok(PersistedOperationCompaction::AlreadyCompacted(
                contribution(),
            )),
            Ok(ProfileAuditAppended),
        );

        let result = ready(harness.service.compact(command())).expect("already compacted");

        assert_eq!(result.outcome(), ProfileCompactionOutcome::AlreadyCompacted);
        assert_eq!(
            result.tombstone().expect("retained tombstone").expired_at(),
            ServerInstant::from_unix_micros(ORIGINAL_EXPIRY_MICROS)
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].outcome.as_str(), "already_compacted");
        assert_eq!(audits[0].details[0].key(), "retention_action");
    }

    #[test]
    fn not_yet_eligible_operations_are_audited_and_leave_no_tombstone_contribution() {
        let harness = harness(
            Ok(PersistedOperationCompaction::NotYetEligible),
            Ok(ProfileAuditAppended),
        );

        let result = ready(harness.service.compact(command())).expect("not yet eligible");

        assert_eq!(result.outcome(), ProfileCompactionOutcome::NotYetEligible);
        assert_eq!(result.tombstone(), None);
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].outcome.as_str(), "not_yet_eligible");
    }

    #[test]
    fn unknown_or_foreign_operations_fail_closed_without_audit() {
        let harness = harness(
            Err(OperationCompactionRepositoryError::NotFound),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.compact(command())),
            Err(CompactOperationsError::ResourceNotFound)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact"]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn owner_mismatch_on_returned_tombstone_fails_closed_before_audit() {
        let mismatched = OperationTombstoneContribution::new(
            ProductUserId::from_bytes(uuid_bytes(0x99)),
            command().operation_id(),
            ServerInstant::from_unix_micros(ORIGINAL_EXPIRY_MICROS),
        );
        let harness = harness(
            Ok(PersistedOperationCompaction::Compacted(mismatched)),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.compact(command())),
            Err(CompactOperationsError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn mandatory_audit_failure_fails_closed_after_persistence() {
        let harness = harness(
            Ok(PersistedOperationCompaction::Compacted(contribution())),
            Err(ProfileAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.compact(command())),
            Err(CompactOperationsError::AuditPersistenceUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact", "audit"]
        );
    }

    #[test]
    fn zero_retention_horizon_is_rejected_at_construction() {
        let operations = Arc::new(FakeOperations {
            calls: Arc::new(Mutex::new(Vec::new())),
            seen: Arc::new(Mutex::new(Vec::new())),
            result: Ok(PersistedOperationCompaction::NotYetEligible),
        });
        let audit = Arc::new(RecordingAudit {
            calls: Arc::new(Mutex::new(Vec::new())),
            records: Arc::new(Mutex::new(Vec::new())),
            result: Ok(ProfileAuditAppended),
        });
        let policy = ProfileAuditPolicy::new(audit, "profile-audit-v1").expect("audit policy");
        assert_eq!(
            CompactOperations::new(
                operations,
                policy,
                Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS))),
                0,
            )
            .err(),
            Some(CompactOperationsError::InvalidRetentionHorizon)
        );
    }

    #[test]
    fn identifiers_and_tombstone_surface_remain_redacted_from_debug() {
        let request = command();
        let rendered = format!(
            "{:?} {:?} {:?}",
            request,
            contribution(),
            CompactOperationResult {
                outcome: ProfileCompactionOutcome::Compacted,
                tombstone: Some(contribution()),
            }
        );
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("correlation"));
    }
}
