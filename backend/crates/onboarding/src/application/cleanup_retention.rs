//! Time-based onboarding cleanup application service (CL-001, FR-SEC-007, ADR-0001).
//!
//! This use case owns onboarding cleanup *rules*: the CL-001 90-day analytics/dedup
//! horizon for sessions/documents, assignments, events, product facts, exposures, and
//! completion projections; that analysis snapshots expire by stored `expires_at` against
//! server `now`; the 365-day security-audit horizon for facts recorded by
//! [`super::audit_policy`]; and the FK-safe call order across those repositories. Feature
//! and experiment configuration (T148) are never a cleanup target. Persistence is the
//! [`OnboardingRetentionRepository`] port only — this layer never issues SQL, imports
//! SQLx, or looks up an owner. Account deletion remains on
//! [`super::deletion_contribution::DeletionContribution`]; this service never restores
//! personal data. Copied resolution `account_binding_id` disappears only by deleting
//! the resolution row. Issued 24-hour document-cache `expires_at` is not the retention
//! predicate.

use std::fmt;
use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use super::ports::retention_repository::{
    OnboardingRetentionRepository, OnboardingRetentionRepositoryError, RetentionBatchOutcome,
};

/// Approved CL-001 onboarding analytics/deduplication retention used as the default
/// 90-day horizon for sessions, documents, assignments, events, facts, exposures, and
/// completions. Composition supplies the centrally configured value.
pub const DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS: i64 = 90 * 24 * 60 * 60 * 1_000_000;

/// Approved CL-001 security-audit retention used as the default onboarding-audit horizon.
/// Composition supplies the centrally configured value.
pub const DEFAULT_SECURITY_AUDIT_RETENTION_MICROS: i64 = 365 * 24 * 60 * 60 * 1_000_000;

/// Bounded, identifier-free instruction to run one onboarding cleanup batch.
///
/// The worker (composition) supplies only the batch size. No `ProductUserId`,
/// `AccountBindingId`, digest, session, document, assignment, event, or snapshot
/// identity can be represented here, so they cannot become lookup authority.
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

/// Identifier-free result of one onboarding cleanup batch.
///
/// Callers may observe counts only. Session, document, assignment, event, fact,
/// exposure, completion, snapshot, product-user, binding, and other identifiers are
/// never part of this surface. Feature and experiment configuration are never deleted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OnboardingCleanupOutcome {
    counted_exposures: RetentionBatchOutcome,
    product_facts: RetentionBatchOutcome,
    event_ingestions: RetentionBatchOutcome,
    completion_projections: RetentionBatchOutcome,
    screen_document_resolutions: RetentionBatchOutcome,
    assignments: RetentionBatchOutcome,
    sessions: RetentionBatchOutcome,
    analysis_snapshots: RetentionBatchOutcome,
    audits: RetentionBatchOutcome,
}

impl OnboardingCleanupOutcome {
    #[must_use]
    pub const fn counted_exposures(self) -> RetentionBatchOutcome {
        self.counted_exposures
    }

    #[must_use]
    pub const fn product_facts(self) -> RetentionBatchOutcome {
        self.product_facts
    }

    #[must_use]
    pub const fn event_ingestions(self) -> RetentionBatchOutcome {
        self.event_ingestions
    }

    #[must_use]
    pub const fn completion_projections(self) -> RetentionBatchOutcome {
        self.completion_projections
    }

    #[must_use]
    pub const fn screen_document_resolutions(self) -> RetentionBatchOutcome {
        self.screen_document_resolutions
    }

    #[must_use]
    pub const fn assignments(self) -> RetentionBatchOutcome {
        self.assignments
    }

    #[must_use]
    pub const fn sessions(self) -> RetentionBatchOutcome {
        self.sessions
    }

    #[must_use]
    pub const fn analysis_snapshots(self) -> RetentionBatchOutcome {
        self.analysis_snapshots
    }

    #[must_use]
    pub const fn audits(self) -> RetentionBatchOutcome {
        self.audits
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.counted_exposures.is_empty()
            && self.product_facts.is_empty()
            && self.event_ingestions.is_empty()
            && self.completion_projections.is_empty()
            && self.screen_document_resolutions.is_empty()
            && self.assignments.is_empty()
            && self.sessions.is_empty()
            && self.analysis_snapshots.is_empty()
            && self.audits.is_empty()
    }
}

impl fmt::Debug for OnboardingCleanupOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OnboardingCleanupOutcome")
            .field("exposures_deleted", &self.counted_exposures.deleted_count())
            .field("product_facts_deleted", &self.product_facts.deleted_count())
            .field(
                "event_ingestions_deleted",
                &self.event_ingestions.deleted_count(),
            )
            .field(
                "completions_deleted",
                &self.completion_projections.deleted_count(),
            )
            .field(
                "documents_deleted",
                &self.screen_document_resolutions.deleted_count(),
            )
            .field("assignments_deleted", &self.assignments.deleted_count())
            .field("sessions_deleted", &self.sessions.deleted_count())
            .field(
                "snapshots_deleted",
                &self.analysis_snapshots.deleted_count(),
            )
            .field("audits_deleted", &self.audits.deleted_count())
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CleanupRetentionError {
    #[error("onboarding cleanup retention horizon is invalid")]
    InvalidRetentionHorizon,
    #[error("onboarding cleanup batch limit is invalid")]
    InvalidBatchLimit,
    #[error("onboarding cleanup is unavailable")]
    Unavailable,
    #[error("stored onboarding cleanup state is invalid")]
    CorruptStoredState,
}

/// Applies module-owned onboarding cleanup rules through the retention port only.
#[derive(Clone)]
pub struct CleanupRetention {
    retention: Arc<dyn OnboardingRetentionRepository>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    analytics_dedup_retention_micros: i64,
    security_audit_retention_micros: i64,
}

impl CleanupRetention {
    /// Build the use case. Horizons are the centrally configured CL-001 analytics/dedup
    /// and security-audit values; each must be strictly positive.
    ///
    /// Feature and experiment configuration are *not* an expiry input: they remain
    /// reviewed operational state. Cleanup therefore never subtracts a horizon from
    /// configuration rows. Copied `account_binding_id` is not a separate expiry input
    /// either: it disappears only when the resolution row is deleted.
    pub fn new(
        retention: Arc<dyn OnboardingRetentionRepository>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        analytics_dedup_retention_micros: i64,
        security_audit_retention_micros: i64,
    ) -> Result<Self, CleanupRetentionError> {
        if analytics_dedup_retention_micros <= 0 || security_audit_retention_micros <= 0 {
            return Err(CleanupRetentionError::InvalidRetentionHorizon);
        }
        Ok(Self {
            retention,
            clock,
            analytics_dedup_retention_micros,
            security_audit_retention_micros,
        })
    }

    /// Expire one bounded onboarding cleanup batch using server time.
    ///
    /// Analytics/dedup rows (exposures, product facts, events, completions, documents,
    /// assignments, sessions) expire at `now - analytics_dedup_retention`. Documents
    /// use `created_at`, never issued 24-hour cache `expires_at`. Snapshots then expire
    /// by stored `expires_at` at or before `now`. Audit facts expire by `occurred_at` at
    /// or before `now - security_audit_retention`.
    ///
    /// Call order is FK-safe: dependents (exposures, facts, events, completions) before
    /// documents, then assignments, then sessions. Empty batches are success (idempotent
    /// retry). A persistence failure fails closed without claiming the remaining work
    /// succeeded.
    pub async fn cleanup(
        &self,
        command: CleanupRetentionCommand,
    ) -> Result<OnboardingCleanupOutcome, CleanupRetentionError> {
        if command.batch_limit() == 0 {
            return Err(CleanupRetentionError::InvalidBatchLimit);
        }

        let now = self.clock.now();
        let analytics_cutoff = self.subtract_horizon(now, self.analytics_dedup_retention_micros)?;
        let audit_cutoff = self.subtract_horizon(now, self.security_audit_retention_micros)?;
        let batch_limit = command.batch_limit();

        let counted_exposures = self
            .retention
            .delete_expired_counted_exposures(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let product_facts = self
            .retention
            .delete_expired_product_facts(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let event_ingestions = self
            .retention
            .delete_expired_event_ingestions(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let completion_projections = self
            .retention
            .delete_expired_completion_projections(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let screen_document_resolutions = self
            .retention
            .delete_expired_screen_document_resolutions(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let assignments = self
            .retention
            .delete_expired_assignments(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let sessions = self
            .retention
            .delete_expired_sessions(analytics_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let analysis_snapshots = self
            .retention
            .delete_expired_analysis_snapshots(now, batch_limit)
            .await
            .map_err(map_repository_error)?;
        let audits = self
            .retention
            .delete_expired_audit_records(audit_cutoff, batch_limit)
            .await
            .map_err(map_repository_error)?;

        Ok(OnboardingCleanupOutcome {
            counted_exposures,
            product_facts,
            event_ingestions,
            completion_projections,
            screen_document_resolutions,
            assignments,
            sessions,
            analysis_snapshots,
            audits,
        })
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

fn map_repository_error(error: OnboardingRetentionRepositoryError) -> CleanupRetentionError {
    match error {
        OnboardingRetentionRepositoryError::Unavailable => CleanupRetentionError::Unavailable,
        OnboardingRetentionRepositoryError::CorruptStoredState => {
            CleanupRetentionError::CorruptStoredState
        }
        OnboardingRetentionRepositoryError::InvalidBatchLimit => {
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
    const CACHE_HOURS_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
    const BINDING: &str = "account-binding-leaked";
    const DIGEST: &str = "deadbeefdigest";
    const SESSION: &str = "22222222-2222-4222-8111-222222222222";

    const FK_SAFE_ORDER: [&str; 9] = [
        "counted_exposures",
        "product_facts",
        "event_ingestions",
        "completion_projections",
        "screen_document_resolutions",
        "assignments",
        "sessions",
        "analysis_snapshots",
        "audit_records",
    ];

    type RecordedCall = (&'static str, ServerInstant, u32);
    type RecordedCalls = Arc<Mutex<Vec<RecordedCall>>>;

    #[derive(Clone)]
    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    #[derive(Clone, Copy)]
    struct BatchResults {
        counted_exposures: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        product_facts: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        event_ingestions: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        completion_projections: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        screen_document_resolutions:
            Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        assignments: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        sessions: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        analysis_snapshots: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        audits: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
    }

    impl BatchResults {
        fn ok_counts(counts: [u64; 9]) -> Self {
            Self {
                counted_exposures: Ok(RetentionBatchOutcome::new(counts[0])),
                product_facts: Ok(RetentionBatchOutcome::new(counts[1])),
                event_ingestions: Ok(RetentionBatchOutcome::new(counts[2])),
                completion_projections: Ok(RetentionBatchOutcome::new(counts[3])),
                screen_document_resolutions: Ok(RetentionBatchOutcome::new(counts[4])),
                assignments: Ok(RetentionBatchOutcome::new(counts[5])),
                sessions: Ok(RetentionBatchOutcome::new(counts[6])),
                analysis_snapshots: Ok(RetentionBatchOutcome::new(counts[7])),
                audits: Ok(RetentionBatchOutcome::new(counts[8])),
            }
        }

        fn all_ok(count: u64) -> Self {
            Self::ok_counts([count; 9])
        }
    }

    #[derive(Clone)]
    struct FakeRetentionRepository {
        calls: Arc<Mutex<Vec<&'static str>>>,
        args: RecordedCalls,
        results: BatchResults,
    }

    impl FakeRetentionRepository {
        fn record(
            &self,
            name: &'static str,
            cutoff: ServerInstant,
            batch_limit: u32,
            result: Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.calls.lock().expect("calls lock").push(name);
            self.args
                .lock()
                .expect("args lock")
                .push((name, cutoff, batch_limit));
            result
        }
    }

    #[async_trait]
    impl OnboardingRetentionRepository for FakeRetentionRepository {
        async fn delete_expired_counted_exposures(
            &self,
            received_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "counted_exposures",
                received_at_cutoff,
                batch_limit,
                self.results.counted_exposures,
            )
        }

        async fn delete_expired_product_facts(
            &self,
            received_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "product_facts",
                received_at_cutoff,
                batch_limit,
                self.results.product_facts,
            )
        }

        async fn delete_expired_event_ingestions(
            &self,
            created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "event_ingestions",
                created_at_cutoff,
                batch_limit,
                self.results.event_ingestions,
            )
        }

        async fn delete_expired_completion_projections(
            &self,
            accepted_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "completion_projections",
                accepted_at_cutoff,
                batch_limit,
                self.results.completion_projections,
            )
        }

        async fn delete_expired_screen_document_resolutions(
            &self,
            created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "screen_document_resolutions",
                created_at_cutoff,
                batch_limit,
                self.results.screen_document_resolutions,
            )
        }

        async fn delete_expired_assignments(
            &self,
            assigned_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "assignments",
                assigned_at_cutoff,
                batch_limit,
                self.results.assignments,
            )
        }

        async fn delete_expired_sessions(
            &self,
            created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "sessions",
                created_at_cutoff,
                batch_limit,
                self.results.sessions,
            )
        }

        async fn delete_expired_analysis_snapshots(
            &self,
            now: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "analysis_snapshots",
                now,
                batch_limit,
                self.results.analysis_snapshots,
            )
        }

        async fn delete_expired_audit_records(
            &self,
            occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError> {
            self.record(
                "audit_records",
                occurred_at_cutoff,
                batch_limit,
                self.results.audits,
            )
        }
    }

    struct ServiceHarness {
        service: CleanupRetention,
        calls: Arc<Mutex<Vec<&'static str>>>,
        args: RecordedCalls,
    }

    fn service(
        results: BatchResults,
        analytics_horizon: i64,
        audit_horizon: i64,
    ) -> Result<ServiceHarness, CleanupRetentionError> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            args: Arc::clone(&args),
            results,
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS))),
            analytics_horizon,
            audit_horizon,
        )?;
        Ok(ServiceHarness {
            service,
            calls,
            args,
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

    fn cutoff_for(args: &[RecordedCall], name: &str) -> ServerInstant {
        args.iter()
            .find(|(step, _, _)| *step == name)
            .map(|(_, cutoff, _)| *cutoff)
            .unwrap_or_else(|| panic!("missing cutoff for {name}"))
    }

    #[test]
    fn cleanup_expires_analytics_by_t90_horizon_snapshots_at_now_and_audits_by_t365() {
        let harness = service(
            BatchResults::ok_counts([1, 2, 3, 4, 5, 6, 7, 8, 9]),
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome = ready(harness.service.cleanup(CleanupRetentionCommand::new(25)))
            .expect("cleanup batch");

        assert_eq!(outcome.counted_exposures().deleted_count(), 1);
        assert_eq!(outcome.product_facts().deleted_count(), 2);
        assert_eq!(outcome.event_ingestions().deleted_count(), 3);
        assert_eq!(outcome.completion_projections().deleted_count(), 4);
        assert_eq!(outcome.screen_document_resolutions().deleted_count(), 5);
        assert_eq!(outcome.assignments().deleted_count(), 6);
        assert_eq!(outcome.sessions().deleted_count(), 7);
        assert_eq!(outcome.analysis_snapshots().deleted_count(), 8);
        assert_eq!(outcome.audits().deleted_count(), 9);
        assert!(!outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            FK_SAFE_ORDER
        );

        let args = harness.args.lock().expect("args lock");
        let analytics =
            ServerInstant::from_unix_micros(NOW_MICROS - DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS);
        let audit =
            ServerInstant::from_unix_micros(NOW_MICROS - DEFAULT_SECURITY_AUDIT_RETENTION_MICROS);
        let now = ServerInstant::from_unix_micros(NOW_MICROS);
        for name in [
            "counted_exposures",
            "product_facts",
            "event_ingestions",
            "completion_projections",
            "screen_document_resolutions",
            "assignments",
            "sessions",
        ] {
            assert_eq!(cutoff_for(&args, name), analytics);
        }
        assert_eq!(cutoff_for(&args, "analysis_snapshots"), now);
        assert_eq!(cutoff_for(&args, "audit_records"), audit);
        assert_ne!(
            cutoff_for(&args, "screen_document_resolutions"),
            ServerInstant::from_unix_micros(NOW_MICROS - CACHE_HOURS_MICROS),
            "document expiry must use the 90-day created_at horizon, not 24-hour cache expiry"
        );
        for (_, _, limit) in args.iter() {
            assert_eq!(*limit, 25);
        }
    }

    #[test]
    fn empty_batch_is_idempotent_success() {
        let harness = service(
            BatchResults::all_ok(0),
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        let outcome =
            ready(harness.service.cleanup(CleanupRetentionCommand::new(1))).expect("empty batch");

        assert!(outcome.is_empty());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            FK_SAFE_ORDER
        );
    }

    #[test]
    fn zero_or_negative_horizons_are_rejected_at_construction() {
        assert_eq!(
            service(
                BatchResults::all_ok(0),
                0,
                DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                BatchResults::all_ok(0),
                DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
                0,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                BatchResults::all_ok(0),
                -1,
                DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        assert_eq!(
            service(
                BatchResults::all_ok(0),
                DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
                -1,
            )
            .err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
    }

    #[test]
    fn zero_batch_limit_fails_closed_without_calling_the_port() {
        let harness = service(
            BatchResults::all_ok(1),
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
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
    fn first_step_unavailable_skips_remaining_cleanup_and_fails_closed() {
        let mut results = BatchResults::all_ok(4);
        results.counted_exposures = Err(OnboardingRetentionRepositoryError::Unavailable);
        let harness = service(
            results,
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["counted_exposures"]
        );
    }

    #[test]
    fn mid_chain_unavailable_skips_parent_rows_and_fails_closed() {
        let mut results = BatchResults::all_ok(3);
        results.event_ingestions = Err(OnboardingRetentionRepositoryError::Unavailable);
        let harness = service(
            results,
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["counted_exposures", "product_facts", "event_ingestions",]
        );
        assert!(
            !harness
                .calls
                .lock()
                .expect("calls lock")
                .contains(&"screen_document_resolutions")
        );
        assert!(
            !harness
                .calls
                .lock()
                .expect("calls lock")
                .contains(&"audit_records")
        );
    }

    #[test]
    fn audit_unavailable_after_analytics_fails_closed_without_claiming_success() {
        let mut results = BatchResults::all_ok(3);
        results.audits = Err(OnboardingRetentionRepositoryError::Unavailable);
        let harness = service(
            results,
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(8))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            FK_SAFE_ORDER
        );
    }

    #[test]
    fn corrupt_stored_state_and_invalid_batch_limit_are_mapped() {
        let mut corrupt_results = BatchResults::all_ok(0);
        corrupt_results.counted_exposures =
            Err(OnboardingRetentionRepositoryError::CorruptStoredState);
        let corrupt = service(
            corrupt_results,
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");
        assert_eq!(
            ready(corrupt.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::CorruptStoredState)
        );

        let mut invalid_results = BatchResults::all_ok(0);
        invalid_results.audits = Err(OnboardingRetentionRepositoryError::InvalidBatchLimit);
        let invalid = service(
            invalid_results,
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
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
        let args = Arc::new(Mutex::new(Vec::new()));
        let retention = Arc::new(FakeRetentionRepository {
            calls: Arc::clone(&calls),
            args: Arc::clone(&args),
            results: BatchResults::all_ok(1),
        });
        let service = CleanupRetention::new(
            retention,
            Arc::new(FixedClock(ServerInstant::from_unix_micros(i64::MIN))),
            DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup service");

        assert_eq!(
            ready(service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert!(calls.lock().expect("calls lock").is_empty());
        assert!(args.lock().expect("args lock").is_empty());
    }

    #[test]
    fn debug_redacts_identifiers_and_excludes_binding_digest_and_sqlx() {
        let command = CleanupRetentionCommand::new(16);
        let outcome = OnboardingCleanupOutcome {
            counted_exposures: RetentionBatchOutcome::new(1),
            product_facts: RetentionBatchOutcome::new(2),
            event_ingestions: RetentionBatchOutcome::new(3),
            completion_projections: RetentionBatchOutcome::new(4),
            screen_document_resolutions: RetentionBatchOutcome::new(5),
            assignments: RetentionBatchOutcome::new(6),
            sessions: RetentionBatchOutcome::new(7),
            analysis_snapshots: RetentionBatchOutcome::new(8),
            audits: RetentionBatchOutcome::new(7),
        };
        let rendered = format!("{command:?} {outcome:?}");

        assert!(rendered.contains("batch_limit"));
        assert!(rendered.contains("exposures_deleted"));
        assert!(rendered.contains("documents_deleted"));
        assert!(rendered.contains("assignments_deleted"));
        assert!(rendered.contains("audits_deleted"));
        assert!(!rendered.contains(BINDING));
        assert!(!rendered.contains(DIGEST));
        assert!(!rendered.contains(SESSION));
        assert!(!rendered.contains("product_user"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("feature_configuration"));
        assert!(!rendered.contains("experiment_configuration"));
    }

    #[test]
    fn source_owns_rules_through_the_retention_port_without_sqlx_or_configuration_expiry() {
        let source = include_str!("cleanup_retention.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(production.contains("OnboardingRetentionRepository"));
        assert!(production.contains("delete_expired_counted_exposures"));
        assert!(production.contains("delete_expired_product_facts"));
        assert!(production.contains("delete_expired_event_ingestions"));
        assert!(production.contains("delete_expired_completion_projections"));
        assert!(production.contains("delete_expired_screen_document_resolutions"));
        assert!(production.contains("delete_expired_assignments"));
        assert!(production.contains("delete_expired_sessions"));
        assert!(production.contains("delete_expired_analysis_snapshots"));
        assert!(production.contains("delete_expired_audit_records"));
        assert!(production.contains("DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS"));
        assert!(production.contains("DEFAULT_SECURITY_AUDIT_RETENTION_MICROS"));
        assert!(production.contains("FK-safe"));
        assert!(production.contains("account_binding_id"));
        assert!(production.contains("Feature and experiment configuration"));
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("PgPool"));
        assert!(!production.contains("tokio_postgres"));
        assert!(!production.contains("ExperimentConfigurationRepository"));
        assert!(!production.contains("FeatureConfigurationRepository"));
        assert!(!production.contains("ScreenResolutionRepository"));
    }
}
