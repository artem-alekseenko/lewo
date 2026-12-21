//! Retention scheduler worker (T270, CL-001, FR-SEC-007, ADR-0001).
//!
//! Schedules and observes bounded cleanup batches by calling module-owned cleanup
//! services. Cleanup *rules* stay in those services. This composition loop never
//! issues SQL, imports SQLx, looks up an owner, or queries another module's private
//! tables. Registry registration and process lifecycle remain later tasks. The
//! `knowledge` batch (LEWO-018-T059, FR-014, FR-016) runs only while the vocabulary
//! feature is on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use identity_access::application::{
    CleanupRetention as IdentityCleanupRetention,
    CleanupRetentionCommand as IdentityCleanupCommand,
    CleanupRetentionError as IdentityCleanupError, IdentityCleanupOutcome,
};
use knowledge::application::ports::store::KnowledgeStoreError;
use knowledge::application::retention::{
    RetentionOutcome as KnowledgeRetentionOutcome, RetentionStore as KnowledgeRetentionStore,
    run_retention as run_knowledge_retention,
};
use language_profile::application::{
    CleanupRetention as LanguageProfileCleanupRetention,
    CleanupRetentionCommand as LanguageProfileCleanupCommand,
    CleanupRetentionError as LanguageProfileCleanupError, LanguageProfileCleanupOutcome,
};
use onboarding::application::{
    CleanupRetention as OnboardingCleanupRetention,
    CleanupRetentionCommand as OnboardingCleanupCommand,
    CleanupRetentionError as OnboardingCleanupError, OnboardingCleanupOutcome,
};

/// Default idle wait when a tick finds no cleanup work.
pub const DEFAULT_IDLE_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Default bounded batch size supplied to each module-owned cleanup service.
pub const DEFAULT_BATCH_LIMIT: u32 = 100;

/// Cooperative stop flag. Construction does not spawn tasks.
#[derive(Clone, Debug, Default)]
pub struct RetentionWorkerStop {
    stop: Arc<AtomicBool>,
}

impl RetentionWorkerStop {
    #[must_use]
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_stop_requested(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// Closed owning-module code for a failed cleanup batch (FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionCleanupModule {
    Identity,
    LanguageProfile,
    Onboarding,
    Knowledge,
}

/// Closed fail-closed reason for a module cleanup batch (FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionClosedReason {
    Unavailable,
    CorruptStoredState,
    InvalidBatchLimit,
}

/// Bounded worker signals. Counts and closed reason codes only (FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionWorkerSignal {
    Batch {
        identity_tombstones_deleted: u64,
        identity_audits_deleted: u64,
        language_profile_operations_compacted: u64,
        language_profile_audits_deleted: u64,
        onboarding_deleted: u64,
    },
    KnowledgeBatch {
        lookup_records_deleted: u64,
        l0_rows_deleted: u64,
    },
    Idle,
    InvalidBatchLimit,
    ModuleFailed {
        module: RetentionCleanupModule,
        reason: RetentionClosedReason,
    },
}

/// Sink for bounded retention-worker signals. Later observability wiring may adapt this.
pub trait RetentionWorkerSignals: Send + Sync {
    fn emit(&self, signal: RetentionWorkerSignal);
}

/// Discarding sink until process-level instrumentation is wired.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopRetentionWorkerSignals;

impl RetentionWorkerSignals for NoopRetentionWorkerSignals {
    fn emit(&self, _signal: RetentionWorkerSignal) {}
}

/// One bounded cleanup-batch cycle outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionWorkerTick {
    StoppedWithoutWork,
    Idle,
    Observed,
    Unavailable,
    InvalidBatchLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ObservedCounts {
    identity_tombstones_deleted: u64,
    identity_audits_deleted: u64,
    language_profile_operations_compacted: u64,
    language_profile_audits_deleted: u64,
    onboarding_deleted: u64,
    knowledge: KnowledgeRetentionOutcome,
}

impl ObservedCounts {
    fn record_identity(&mut self, outcome: IdentityCleanupOutcome) {
        self.identity_tombstones_deleted = outcome.tombstones().deleted_count();
        self.identity_audits_deleted = outcome.audits().deleted_count();
    }

    fn record_language_profile(&mut self, outcome: LanguageProfileCleanupOutcome) {
        self.language_profile_operations_compacted = outcome.compacted().deleted_count();
        self.language_profile_audits_deleted = outcome.audits().deleted_count();
    }

    fn record_onboarding(&mut self, outcome: OnboardingCleanupOutcome) {
        self.onboarding_deleted = onboarding_deleted_count(outcome);
    }

    fn has_work(self) -> bool {
        self.identity_tombstones_deleted > 0
            || self.identity_audits_deleted > 0
            || self.language_profile_operations_compacted > 0
            || self.language_profile_audits_deleted > 0
            || self.onboarding_deleted > 0
    }

    fn batch_signal(self) -> RetentionWorkerSignal {
        RetentionWorkerSignal::Batch {
            identity_tombstones_deleted: self.identity_tombstones_deleted,
            identity_audits_deleted: self.identity_audits_deleted,
            language_profile_operations_compacted: self.language_profile_operations_compacted,
            language_profile_audits_deleted: self.language_profile_audits_deleted,
            onboarding_deleted: self.onboarding_deleted,
        }
    }

    /// Emits the counts of every batch that deleted rows. Returns whether any did.
    fn emit(self, signals: &dyn RetentionWorkerSignals) -> bool {
        if self.has_work() {
            signals.emit(self.batch_signal());
        }
        if !self.knowledge.is_empty() {
            signals.emit(RetentionWorkerSignal::KnowledgeBatch {
                lookup_records_deleted: self.knowledge.lookup_records_deleted,
                l0_rows_deleted: self.knowledge.l0_rows_deleted,
            });
        }
        self.has_work() || !self.knowledge.is_empty()
    }
}

fn onboarding_deleted_count(outcome: OnboardingCleanupOutcome) -> u64 {
    outcome
        .counted_exposures()
        .deleted_count()
        .saturating_add(outcome.product_facts().deleted_count())
        .saturating_add(outcome.event_ingestions().deleted_count())
        .saturating_add(outcome.completion_projections().deleted_count())
        .saturating_add(outcome.screen_document_resolutions().deleted_count())
        .saturating_add(outcome.assignments().deleted_count())
        .saturating_add(outcome.sessions().deleted_count())
        .saturating_add(outcome.analysis_snapshots().deleted_count())
        .saturating_add(outcome.audits().deleted_count())
}

fn identity_reason(error: IdentityCleanupError) -> RetentionClosedReason {
    match error {
        IdentityCleanupError::Unavailable | IdentityCleanupError::InvalidRetentionHorizon => {
            RetentionClosedReason::Unavailable
        }
        IdentityCleanupError::CorruptStoredState => RetentionClosedReason::CorruptStoredState,
        IdentityCleanupError::InvalidBatchLimit => RetentionClosedReason::InvalidBatchLimit,
    }
}

fn language_profile_reason(error: LanguageProfileCleanupError) -> RetentionClosedReason {
    match error {
        LanguageProfileCleanupError::Unavailable
        | LanguageProfileCleanupError::InvalidRetentionHorizon => {
            RetentionClosedReason::Unavailable
        }
        LanguageProfileCleanupError::CorruptStoredState => {
            RetentionClosedReason::CorruptStoredState
        }
        LanguageProfileCleanupError::InvalidBatchLimit => RetentionClosedReason::InvalidBatchLimit,
    }
}

fn onboarding_reason(error: OnboardingCleanupError) -> RetentionClosedReason {
    match error {
        OnboardingCleanupError::Unavailable | OnboardingCleanupError::InvalidRetentionHorizon => {
            RetentionClosedReason::Unavailable
        }
        OnboardingCleanupError::CorruptStoredState => RetentionClosedReason::CorruptStoredState,
        OnboardingCleanupError::InvalidBatchLimit => RetentionClosedReason::InvalidBatchLimit,
    }
}

fn knowledge_reason(error: KnowledgeStoreError) -> RetentionClosedReason {
    match error {
        KnowledgeStoreError::Unavailable
        | KnowledgeStoreError::Deadlock
        | KnowledgeStoreError::SourceVersionReplaced => RetentionClosedReason::Unavailable,
        KnowledgeStoreError::InvalidStoredRow => RetentionClosedReason::CorruptStoredState,
    }
}

/// Tokio poll loop over public identity, language-profile, onboarding, and knowledge
/// cleanup services.
pub struct RetentionWorker {
    identity: IdentityCleanupRetention,
    language_profile: LanguageProfileCleanupRetention,
    onboarding: OnboardingCleanupRetention,
    knowledge: Option<Arc<dyn KnowledgeRetentionStore>>,
    batch_limit: u32,
    signals: Arc<dyn RetentionWorkerSignals>,
    idle_poll_interval: Duration,
}

impl RetentionWorker {
    #[must_use]
    pub fn new(
        identity: IdentityCleanupRetention,
        language_profile: LanguageProfileCleanupRetention,
        onboarding: OnboardingCleanupRetention,
        batch_limit: u32,
        signals: Arc<dyn RetentionWorkerSignals>,
        idle_poll_interval: Duration,
    ) -> Self {
        Self {
            identity,
            language_profile,
            onboarding,
            knowledge: None,
            batch_limit,
            signals,
            idle_poll_interval,
        }
    }

    /// Adds `knowledge` retention; `None` while the vocabulary feature is off.
    #[must_use]
    pub fn with_knowledge(mut self, store: Option<Arc<dyn KnowledgeRetentionStore>>) -> Self {
        self.knowledge = store;
        self
    }

    /// Drain bounded cleanup batches until [`RetentionWorkerStop::request_stop`]. Does not spawn.
    pub async fn run_until_stopped(&self, stop: &RetentionWorkerStop) {
        loop {
            if stop.is_stop_requested() {
                return;
            }
            let tick = self.tick(stop).await;
            match tick {
                RetentionWorkerTick::Observed => {}
                RetentionWorkerTick::Idle
                | RetentionWorkerTick::Unavailable
                | RetentionWorkerTick::InvalidBatchLimit
                | RetentionWorkerTick::StoppedWithoutWork => {
                    if stop.is_stop_requested() {
                        return;
                    }
                    tokio::time::sleep(self.idle_poll_interval).await;
                }
            }
        }
    }

    /// One bounded orchestration cycle. Never queries another module's private tables.
    ///
    /// Each owning module is invoked independently with the same identifier-free batch
    /// limit. A failure in one module is observed and does not skip the remaining owners.
    pub async fn tick(&self, stop: &RetentionWorkerStop) -> RetentionWorkerTick {
        if stop.is_stop_requested() {
            return RetentionWorkerTick::StoppedWithoutWork;
        }
        if self.batch_limit == 0 {
            self.signals.emit(RetentionWorkerSignal::InvalidBatchLimit);
            return RetentionWorkerTick::InvalidBatchLimit;
        }

        let mut counts = ObservedCounts::default();
        let mut unavailable = false;

        if stop.is_stop_requested() {
            return RetentionWorkerTick::StoppedWithoutWork;
        }
        match self
            .identity
            .cleanup(IdentityCleanupCommand::new(self.batch_limit))
            .await
        {
            Ok(outcome) => counts.record_identity(outcome),
            Err(error) => {
                unavailable = true;
                self.signals.emit(RetentionWorkerSignal::ModuleFailed {
                    module: RetentionCleanupModule::Identity,
                    reason: identity_reason(error),
                });
            }
        }

        if stop.is_stop_requested() {
            return self.finish(counts, unavailable);
        }
        match self
            .language_profile
            .cleanup(LanguageProfileCleanupCommand::new(self.batch_limit))
            .await
        {
            Ok(outcome) => counts.record_language_profile(outcome),
            Err(error) => {
                unavailable = true;
                self.signals.emit(RetentionWorkerSignal::ModuleFailed {
                    module: RetentionCleanupModule::LanguageProfile,
                    reason: language_profile_reason(error),
                });
            }
        }

        if stop.is_stop_requested() {
            return self.finish(counts, unavailable);
        }
        match self
            .onboarding
            .cleanup(OnboardingCleanupCommand::new(self.batch_limit))
            .await
        {
            Ok(outcome) => counts.record_onboarding(outcome),
            Err(error) => {
                unavailable = true;
                self.signals.emit(RetentionWorkerSignal::ModuleFailed {
                    module: RetentionCleanupModule::Onboarding,
                    reason: onboarding_reason(error),
                });
            }
        }

        if let Some(store) = &self.knowledge {
            if stop.is_stop_requested() {
                return self.finish(counts, unavailable);
            }
            match run_knowledge_retention(store.as_ref(), self.batch_limit).await {
                Ok(outcome) => counts.knowledge = outcome,
                Err(error) => {
                    unavailable = true;
                    self.signals.emit(RetentionWorkerSignal::ModuleFailed {
                        module: RetentionCleanupModule::Knowledge,
                        reason: knowledge_reason(error),
                    });
                }
            }
        }

        self.finish(counts, unavailable)
    }

    fn finish(&self, counts: ObservedCounts, unavailable: bool) -> RetentionWorkerTick {
        let deleted = counts.emit(self.signals.as_ref());
        if unavailable {
            RetentionWorkerTick::Unavailable
        } else if deleted {
            RetentionWorkerTick::Observed
        } else {
            self.signals.emit(RetentionWorkerSignal::Idle);
            RetentionWorkerTick::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use identity_access::application::ports::{
        IdentityRetentionRepository, IdentityRetentionRepositoryError,
        RetentionBatchOutcome as IdentityBatch,
    };
    use language_profile::application::DEFAULT_FULL_OPERATION_RETENTION_MICROS;
    use language_profile::application::ports::retention_repository::{
        LanguageProfileRetentionRepository, LanguageProfileRetentionRepositoryError,
        RetentionBatchOutcome as ProfileBatch,
    };
    use onboarding::application::ports::{
        OnboardingRetentionRepository, OnboardingRetentionRepositoryError,
        RetentionBatchOutcome as OnboardingBatch,
    };
    use shared_kernel::{ServerClock, ServerInstant};

    const NOW_MICROS: i64 = 400 * 24 * 60 * 60 * 1_000_000;
    const SUBJECT: &str = "leaked-subject-xyz";
    const BINDING: &str = "account-binding-leaked";
    const SESSION: &str = "22222222-2222-4222-8111-222222222222";

    #[derive(Clone)]
    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    fn clock() -> Arc<dyn ServerClock + Send + Sync> {
        Arc::new(FixedClock(ServerInstant::from_unix_micros(NOW_MICROS)))
    }

    #[derive(Clone)]
    struct RecordingSignals {
        events: Arc<Mutex<Vec<RetentionWorkerSignal>>>,
    }

    impl RecordingSignals {
        fn new() -> Self {
            Self {
                events: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn snapshot(&self) -> Vec<RetentionWorkerSignal> {
            self.events.lock().expect("signals").clone()
        }
    }

    impl RetentionWorkerSignals for RecordingSignals {
        fn emit(&self, signal: RetentionWorkerSignal) {
            self.events.lock().expect("signals").push(signal);
        }
    }

    #[derive(Clone)]
    struct FakeIdentityRetention {
        calls: Arc<Mutex<Vec<&'static str>>>,
        batch_limits: Arc<Mutex<Vec<u32>>>,
        tombstones: Result<IdentityBatch, IdentityRetentionRepositoryError>,
        audits: Result<IdentityBatch, IdentityRetentionRepositoryError>,
        stop_on_call: Option<RetentionWorkerStop>,
    }

    #[async_trait]
    impl IdentityRetentionRepository for FakeIdentityRetention {
        async fn delete_expired_tombstones(
            &self,
            _now: ServerInstant,
            batch_limit: u32,
        ) -> Result<IdentityBatch, IdentityRetentionRepositoryError> {
            if let Some(stop) = &self.stop_on_call {
                stop.request_stop();
            }
            self.calls
                .lock()
                .expect("calls")
                .push("identity_tombstones");
            self.batch_limits.lock().expect("limits").push(batch_limit);
            self.tombstones
        }

        async fn delete_expired_audit_records(
            &self,
            _occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<IdentityBatch, IdentityRetentionRepositoryError> {
            self.calls.lock().expect("calls").push("identity_audits");
            self.batch_limits.lock().expect("limits").push(batch_limit);
            self.audits
        }
    }

    #[derive(Clone)]
    struct FakeProfileRetention {
        calls: Arc<Mutex<Vec<&'static str>>>,
        batch_limits: Arc<Mutex<Vec<u32>>>,
        compacted: Result<ProfileBatch, LanguageProfileRetentionRepositoryError>,
        audits: Result<ProfileBatch, LanguageProfileRetentionRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileRetentionRepository for FakeProfileRetention {
        async fn compact_expired_full_operations(
            &self,
            _now: ServerInstant,
            _eligible_before: ServerInstant,
            batch_limit: u32,
        ) -> Result<ProfileBatch, LanguageProfileRetentionRepositoryError> {
            self.calls.lock().expect("calls").push("profile_compact");
            self.batch_limits.lock().expect("limits").push(batch_limit);
            self.compacted
        }

        async fn delete_expired_audit_records(
            &self,
            _occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<ProfileBatch, LanguageProfileRetentionRepositoryError> {
            self.calls.lock().expect("calls").push("profile_audits");
            self.batch_limits.lock().expect("limits").push(batch_limit);
            self.audits
        }
    }

    #[derive(Clone)]
    struct FakeOnboardingRetention {
        calls: Arc<Mutex<Vec<&'static str>>>,
        batch_limits: Arc<Mutex<Vec<u32>>>,
        result: Result<OnboardingBatch, OnboardingRetentionRepositoryError>,
    }

    impl FakeOnboardingRetention {
        fn record(
            &self,
            name: &'static str,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.calls.lock().expect("calls").push(name);
            self.batch_limits.lock().expect("limits").push(batch_limit);
            self.result
        }
    }

    #[async_trait]
    impl OnboardingRetentionRepository for FakeOnboardingRetention {
        async fn delete_expired_counted_exposures(
            &self,
            _received_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_exposures", batch_limit)
        }

        async fn delete_expired_product_facts(
            &self,
            _received_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_facts", batch_limit)
        }

        async fn delete_expired_event_ingestions(
            &self,
            _created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_events", batch_limit)
        }

        async fn delete_expired_completion_projections(
            &self,
            _accepted_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_completions", batch_limit)
        }

        async fn delete_expired_screen_document_resolutions(
            &self,
            _created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_documents", batch_limit)
        }

        async fn delete_expired_assignments(
            &self,
            _assigned_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_assignments", batch_limit)
        }

        async fn delete_expired_sessions(
            &self,
            _created_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_sessions", batch_limit)
        }

        async fn delete_expired_analysis_snapshots(
            &self,
            _now: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_snapshots", batch_limit)
        }

        async fn delete_expired_audit_records(
            &self,
            _occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<OnboardingBatch, OnboardingRetentionRepositoryError> {
            self.record("onboarding_audits", batch_limit)
        }
    }

    struct WorkerHarness {
        worker: RetentionWorker,
        identity_calls: Arc<Mutex<Vec<&'static str>>>,
        profile_calls: Arc<Mutex<Vec<&'static str>>>,
        onboarding_calls: Arc<Mutex<Vec<&'static str>>>,
        signals: RecordingSignals,
    }

    struct CleanupFakes {
        identity: FakeIdentityRetention,
        profile: FakeProfileRetention,
        onboarding: FakeOnboardingRetention,
    }

    fn ok_identity() -> FakeIdentityRetention {
        FakeIdentityRetention {
            calls: Arc::new(Mutex::new(Vec::new())),
            batch_limits: Arc::new(Mutex::new(Vec::new())),
            tombstones: Ok(IdentityBatch::new(0)),
            audits: Ok(IdentityBatch::new(0)),
            stop_on_call: None,
        }
    }

    fn ok_profile() -> FakeProfileRetention {
        FakeProfileRetention {
            calls: Arc::new(Mutex::new(Vec::new())),
            batch_limits: Arc::new(Mutex::new(Vec::new())),
            compacted: Ok(ProfileBatch::new(0)),
            audits: Ok(ProfileBatch::new(0)),
        }
    }

    fn ok_onboarding() -> FakeOnboardingRetention {
        FakeOnboardingRetention {
            calls: Arc::new(Mutex::new(Vec::new())),
            batch_limits: Arc::new(Mutex::new(Vec::new())),
            result: Ok(OnboardingBatch::new(0)),
        }
    }

    fn harness_from(
        fakes: CleanupFakes,
        batch_limit: u32,
        signals: RecordingSignals,
    ) -> WorkerHarness {
        let identity_calls = Arc::clone(&fakes.identity.calls);
        let profile_calls = Arc::clone(&fakes.profile.calls);
        let onboarding_calls = Arc::clone(&fakes.onboarding.calls);

        let identity = IdentityCleanupRetention::new(
            Arc::new(fakes.identity),
            clock(),
            identity_access::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("identity cleanup");
        let language_profile = LanguageProfileCleanupRetention::new(
            Arc::new(fakes.profile),
            clock(),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            language_profile::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("profile cleanup");
        let onboarding = OnboardingCleanupRetention::new(
            Arc::new(fakes.onboarding),
            clock(),
            onboarding::application::DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
            onboarding::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("onboarding cleanup");

        let signals_clone = signals.clone();
        let worker = RetentionWorker::new(
            identity,
            language_profile,
            onboarding,
            batch_limit,
            Arc::new(signals),
            Duration::ZERO,
        );

        WorkerHarness {
            worker,
            identity_calls,
            profile_calls,
            onboarding_calls,
            signals: signals_clone,
        }
    }

    fn harness(
        identity: FakeIdentityRetention,
        profile: FakeProfileRetention,
        onboarding: FakeOnboardingRetention,
        batch_limit: u32,
        signals: RecordingSignals,
    ) -> WorkerHarness {
        harness_from(
            CleanupFakes {
                identity,
                profile,
                onboarding,
            },
            batch_limit,
            signals,
        )
    }

    #[test]
    fn retention_worker_source_does_not_query_private_tables_or_drivers() {
        let source = include_str!("retention_worker.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("SELECT"));
        assert!(!production.contains("INSERT"));
        assert!(!production.contains("UPDATE"));
        assert!(!production.contains("DELETE"));
        assert!(!production.contains("FOR UPDATE"));
        assert!(!production.contains("SKIP LOCKED"));
        assert!(!production.contains("identity_access."));
        assert!(!production.contains("language_profile."));
        assert!(!production.contains("onboarding."));
        assert!(!production.contains("infrastructure"));
        assert!(!production.contains("PgPool"));
        assert!(!production.contains("ProductUserId"));
        assert!(!production.contains("AccountBindingId"));
        assert!(production.contains("IdentityCleanupRetention"));
        assert!(production.contains("LanguageProfileCleanupRetention"));
        assert!(production.contains("OnboardingCleanupRetention"));
    }

    #[tokio::test]
    async fn retention_tick_schedules_bounded_batches_through_module_owned_cleanup_services() {
        let mut identity = ok_identity();
        identity.tombstones = Ok(IdentityBatch::new(2));
        identity.audits = Ok(IdentityBatch::new(3));
        let mut profile = ok_profile();
        profile.compacted = Ok(ProfileBatch::new(4));
        profile.audits = Ok(ProfileBatch::new(5));
        let mut onboarding = ok_onboarding();
        onboarding.result = Ok(OnboardingBatch::new(1));
        let identity_limits = Arc::clone(&identity.batch_limits);
        let profile_limits = Arc::clone(&profile.batch_limits);
        let onboarding_limits = Arc::clone(&onboarding.batch_limits);
        let signals = RecordingSignals::new();
        let harness = harness(identity, profile, onboarding, 25, signals);
        let stop = RetentionWorkerStop::new();

        assert_eq!(
            harness.worker.tick(&stop).await,
            RetentionWorkerTick::Observed
        );
        assert_eq!(
            harness.identity_calls.lock().expect("identity").as_slice(),
            ["identity_tombstones", "identity_audits"]
        );
        assert_eq!(
            harness.profile_calls.lock().expect("profile").as_slice(),
            ["profile_compact", "profile_audits"]
        );
        assert_eq!(
            harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .as_slice(),
            [
                "onboarding_exposures",
                "onboarding_facts",
                "onboarding_events",
                "onboarding_completions",
                "onboarding_documents",
                "onboarding_assignments",
                "onboarding_sessions",
                "onboarding_snapshots",
                "onboarding_audits",
            ]
        );
        assert_eq!(
            identity_limits.lock().expect("identity limits").as_slice(),
            [25, 25]
        );
        assert_eq!(
            profile_limits.lock().expect("profile limits").as_slice(),
            [25, 25]
        );
        assert!(
            onboarding_limits
                .lock()
                .expect("onboarding limits")
                .iter()
                .all(|limit| *limit == 25)
        );
        let emitted = harness.signals.snapshot();
        assert!(emitted.contains(&RetentionWorkerSignal::Batch {
            identity_tombstones_deleted: 2,
            identity_audits_deleted: 3,
            language_profile_operations_compacted: 4,
            language_profile_audits_deleted: 5,
            onboarding_deleted: 9,
        }));
        let rendered = format!("{emitted:?}");
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(BINDING));
        assert!(!rendered.contains(SESSION));
        assert!(!rendered.contains("product_user"));
        assert!(!rendered.contains("account_binding"));
    }

    /// Records the retention days and limit of each deletion.
    struct FakeKnowledgeRetention {
        calls: Mutex<Vec<(&'static str, u32, u32)>>,
        l0: Result<u64, KnowledgeStoreError>,
    }

    #[async_trait]
    impl KnowledgeRetentionStore for FakeKnowledgeRetention {
        async fn delete_lookup_records(
            &self,
            retention_days: u32,
            limit: u32,
        ) -> Result<u64, KnowledgeStoreError> {
            let call = ("lookup_records", retention_days, limit);
            self.calls.lock().expect("calls").push(call);
            Ok(3)
        }

        async fn delete_expired_l0_rows(&self, limit: u32) -> Result<u64, KnowledgeStoreError> {
            self.calls.lock().expect("calls").push(("l0", 0, limit));
            self.l0
        }
    }

    fn fake_knowledge(l0: Result<u64, KnowledgeStoreError>) -> Arc<FakeKnowledgeRetention> {
        Arc::new(FakeKnowledgeRetention {
            calls: Mutex::new(Vec::new()),
            l0,
        })
    }

    async fn knowledge_tick(
        store: Arc<FakeKnowledgeRetention>,
    ) -> (RetentionWorkerTick, Vec<RetentionWorkerSignal>) {
        let signals = RecordingSignals::new();
        let harness = harness(ok_identity(), ok_profile(), ok_onboarding(), 25, signals);
        let worker = harness.worker.with_knowledge(Some(store));
        let tick = worker.tick(&RetentionWorkerStop::new()).await;
        (tick, harness.signals.snapshot())
    }

    #[tokio::test]
    async fn retention_tick_deletes_expired_knowledge_rows_and_signals_counts() {
        let store = fake_knowledge(Ok(7));
        let (tick, signals) = knowledge_tick(Arc::clone(&store)).await;
        assert_eq!(tick, RetentionWorkerTick::Observed);
        assert_eq!(
            store.calls.lock().expect("calls").as_slice(),
            [("lookup_records", 60, 25), ("l0", 0, 10_000)]
        );
        assert_eq!(
            signals,
            [RetentionWorkerSignal::KnowledgeBatch {
                lookup_records_deleted: 3,
                l0_rows_deleted: 7,
            }]
        );
    }

    #[tokio::test]
    async fn retention_tick_reports_failed_knowledge_deletion() {
        let store = fake_knowledge(Err(KnowledgeStoreError::Unavailable));
        let (tick, signals) = knowledge_tick(store).await;
        assert_eq!(tick, RetentionWorkerTick::Unavailable);
        assert_eq!(
            signals,
            [RetentionWorkerSignal::ModuleFailed {
                module: RetentionCleanupModule::Knowledge,
                reason: RetentionClosedReason::Unavailable,
            }]
        );
    }

    #[tokio::test]
    async fn retention_tick_idle_is_idempotent_success_without_identifiers() {
        let signals = RecordingSignals::new();
        let harness = harness(ok_identity(), ok_profile(), ok_onboarding(), 8, signals);
        let stop = RetentionWorkerStop::new();
        assert_eq!(harness.worker.tick(&stop).await, RetentionWorkerTick::Idle);
        assert!(!harness.identity_calls.lock().expect("identity").is_empty());
        assert!(!harness.profile_calls.lock().expect("profile").is_empty());
        assert!(
            !harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .is_empty()
        );
        assert_eq!(
            harness.signals.snapshot(),
            vec![RetentionWorkerSignal::Idle]
        );
    }

    #[tokio::test]
    async fn retention_zero_batch_limit_fails_closed_without_calling_cleanup_services() {
        let signals = RecordingSignals::new();
        let harness = harness(ok_identity(), ok_profile(), ok_onboarding(), 0, signals);
        let stop = RetentionWorkerStop::new();
        assert_eq!(
            harness.worker.tick(&stop).await,
            RetentionWorkerTick::InvalidBatchLimit
        );
        assert!(harness.identity_calls.lock().expect("identity").is_empty());
        assert!(harness.profile_calls.lock().expect("profile").is_empty());
        assert!(
            harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .is_empty()
        );
        assert_eq!(
            harness.signals.snapshot(),
            vec![RetentionWorkerSignal::InvalidBatchLimit]
        );
    }

    #[tokio::test]
    async fn retention_mapping_unavailable_still_schedules_independent_module_batches() {
        let mut identity = ok_identity();
        identity.tombstones = Err(IdentityRetentionRepositoryError::Unavailable);
        let mut profile = ok_profile();
        profile.compacted = Ok(ProfileBatch::new(2));
        let mut onboarding = ok_onboarding();
        onboarding.result = Ok(OnboardingBatch::new(1));
        let signals = RecordingSignals::new();
        let harness = harness(identity, profile, onboarding, 8, signals);
        let stop = RetentionWorkerStop::new();
        assert_eq!(
            harness.worker.tick(&stop).await,
            RetentionWorkerTick::Unavailable
        );
        assert_eq!(
            harness.identity_calls.lock().expect("identity").as_slice(),
            ["identity_tombstones"]
        );
        assert_eq!(
            harness.profile_calls.lock().expect("profile").as_slice(),
            ["profile_compact", "profile_audits"]
        );
        assert!(
            !harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .is_empty()
        );
        let emitted = harness.signals.snapshot();
        assert!(emitted.contains(&RetentionWorkerSignal::ModuleFailed {
            module: RetentionCleanupModule::Identity,
            reason: RetentionClosedReason::Unavailable,
        }));
        assert!(emitted.contains(&RetentionWorkerSignal::Batch {
            identity_tombstones_deleted: 0,
            identity_audits_deleted: 0,
            language_profile_operations_compacted: 2,
            language_profile_audits_deleted: 0,
            onboarding_deleted: 9,
        }));
    }

    #[tokio::test]
    async fn retention_tick_stops_without_work_when_stop_is_already_requested() {
        let signals = RecordingSignals::new();
        let harness = harness(ok_identity(), ok_profile(), ok_onboarding(), 8, signals);
        let stop = RetentionWorkerStop::new();
        stop.request_stop();
        assert_eq!(
            harness.worker.tick(&stop).await,
            RetentionWorkerTick::StoppedWithoutWork
        );
        assert!(harness.identity_calls.lock().expect("identity").is_empty());
        assert!(harness.profile_calls.lock().expect("profile").is_empty());
        assert!(
            harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .is_empty()
        );
        assert!(harness.signals.snapshot().is_empty());
    }

    #[tokio::test]
    async fn retention_tick_skips_remaining_modules_when_stop_is_requested_after_mapping() {
        let stop = RetentionWorkerStop::new();
        let mut identity = ok_identity();
        identity.tombstones = Ok(IdentityBatch::new(1));
        identity.stop_on_call = Some(stop.clone());
        let signals = RecordingSignals::new();
        let harness = harness(identity, ok_profile(), ok_onboarding(), 8, signals);
        assert_eq!(
            harness.worker.tick(&stop).await,
            RetentionWorkerTick::Observed
        );
        assert!(!harness.identity_calls.lock().expect("identity").is_empty());
        assert!(harness.profile_calls.lock().expect("profile").is_empty());
        assert!(
            harness
                .onboarding_calls
                .lock()
                .expect("onboarding")
                .is_empty()
        );
        assert!(
            harness
                .signals
                .snapshot()
                .contains(&RetentionWorkerSignal::Batch {
                    identity_tombstones_deleted: 1,
                    identity_audits_deleted: 0,
                    language_profile_operations_compacted: 0,
                    language_profile_audits_deleted: 0,
                    onboarding_deleted: 0,
                })
        );
    }

    #[tokio::test]
    async fn retention_run_until_stopped_returns_immediately_when_stop_is_already_requested() {
        let mut identity = ok_identity();
        identity.tombstones = Ok(IdentityBatch::new(1));
        let signals = RecordingSignals::new();
        let harness = harness(identity, ok_profile(), ok_onboarding(), 8, signals);
        let stop = RetentionWorkerStop::new();
        stop.request_stop();
        harness.worker.run_until_stopped(&stop).await;
        assert!(harness.identity_calls.lock().expect("identity").is_empty());
        assert!(harness.signals.snapshot().is_empty());
    }

    #[test]
    fn retention_registry_construction_still_starts_no_tasks() {
        let registry = crate::workers::WorkerRegistry::new();
        assert!(registry.starts_no_tasks());
        assert!(registry.is_empty());
    }

    #[test]
    fn retention_signals_debug_excludes_identifiers_and_secrets() {
        let signal = RetentionWorkerSignal::Batch {
            identity_tombstones_deleted: 1,
            identity_audits_deleted: 2,
            language_profile_operations_compacted: 3,
            language_profile_audits_deleted: 4,
            onboarding_deleted: 5,
        };
        let rendered = format!("{signal:?}");
        assert!(rendered.contains("identity_tombstones_deleted"));
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(BINDING));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
    }
}
