//! Time-based language-profile cleanup application service (CL-001, FR-OFF-011, ADR-0001).
//!
//! This use case owns profile cleanup *rules*: the CL-001 90-day full-operation horizon
//! already defined by [`super::compact_operations`] (T107), the 365-day security-audit
//! horizon for facts recorded by [`super::audit_policy`] (T102), and that active
//! operations (`expires_at` after server `now`) stay uncompacted. Persistence is the
//! [`LanguageProfileRetentionRepository`] port — this layer never issues SQL, imports
//! SQLx, or looks up an owner. Batch compaction therefore does not call
//! [`super::compact_operations::CompactOperations`] or
//! [`super::compact_operations::OperationCompactionRepository`]: those surfaces require
//! `ProductUserId` and operation identity, which time-based retention must never return.
//! Account deletion remains on
//! [`super::deletion_contribution::DeletionContribution`]. This service never deletes
//! `operation_nonreuse_tombstones` (FR-OFF-011 while the account is active).

use std::fmt;
use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use super::ports::retention_repository::{
    LanguageProfileRetentionRepository, LanguageProfileRetentionRepositoryError,
    RetentionBatchOutcome,
};

pub use super::compact_operations::DEFAULT_FULL_OPERATION_RETENTION_MICROS;

/// Approved CL-001 security-audit retention used as the default profile-audit horizon.
/// Composition supplies the centrally configured value.
pub const DEFAULT_SECURITY_AUDIT_RETENTION_MICROS: i64 = 365 * 24 * 60 * 60 * 1_000_000;

/// Bounded, identifier-free instruction to run one language-profile cleanup batch.
///
/// The worker (composition) supplies only the batch size. No `ProductUserId`,
/// `AccountBindingId`, digest, or operation identity can be represented here, so they
/// cannot become lookup authority.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CleanupRetentionCommand {
    batch_limit: u32,
}

impl CleanupRetentionCommand {
    #[must_use]
    pub const fn new(batch_limit: u32) -> Self {
        Self { batch_limit }
    }

    #[must_use]
    pub const fn batch_limit(self) -> u32 {
        self.batch_limit
    }
}

impl fmt::Debug for CleanupRetentionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CleanupRetentionCommand")
            .field("batch_limit", &self.batch_limit)
            .finish()
    }
}

/// Identifier-free result of one language-profile cleanup batch.
///
/// Callers may observe counts only. Operation IDs, product-user IDs, bindings, and
/// other identifiers are never part of this surface. Tombstone rows are not deleted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LanguageProfileCleanupOutcome {
    compacted: RetentionBatchOutcome,
    audits: RetentionBatchOutcome,
}

impl LanguageProfileCleanupOutcome {
    #[must_use]
    pub const fn compacted(self) -> RetentionBatchOutcome {
        self.compacted
    }

    #[must_use]
    pub const fn audits(self) -> RetentionBatchOutcome {
        self.audits
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.compacted.is_empty() && self.audits.is_empty()
    }
}

impl fmt::Debug for LanguageProfileCleanupOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LanguageProfileCleanupOutcome")
            .field("operations_compacted", &self.compacted.deleted_count())
            .field("audits_deleted", &self.audits.deleted_count())
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CleanupRetentionError {
    #[error("language profile cleanup retention horizon is invalid")]
    InvalidRetentionHorizon,
    #[error("language profile cleanup batch limit is invalid")]
    InvalidBatchLimit,
    #[error("language profile cleanup is unavailable")]
    Unavailable,
    #[error("stored language profile cleanup state is invalid")]
    CorruptStoredState,
}

/// Applies module-owned language-profile cleanup rules through the retention port.
#[derive(Clone)]
pub struct CleanupRetention {
    retention: Arc<dyn LanguageProfileRetentionRepository>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    full_operation_retention_micros: i64,
    security_audit_retention_micros: i64,
}

impl CleanupRetention {
    /// Build the use case. Horizons are the centrally configured CL-001 full-operation
    /// (T107) and security-audit values; each must be strictly positive.
    ///
    /// `operation_nonreuse_tombstones` are *not* an expiry input: FR-OFF-011 keeps them
    /// while the account is active. Cleanup therefore never subtracts a horizon from
    /// tombstone rows.
    pub fn new(
        retention: Arc<dyn LanguageProfileRetentionRepository>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        full_operation_retention_micros: i64,
        security_audit_retention_micros: i64,
    ) -> Result<Self, CleanupRetentionError> {
        if full_operation_retention_micros <= 0 || security_audit_retention_micros <= 0 {
            return Err(CleanupRetentionError::InvalidRetentionHorizon);
        }
        Ok(Self {
            retention,
            clock,
            full_operation_retention_micros,
            security_audit_retention_micros,
        })
    }

    /// Compact one bounded full-operation batch, then expire profile-owned audits.
    ///
    /// Compaction uses server `now` as the operation-expiry bound so an unexpired
    /// operation cannot compact, and `now - full_operation_retention` as
    /// `authorized_at` eligibility (CL-001 90-day analytics/dedup). Audit facts then
    /// expire by `occurred_at` at or before `now - security_audit_retention`. Empty
    /// batches are success (idempotent retry). A persistence failure fails closed
    /// without claiming the remaining work succeeded.
    pub async fn cleanup(
        &self,
        command: CleanupRetentionCommand,
    ) -> Result<LanguageProfileCleanupOutcome, CleanupRetentionError> {
        if command.batch_limit() == 0 {
            return Err(CleanupRetentionError::InvalidBatchLimit);
        }

        let now = self.clock.now();
        let eligible_before = self.subtract_horizon(now, self.full_operation_retention_micros)?;
        let audit_cutoff = self.subtract_horizon(now, self.security_audit_retention_micros)?;

        let compacted = self
            .retention
            .compact_expired_full_operations(now, eligible_before, command.batch_limit())
            .await
            .map_err(map_repository_error)?;
        let audits = self
            .retention
            .delete_expired_audit_records(audit_cutoff, command.batch_limit())
            .await
            .map_err(map_repository_error)?;

        Ok(LanguageProfileCleanupOutcome { compacted, audits })
    }

    fn subtract_horizon(
        &self,
        now: ServerInstant,
        horizon_micros: i64,
    ) -> Result<ServerInstant, CleanupRetentionError> {
        now.as_unix_micros()
            .checked_sub(horizon_micros)
            .map(ServerInstant::from_unix_micros)
            .ok_or(CleanupRetentionError::Unavailable)
    }
}

fn map_repository_error(error: LanguageProfileRetentionRepositoryError) -> CleanupRetentionError {
    match error {
        LanguageProfileRetentionRepositoryError::Unavailable => CleanupRetentionError::Unavailable,
        LanguageProfileRetentionRepositoryError::CorruptStoredState => {
            CleanupRetentionError::CorruptStoredState
        }
        LanguageProfileRetentionRepositoryError::InvalidBatchLimit => {
            CleanupRetentionError::InvalidBatchLimit
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;

    use super::*;

    const NOW_MICROS: i64 = 400 * 24 * 60 * 60 * 1_000_000;
    const BINDING: &str = "account-binding-leaked";
    const DIGEST: &str = "deadbeefdigest";
    const OPERATION: &str = "11111111-1111-4111-8111-111111111111";

    #[derive(Clone)]
    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    #[derive(Clone)]
    struct FakeRetentionRepository {
        calls: Arc<Mutex<Vec<&'static str>>>,
        compact_args: Arc<Mutex<Vec<(ServerInstant, ServerInstant, u32)>>>,
        audit_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
        compacted: Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>,
        audits: Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileRetentionRepository for FakeRetentionRepository {
        async fn compact_expired_full_operations(
            &self,
            now: ServerInstant,
            eligible_before: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
            self.calls.lock().expect("calls lock").push("compact");
            self.compact_args.lock().expect("compact args lock").push((
                now,
                eligible_before,
                batch_limit,
            ));
            self.compacted
        }

        async fn delete_expired_audit_records(
            &self,
            occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError> {
            self.calls.lock().expect("calls lock").push("audits");
            self.audit_args
                .lock()
                .expect("audit args lock")
                .push((occurred_at_cutoff, batch_limit));
            self.audits
        }
    }

    struct ServiceHarness {
        service: CleanupRetention,
        calls: Arc<Mutex<Vec<&'static str>>>,
        compact_args: Arc<Mutex<Vec<(ServerInstant, ServerInstant, u32)>>>,
        audit_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
    }

    fn service(
        compacted: Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>,
        audits: Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>,
        operation_horizon: i64,
        audit_horizon: i64,
    ) -> Result<ServiceHarness, CleanupRetentionError> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let compact_args = Arc::new(Mutex::new(Vec::new()));
        let audit_args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            compact_args: Arc::clone(&compact_args),
            audit_args: Arc::clone(&audit_args),
            compacted,
            audits,
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS))),
            operation_horizon,
            audit_horizon,
        )?;
        Ok(ServiceHarness {
            service,
            calls,
            compact_args,
            audit_args,
        })
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory cleanup future unexpectedly pending"),
        }
    }

    #[test]
    fn cleanup_compacts_with_server_now_and_t107_horizon_then_expires_audits() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(3)),
            Ok(RetentionBatchOutcome::new(7)),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome = ready(harness.service.cleanup(CleanupRetentionCommand::new(25)))
            .expect("cleanup batch");

        assert_eq!(outcome.compacted().deleted_count(), 3);
        assert_eq!(outcome.audits().deleted_count(), 7);
        assert!(!outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact", "audits"]
        );
        assert_eq!(
            harness
                .compact_args
                .lock()
                .expect("compact args")
                .as_slice(),
            [(
                ServerInstant::from_unix_micros(NOW_MICROS),
                ServerInstant::from_unix_micros(
                    NOW_MICROS - DEFAULT_FULL_OPERATION_RETENTION_MICROS
                ),
                25
            )]
        );
        assert_eq!(
            harness.audit_args.lock().expect("audit args").as_slice(),
            [(
                ServerInstant::from_unix_micros(
                    NOW_MICROS - DEFAULT_SECURITY_AUDIT_RETENTION_MICROS
                ),
                25
            )]
        );
        let expiry_bound = harness.compact_args.lock().expect("compact args")[0].0;
        assert_eq!(
            expiry_bound,
            ServerInstant::from_unix_micros(NOW_MICROS),
            "active-operation expiry must use now, not now minus the 90-day horizon"
        );
    }

    #[test]
    fn empty_batch_is_idempotent_success() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(0)),
            Ok(RetentionBatchOutcome::new(0)),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome =
            ready(harness.service.cleanup(CleanupRetentionCommand::new(1))).expect("empty batch");

        assert!(outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact", "audits"]
        );
    }

    #[test]
    fn zero_or_negative_horizons_are_rejected_at_construction() {
        assert_eq!(
            service(
                Ok(RetentionBatchOutcome::new(0)),
                Ok(RetentionBatchOutcome::new(0)),
                0,
                DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                Ok(RetentionBatchOutcome::new(0)),
                Ok(RetentionBatchOutcome::new(0)),
                DEFAULT_FULL_OPERATION_RETENTION_MICROS,
                0,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                Ok(RetentionBatchOutcome::new(0)),
                Ok(RetentionBatchOutcome::new(0)),
                -1,
                DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                Ok(RetentionBatchOutcome::new(0)),
                Ok(RetentionBatchOutcome::new(0)),
                DEFAULT_FULL_OPERATION_RETENTION_MICROS,
                -1,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
    }

    #[test]
    fn zero_batch_limit_fails_closed_without_calling_the_port() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(1)),
            Ok(RetentionBatchOutcome::new(1)),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(0))),
            Err(CleanupRetentionError::InvalidBatchLimit)
        );
        assert!(harness.calls.lock().expect("calls lock").is_empty());
    }

    #[test]
    fn compact_unavailable_skips_audit_cleanup_and_fails_closed() {
        let harness = service(
            Err(LanguageProfileRetentionRepositoryError::Unavailable),
            Ok(RetentionBatchOutcome::new(4)),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact"]
        );
        assert!(harness.audit_args.lock().expect("audit args").is_empty());
    }

    #[test]
    fn audit_unavailable_after_compaction_fails_closed_without_claiming_success() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(3)),
            Err(LanguageProfileRetentionRepositoryError::Unavailable),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["compact", "audits"]
        );
    }

    #[test]
    fn corrupt_stored_state_and_invalid_batch_limit_are_mapped() {
        let corrupt = service(
            Err(LanguageProfileRetentionRepositoryError::CorruptStoredState),
            Ok(RetentionBatchOutcome::new(0)),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");
        assert_eq!(
            ready(corrupt.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::CorruptStoredState)
        );

        let invalid = service(
            Ok(RetentionBatchOutcome::new(0)),
            Err(LanguageProfileRetentionRepositoryError::InvalidBatchLimit),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");
        assert_eq!(
            ready(invalid.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::InvalidBatchLimit)
        );
    }

    #[test]
    fn horizon_underflow_fails_closed_without_deleting() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let compact_args = Arc::new(Mutex::new(Vec::new()));
        let audit_args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            compact_args: Arc::clone(&compact_args),
            audit_args: Arc::clone(&audit_args),
            compacted: Ok(RetentionBatchOutcome::new(1)),
            audits: Ok(RetentionBatchOutcome::new(1)),
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(i64::MIN))),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert!(calls.lock().expect("calls lock").is_empty());
        assert!(compact_args.lock().expect("compact args").is_empty());
        assert!(audit_args.lock().expect("audit args").is_empty());
    }

    #[test]
    fn debug_redacts_identifiers_and_excludes_binding_digest_and_sqlx() {
        let command = CleanupRetentionCommand::new(16);
        let outcome = LanguageProfileCleanupOutcome {
            compacted: RetentionBatchOutcome::new(2),
            audits: RetentionBatchOutcome::new(7),
        };
        let rendered = format!("{command:?} {outcome:?}");

        assert!(rendered.contains("batch_limit"));
        assert!(rendered.contains("operations_compacted"));
        assert!(rendered.contains("audits_deleted"));
        assert!(!rendered.contains(BINDING));
        assert!(!rendered.contains(DIGEST));
        assert!(!rendered.contains(OPERATION));
        assert!(!rendered.contains("product_user"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
    }

    #[test]
    fn source_owns_rules_through_the_retention_port_without_sqlx_or_tombstone_expiry() {
        let source = include_str!("cleanup_retention.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(production.contains("LanguageProfileRetentionRepository"));
        assert!(production.contains("compact_expired_full_operations"));
        assert!(production.contains("delete_expired_audit_records"));
        assert!(production.contains("DEFAULT_FULL_OPERATION_RETENTION_MICROS"));
        assert!(production.contains("DEFAULT_SECURITY_AUDIT_RETENTION_MICROS"));
        assert!(production.contains("operation_nonreuse_tombstones"));
        assert!(production.contains("FR-OFF-011"));
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("PgPool"));
        assert!(!production.contains("tokio_postgres"));
        assert!(!production.contains("delete_expired_tombstones"));
        assert!(!production.contains("CompactOperationCommand"));
    }
}
