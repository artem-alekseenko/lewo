//! Time-based identity cleanup application service (CL-001, FR-SEC-007, ADR-0001).
//!
//! This use case owns identity cleanup *rules*: which CL-001 horizon applies, how the
//! security-audit cutoff is computed from authoritative server time, and that expired
//! deleted-identity tombstones are selected by passing `now` against `blocked_until`
//! (T074). Persistence is the [`IdentityRetentionRepository`] port only — this layer never
//! issues SQL, imports SQLx, or looks up an owner. Account deletion remains on
//! [`super::deletion_contribution::DeletionContribution`]; this service never restores
//! personal data and never uses [`crate::application::ports::TombstoneRepository`] (that
//! port is issuer/subject create/lookup/re-arm, not time-based expiry).

use std::fmt;
use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use super::ports::retention_repository::{
    IdentityRetentionRepository, IdentityRetentionRepositoryError, RetentionBatchOutcome,
};

/// Approved CL-001 security-audit retention used as the default identity-audit horizon.
/// Composition supplies the centrally configured value.
pub const DEFAULT_SECURITY_AUDIT_RETENTION_MICROS: i64 = 365 * 24 * 60 * 60 * 1_000_000;

/// Bounded, identifier-free instruction to run one identity cleanup batch.
///
/// The worker (composition) supplies only the batch size. No `ProductUserId`, digest,
/// subject, issuer, or binding can be represented here, so they cannot become lookup
/// authority.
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

/// Identifier-free result of one identity cleanup batch.
///
/// Callers may observe counts only. Digests, subjects, product-user IDs, and other
/// identifiers are never part of this surface.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IdentityCleanupOutcome {
    tombstones: RetentionBatchOutcome,
    audits: RetentionBatchOutcome,
}

impl IdentityCleanupOutcome {
    #[must_use]
    pub const fn tombstones(self) -> RetentionBatchOutcome {
        self.tombstones
    }

    #[must_use]
    pub const fn audits(self) -> RetentionBatchOutcome {
        self.audits
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.tombstones.is_empty() && self.audits.is_empty()
    }
}

impl fmt::Debug for IdentityCleanupOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentityCleanupOutcome")
            .field("tombstones_deleted", &self.tombstones.deleted_count())
            .field("audits_deleted", &self.audits.deleted_count())
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CleanupRetentionError {
    #[error("identity cleanup retention horizon is invalid")]
    InvalidRetentionHorizon,
    #[error("identity cleanup batch limit is invalid")]
    InvalidBatchLimit,
    #[error("identity cleanup is unavailable")]
    Unavailable,
    #[error("stored identity cleanup state is invalid")]
    CorruptStoredState,
}

/// Applies module-owned identity cleanup rules through the retention port only.
#[derive(Clone)]
pub struct CleanupRetention {
    retention: Arc<dyn IdentityRetentionRepository>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    security_audit_retention_micros: i64,
}

impl CleanupRetention {
    /// Build the use case. `security_audit_retention_micros` is the centrally configured
    /// CL-001 security-audit horizon; it must be strictly positive.
    ///
    /// The 180-day deleted-identity non-rebinding horizon is *not* an input: T074 encodes
    /// that window in each row's `blocked_until` (including re-arm). Cleanup therefore
    /// expires tombstones at `now`, never by subtracting 180 days from `created_at`.
    pub fn new(
        retention: Arc<dyn IdentityRetentionRepository>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        security_audit_retention_micros: i64,
    ) -> Result<Self, CleanupRetentionError> {
        if security_audit_retention_micros <= 0 {
            return Err(CleanupRetentionError::InvalidRetentionHorizon);
        }
        Ok(Self {
            retention,
            clock,
            security_audit_retention_micros,
        })
    }

    /// Expire one bounded identity cleanup batch using server time.
    ///
    /// Tombstones are deleted first with `now` so a still-active `blocked_until` (T074
    /// re-arm) stays protected. Audit facts then expire by `occurred_at` at or before
    /// `now - security_audit_retention`. Empty batches are success (idempotent retry).
    /// A persistence failure fails closed without claiming the remaining work succeeded.
    pub async fn cleanup(
        &self,
        command: CleanupRetentionCommand,
    ) -> Result<IdentityCleanupOutcome, CleanupRetentionError> {
        if command.batch_limit() == 0 {
            return Err(CleanupRetentionError::InvalidBatchLimit);
        }

        let now = self.clock.now();
        let audit_cutoff = self.audit_cutoff(now)?;

        let tombstones = self
            .retention
            .delete_expired_tombstones(now, command.batch_limit())
            .await
            .map_err(map_repository_error)?;
        let audits = self
            .retention
            .delete_expired_audit_records(audit_cutoff, command.batch_limit())
            .await
            .map_err(map_repository_error)?;

        Ok(IdentityCleanupOutcome { tombstones, audits })
    }

    fn audit_cutoff(&self, now: ServerInstant) -> Result<ServerInstant, CleanupRetentionError> {
        now.as_unix_micros()
            .checked_sub(self.security_audit_retention_micros)
            .map(ServerInstant::from_unix_micros)
            .ok_or(CleanupRetentionError::Unavailable)
    }
}

fn map_repository_error(error: IdentityRetentionRepositoryError) -> CleanupRetentionError {
    match error {
        IdentityRetentionRepositoryError::Unavailable => CleanupRetentionError::Unavailable,
        IdentityRetentionRepositoryError::CorruptStoredState => {
            CleanupRetentionError::CorruptStoredState
        }
        IdentityRetentionRepositoryError::InvalidBatchLimit => {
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
    const NON_REBINDING_MICROS: i64 = 180 * 24 * 60 * 60 * 1_000_000;
    const SUBJECT: &str = "leaked-subject-xyz";
    const ISSUER: &str = "https://issuer.example/leaked";
    const DIGEST: &str = "deadbeefdigest";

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
        tombstone_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
        audit_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
        tombstones: Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>,
        audits: Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>,
    }

    #[async_trait]
    impl IdentityRetentionRepository for FakeRetentionRepository {
        async fn delete_expired_tombstones(
            &self,
            now: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError> {
            self.calls.lock().expect("calls lock").push("tombstones");
            self.tombstone_args
                .lock()
                .expect("tombstone args lock")
                .push((now, batch_limit));
            self.tombstones
        }

        async fn delete_expired_audit_records(
            &self,
            occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError> {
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
        tombstone_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
        audit_args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
    }

    fn service(
        tombstones: Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>,
        audits: Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>,
        horizon_micros: i64,
    ) -> Result<ServiceHarness, CleanupRetentionError> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let tombstone_args = Arc::new(Mutex::new(Vec::new()));
        let audit_args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            tombstone_args: Arc::clone(&tombstone_args),
            audit_args: Arc::clone(&audit_args),
            tombstones,
            audits,
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS))),
            horizon_micros,
        )?;
        Ok(ServiceHarness {
            service,
            calls,
            tombstone_args,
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
    fn cleanup_expires_tombstones_at_now_and_audits_by_configured_horizon() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(2)),
            Ok(RetentionBatchOutcome::new(5)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome = ready(harness.service.cleanup(CleanupRetentionCommand::new(25)))
            .expect("cleanup batch");

        assert_eq!(outcome.tombstones().deleted_count(), 2);
        assert_eq!(outcome.audits().deleted_count(), 5);
        assert!(!outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["tombstones", "audits"]
        );
        assert_eq!(
            harness
                .tombstone_args
                .lock()
                .expect("tombstone args")
                .as_slice(),
            [(ServerInstant::from_unix_micros(NOW_MICROS), 25)]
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
        let tombstone_now = harness.tombstone_args.lock().expect("tombstone args")[0].0;
        assert_ne!(
            tombstone_now,
            ServerInstant::from_unix_micros(NOW_MICROS - NON_REBINDING_MICROS),
            "tombstone expiry must use now against blocked_until, not now minus 180 days"
        );
    }

    #[test]
    fn empty_batch_is_idempotent_success() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(0)),
            Ok(RetentionBatchOutcome::new(0)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome =
            ready(harness.service.cleanup(CleanupRetentionCommand::new(1))).expect("empty batch");

        assert!(outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["tombstones", "audits"]
        );
    }

    #[test]
    fn zero_retention_horizon_is_rejected_at_construction() {
        assert_eq!(
            service(
                Ok(RetentionBatchOutcome::new(0)),
                Ok(RetentionBatchOutcome::new(0)),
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
    fn tombstone_unavailable_skips_audit_cleanup_and_fails_closed() {
        let harness = service(
            Err(IdentityRetentionRepositoryError::Unavailable),
            Ok(RetentionBatchOutcome::new(4)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["tombstones"]
        );
        assert!(harness.audit_args.lock().expect("audit args").is_empty());
    }

    #[test]
    fn audit_unavailable_after_tombstones_fails_closed_without_claiming_success() {
        let harness = service(
            Ok(RetentionBatchOutcome::new(3)),
            Err(IdentityRetentionRepositoryError::Unavailable),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["tombstones", "audits"]
        );
    }

    #[test]
    fn corrupt_stored_state_and_invalid_batch_limit_are_mapped() {
        let corrupt = service(
            Err(IdentityRetentionRepositoryError::CorruptStoredState),
            Ok(RetentionBatchOutcome::new(0)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");
        assert_eq!(
            ready(corrupt.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::CorruptStoredState)
        );

        let invalid = service(
            Ok(RetentionBatchOutcome::new(0)),
            Err(IdentityRetentionRepositoryError::InvalidBatchLimit),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");
        assert_eq!(
            ready(invalid.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::InvalidBatchLimit)
        );
    }

    #[test]
    fn audit_cutoff_underflow_fails_closed_without_deleting() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let tombstone_args = Arc::new(Mutex::new(Vec::new()));
        let audit_args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            tombstone_args: Arc::clone(&tombstone_args),
            audit_args: Arc::clone(&audit_args),
            tombstones: Ok(RetentionBatchOutcome::new(1)),
            audits: Ok(RetentionBatchOutcome::new(1)),
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(i64::MIN))),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert!(calls.lock().expect("calls lock").is_empty());
        assert!(tombstone_args.lock().expect("tombstone args").is_empty());
        assert!(audit_args.lock().expect("audit args").is_empty());
    }

    #[test]
    fn debug_redacts_identifiers_and_excludes_secrets_trust_material_and_sqlx() {
        let command = CleanupRetentionCommand::new(16);
        let outcome = IdentityCleanupOutcome {
            tombstones: RetentionBatchOutcome::new(2),
            audits: RetentionBatchOutcome::new(7),
        };
        let rendered = format!("{command:?} {outcome:?}");

        assert!(rendered.contains("batch_limit"));
        assert!(rendered.contains("tombstones_deleted"));
        assert!(rendered.contains("audits_deleted"));
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(ISSUER));
        assert!(!rendered.contains(DIGEST));
        assert!(!rendered.contains("product_user"));
        assert!(!rendered.contains("blocked_until"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
    }

    #[test]
    fn source_owns_rules_through_the_retention_port_without_sqlx() {
        let source = include_str!("cleanup_retention.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(production.contains("IdentityRetentionRepository"));
        assert!(production.contains("delete_expired_tombstones"));
        assert!(production.contains("delete_expired_audit_records"));
        assert!(production.contains("blocked_until"));
        assert!(production.contains("DEFAULT_SECURITY_AUDIT_RETENTION_MICROS"));
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("PgPool"));
        assert!(!production.contains("tokio_postgres"));
    }
}
