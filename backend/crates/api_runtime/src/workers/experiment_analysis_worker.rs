//! Experiment-analysis worker loop (T180, FR-EXP-013..015, ADR-0006, ADR-0001).
//!
//! Orchestrates mature-window wait → outbox-watermark verify → `decide_experiment`
//! → one immutable persist per cutoff → protection-regression delivery stop.
//! SQL, locking, and private tables remain in the owning modules. Registry
//! registration and process lifecycle remain later tasks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use language_profile::application::{ProfileOutbox, ProfileOutboxWatermark};
use onboarding::application::{
    ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepository,
    ExperimentAnalysisSnapshotRepository, ExperimentDecision, ExperimentOutboxWatermark,
    OUTCOME_RULE_VERSION, OnboardingExperimentStopReason, PersistExperimentAnalysisOutcome,
    StopExperimentDelivery, StopExperimentDeliveryCommand, StopExperimentDeliveryError,
    decide_experiment,
};
use shared_kernel::{ServerClock, ServerInstant};

/// Reviewed 24-hour outcome window used as the immutable cutoff grain (CL-003).
const ANALYSIS_CUTOFF_GRAIN_MICROS: i64 = 24 * 60 * 60 * 1_000_000;

/// Default idle wait when a tick finds no persistable mature analysis.
pub const DEFAULT_IDLE_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Cooperative stop flag. Construction does not spawn tasks.
#[derive(Clone, Debug, Default)]
pub struct ExperimentAnalysisWorkerStop {
    stop: Arc<AtomicBool>,
}

impl ExperimentAnalysisWorkerStop {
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

/// Bounded worker signals. Counts and closed reason codes only (FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentAnalysisWorkerSignal {
    Backlog {
        eligible_count: u64,
        delayed_count: u64,
        exhausted_count: u64,
    },
    WaitingForMatureWindows,
    PendingOutboxBacklog,
    Persisted {
        decision: ExperimentDecision,
    },
    AlreadyPersisted {
        decision: ExperimentDecision,
    },
    /// Bounded derived completion/abandonment counts at analysis persist (FR-OBS-002).
    DerivedOutcomes {
        abandonments: u64,
        completions: u64,
    },
    SafetyStopInvoked,
    OutboxUnavailable,
    AnalysisUnavailable,
    PersistUnavailable,
    StopUnavailable,
}

/// Sink for bounded experiment-analysis worker signals.
pub trait ExperimentAnalysisWorkerSignals: Send + Sync {
    fn emit(&self, signal: ExperimentAnalysisWorkerSignal);
}

/// Discarding sink until process-level instrumentation is wired.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopExperimentAnalysisWorkerSignals;

impl ExperimentAnalysisWorkerSignals for NoopExperimentAnalysisWorkerSignals {
    fn emit(&self, _signal: ExperimentAnalysisWorkerSignal) {}
}

/// One mature-window / watermark / decide / persist cycle outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentAnalysisWorkerTick {
    StoppedWithoutWork,
    WaitingForMatureWindows,
    PendingOutboxBacklog,
    AlreadyPersisted,
    Persisted,
    SafetyStopped,
    OutboxUnavailable,
    AnalysisUnavailable,
    PersistUnavailable,
    StopUnavailable,
}

/// Align `now` to the reviewed 24-hour outcome window so one cutoff is reused on restart.
#[must_use]
pub fn analysis_cutoff_at(now: ServerInstant) -> ServerInstant {
    let micros = now.as_unix_micros();
    let aligned = micros
        .div_euclid(ANALYSIS_CUTOFF_GRAIN_MICROS)
        .saturating_mul(ANALYSIS_CUTOFF_GRAIN_MICROS);
    ServerInstant::from_unix_micros(aligned)
}

/// First cutoff after the 24-hour grain that contains `now`.
/// The snapshot for the current grain cannot change before this instant.
#[must_use]
fn next_analysis_cutoff(now: ServerInstant) -> ServerInstant {
    let next = analysis_cutoff_at(now)
        .as_unix_micros()
        .saturating_add(ANALYSIS_CUTOFF_GRAIN_MICROS);
    ServerInstant::from_unix_micros(next)
}

fn map_outbox_watermark(watermark: ProfileOutboxWatermark) -> ExperimentOutboxWatermark {
    ExperimentOutboxWatermark::new(
        watermark.eligible_count(),
        watermark.delayed_count(),
        watermark.exhausted_count(),
        watermark.oldest_eligible_occurred_at(),
    )
}

/// Tokio poll loop over public language_profile and onboarding ports.
pub struct ExperimentAnalysisWorker {
    outbox: ProfileOutbox,
    facts: Arc<dyn ExperimentAnalysisFactsRepository>,
    snapshots: Arc<dyn ExperimentAnalysisSnapshotRepository>,
    stop_delivery: StopExperimentDelivery,
    clock: Arc<dyn ServerClock + Send + Sync>,
    signals: Arc<dyn ExperimentAnalysisWorkerSignals>,
    idle_poll_interval: Duration,
}

impl ExperimentAnalysisWorker {
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "worker construction injects each public port independently"
    )]
    pub fn new(
        outbox: ProfileOutbox,
        facts: Arc<dyn ExperimentAnalysisFactsRepository>,
        snapshots: Arc<dyn ExperimentAnalysisSnapshotRepository>,
        stop_delivery: StopExperimentDelivery,
        clock: Arc<dyn ServerClock + Send + Sync>,
        signals: Arc<dyn ExperimentAnalysisWorkerSignals>,
        idle_poll_interval: Duration,
    ) -> Self {
        Self {
            outbox,
            facts,
            snapshots,
            stop_delivery,
            clock,
            signals,
            idle_poll_interval,
        }
    }

    /// Drain analysis cycles until [`ExperimentAnalysisWorkerStop::request_stop`]. Does not spawn.
    ///
    /// A `safety_stopped` decision invokes delivery stop inside the tick that found it.
    /// `AlreadyPersisted` and a successful `SafetyStopped` then wait for the next 24-hour grain.
    /// A failed stop, and any cutoff that is not yet persistable, keeps the short idle poll.
    /// `Persisted` is followed by one immediate tick, which observes the stored snapshot.
    pub async fn run_until_stopped(&self, stop: &ExperimentAnalysisWorkerStop) {
        loop {
            if stop.is_stop_requested() {
                return;
            }
            let tick = self.tick(stop).await;
            match tick {
                ExperimentAnalysisWorkerTick::Persisted => {}
                ExperimentAnalysisWorkerTick::AlreadyPersisted
                | ExperimentAnalysisWorkerTick::SafetyStopped => {
                    self.wait_until_next_cutoff(stop).await;
                }
                ExperimentAnalysisWorkerTick::WaitingForMatureWindows
                | ExperimentAnalysisWorkerTick::PendingOutboxBacklog
                | ExperimentAnalysisWorkerTick::OutboxUnavailable
                | ExperimentAnalysisWorkerTick::AnalysisUnavailable
                | ExperimentAnalysisWorkerTick::PersistUnavailable
                | ExperimentAnalysisWorkerTick::StopUnavailable
                | ExperimentAnalysisWorkerTick::StoppedWithoutWork => {
                    if stop.is_stop_requested() {
                        return;
                    }
                    tokio::time::sleep(self.idle_poll_interval).await;
                }
            }
        }
    }

    /// Park until the next analysis grain, waking at the idle interval so stop stays within drain.
    async fn wait_until_next_cutoff(&self, stop: &ExperimentAnalysisWorkerStop) {
        let next = next_analysis_cutoff(self.clock.now());
        loop {
            if stop.is_stop_requested() || self.clock.now() >= next {
                return;
            }
            if self.idle_poll_interval.is_zero() {
                tokio::task::yield_now().await;
            } else {
                tokio::time::sleep(self.idle_poll_interval).await;
            }
        }
    }

    /// One bounded orchestration cycle. Never queries another module's private tables.
    pub async fn tick(&self, stop: &ExperimentAnalysisWorkerStop) -> ExperimentAnalysisWorkerTick {
        if stop.is_stop_requested() {
            return ExperimentAnalysisWorkerTick::StoppedWithoutWork;
        }

        let cutoff = analysis_cutoff_at(self.clock.now());
        match self
            .snapshots
            .load_language_profile_onboarding_snapshot(cutoff)
            .await
        {
            Ok(Some(existing)) => {
                return self
                    .finish_existing(
                        existing.decision(),
                        ExperimentAnalysisWorkerTick::AlreadyPersisted,
                    )
                    .await;
            }
            Ok(None) => {}
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::AnalysisUnavailable);
                return ExperimentAnalysisWorkerTick::AnalysisUnavailable;
            }
        }

        if stop.is_stop_requested() {
            return ExperimentAnalysisWorkerTick::StoppedWithoutWork;
        }

        let watermark = match self.outbox.eligible_backlog().await {
            Ok(watermark) => watermark,
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::OutboxUnavailable);
                return ExperimentAnalysisWorkerTick::OutboxUnavailable;
            }
        };
        self.emit_watermark(watermark);
        let input_watermark = map_outbox_watermark(watermark);
        if !input_watermark.is_drained() {
            self.signals
                .emit(ExperimentAnalysisWorkerSignal::PendingOutboxBacklog);
            return ExperimentAnalysisWorkerTick::PendingOutboxBacklog;
        }

        if stop.is_stop_requested() {
            return ExperimentAnalysisWorkerTick::StoppedWithoutWork;
        }

        let facts = match self
            .facts
            .load_language_profile_onboarding_analysis_facts(cutoff)
            .await
        {
            Ok(ExperimentAnalysisFactsOutcome::WaitingForMatureWindows) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::WaitingForMatureWindows);
                return ExperimentAnalysisWorkerTick::WaitingForMatureWindows;
            }
            Ok(ExperimentAnalysisFactsOutcome::Ready(facts)) if facts.windows_are_mature() => facts,
            Ok(ExperimentAnalysisFactsOutcome::Ready(_)) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::WaitingForMatureWindows);
                return ExperimentAnalysisWorkerTick::WaitingForMatureWindows;
            }
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::AnalysisUnavailable);
                return ExperimentAnalysisWorkerTick::AnalysisUnavailable;
            }
        };

        let input = match facts.analysis_input(cutoff, input_watermark) {
            Ok(input) => input,
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::AnalysisUnavailable);
                return ExperimentAnalysisWorkerTick::AnalysisUnavailable;
            }
        };
        let snapshot = match decide_experiment(OUTCOME_RULE_VERSION, &input) {
            Ok(snapshot) => snapshot,
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::AnalysisUnavailable);
                return ExperimentAnalysisWorkerTick::AnalysisUnavailable;
            }
        };

        let persist_outcome = match self
            .snapshots
            .persist_language_profile_onboarding_snapshot(&snapshot)
            .await
        {
            Ok(outcome) => outcome,
            Err(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::PersistUnavailable);
                return ExperimentAnalysisWorkerTick::PersistUnavailable;
            }
        };

        let decision = match persist_outcome {
            PersistExperimentAnalysisOutcome::Inserted => snapshot.decision(),
            PersistExperimentAnalysisOutcome::AlreadyPresent => {
                match self
                    .snapshots
                    .load_language_profile_onboarding_snapshot(cutoff)
                    .await
                {
                    Ok(Some(existing)) => existing.decision(),
                    Ok(None) | Err(_) => {
                        self.signals
                            .emit(ExperimentAnalysisWorkerSignal::PersistUnavailable);
                        return ExperimentAnalysisWorkerTick::PersistUnavailable;
                    }
                }
            }
        };

        let persisted_tick = match persist_outcome {
            PersistExperimentAnalysisOutcome::Inserted => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::Persisted { decision });
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::DerivedOutcomes {
                        abandonments: snapshot.guardrail_counts().abandonment(),
                        completions: snapshot
                            .guided_completions()
                            .saturating_add(snapshot.compact_completions()),
                    });
                ExperimentAnalysisWorkerTick::Persisted
            }
            PersistExperimentAnalysisOutcome::AlreadyPresent => {
                ExperimentAnalysisWorkerTick::AlreadyPersisted
            }
        };
        self.finish_existing(decision, persisted_tick).await
    }

    async fn finish_existing(
        &self,
        decision: ExperimentDecision,
        persisted_tick: ExperimentAnalysisWorkerTick,
    ) -> ExperimentAnalysisWorkerTick {
        if persisted_tick == ExperimentAnalysisWorkerTick::AlreadyPersisted {
            self.signals
                .emit(ExperimentAnalysisWorkerSignal::AlreadyPersisted { decision });
        }
        if decision != ExperimentDecision::SafetyStopped {
            return persisted_tick;
        }
        match self
            .stop_delivery
            .stop(StopExperimentDeliveryCommand::new(
                OnboardingExperimentStopReason::ProtectionRegression,
                None,
            ))
            .await
        {
            Ok(_) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::SafetyStopInvoked);
                ExperimentAnalysisWorkerTick::SafetyStopped
            }
            Err(StopExperimentDeliveryError::Unavailable) => {
                self.signals
                    .emit(ExperimentAnalysisWorkerSignal::StopUnavailable);
                ExperimentAnalysisWorkerTick::StopUnavailable
            }
        }
    }

    fn emit_watermark(&self, watermark: ProfileOutboxWatermark) {
        self.signals.emit(ExperimentAnalysisWorkerSignal::Backlog {
            eligible_count: watermark.eligible_count(),
            delayed_count: watermark.delayed_count(),
            exhausted_count: watermark.exhausted_count(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::future::Future;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use language_profile::application::profile_outbox::{
        ProfileOutboxClaimBounds, ProfileOutboxStore, ProfileOutboxStoreError,
    };
    use language_profile::application::{
        ClaimedFirstLanguageSetAcceptedV1, DEFAULT_CLAIM_LEASE_MICROS,
        DEFAULT_MAX_DELIVERY_ATTEMPTS, OutboxAcknowledgement, OutboxFailure, OutboxRelease,
        ProfileOutboxClaim, ProfileOutboxErrorCode,
    };
    use onboarding::application::ports::{
        AnalysisSnapshotId, AppendOnboardingAuditRecord, LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion, OnboardingAudit, OnboardingAuditAppended,
        OnboardingAuditError,
    };
    use onboarding::application::{
        ExperimentAnalysisFacts, ExperimentAnalysisFactsRepositoryError,
        ExperimentAnalysisSnapshot, ExperimentAnalysisSnapshotRepositoryError, ExperimentDecision,
        ExperimentDecisionReason, ExperimentReport, INTERVAL_ALGORITHM_VERSION,
        OUTCOME_RULE_VERSION, OnboardingAuditPolicy, StopExperimentDeliveryOutcome,
        StopExperimentDeliveryRepository, VariantPrimaryCounts, decide_experiment,
    };

    const NOW_MICROS: i64 = 1_800_000_000_000_000;

    fn cutoff() -> ServerInstant {
        analysis_cutoff_at(ServerInstant::from_unix_micros(NOW_MICROS))
    }

    fn digest() -> [u8; 32] {
        [0xA5; 32]
    }

    fn mature(exposures: u64, completions: u64) -> VariantPrimaryCounts {
        VariantPrimaryCounts::new(exposures, completions, exposures - completions, 0, 0)
            .expect("variant counts")
    }

    fn winner_facts() -> ExperimentAnalysisFacts {
        ExperimentAnalysisFacts::new(
            digest(),
            mature(200, 100),
            mature(200, 130),
            400,
            0,
            0,
            0,
            0,
            0,
        )
        .expect("facts")
    }

    fn protection_facts() -> ExperimentAnalysisFacts {
        ExperimentAnalysisFacts::new(
            digest(),
            mature(200, 100),
            mature(200, 130),
            400,
            0,
            0,
            0,
            0,
            1,
        )
        .expect("facts")
    }

    fn incomplete_facts() -> ExperimentAnalysisFacts {
        ExperimentAnalysisFacts::new(
            digest(),
            VariantPrimaryCounts::new(200, 100, 99, 1, 0).expect("guided"),
            mature(200, 130),
            400,
            0,
            0,
            0,
            0,
            0,
        )
        .expect("facts")
    }

    #[derive(Clone, Default)]
    struct RecordingSignals {
        events: Arc<Mutex<Vec<ExperimentAnalysisWorkerSignal>>>,
    }

    impl RecordingSignals {
        fn new() -> Self {
            Self::default()
        }

        fn snapshot(&self) -> Vec<ExperimentAnalysisWorkerSignal> {
            self.events.lock().expect("signals").clone()
        }
    }

    impl ExperimentAnalysisWorkerSignals for RecordingSignals {
        fn emit(&self, signal: ExperimentAnalysisWorkerSignal) {
            self.events.lock().expect("signals").push(signal);
        }
    }

    #[derive(Clone)]
    struct FixedClock {
        now: ServerInstant,
    }

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.now
        }
    }

    #[derive(Clone)]
    struct FakeOutboxStore {
        watermark: Arc<Mutex<Result<ProfileOutboxWatermark, ProfileOutboxStoreError>>>,
    }

    impl FakeOutboxStore {
        fn drained() -> Self {
            Self {
                watermark: Arc::new(Mutex::new(Ok(ProfileOutboxWatermark::new(0, 0, 0, None)))),
            }
        }

        fn pending() -> Self {
            Self {
                watermark: Arc::new(Mutex::new(Ok(ProfileOutboxWatermark::new(
                    1,
                    0,
                    0,
                    Some(ServerInstant::from_unix_micros(NOW_MICROS)),
                )))),
            }
        }
    }

    #[async_trait]
    impl ProfileOutboxStore for FakeOutboxStore {
        async fn claim_available(
            &self,
            _bounds: ProfileOutboxClaimBounds,
        ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError> {
            Ok(None)
        }

        async fn acknowledge(
            &self,
            _claim: &ProfileOutboxClaim,
        ) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
            Ok(OutboxAcknowledgement::StaleClaim)
        }

        async fn release(
            &self,
            _claim: &ProfileOutboxClaim,
        ) -> Result<OutboxRelease, ProfileOutboxStoreError> {
            Ok(OutboxRelease::StaleClaim)
        }

        async fn record_failure(
            &self,
            _claim: &ProfileOutboxClaim,
            _error_code: &ProfileOutboxErrorCode,
            _max_delivery_attempts: i32,
        ) -> Result<OutboxFailure, ProfileOutboxStoreError> {
            Ok(OutboxFailure::StaleClaim)
        }

        async fn watermark(
            &self,
            _max_delivery_attempts: i32,
        ) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
            *self.watermark.lock().expect("watermark")
        }
    }

    #[derive(Clone)]
    struct FakeFacts {
        outcome: Arc<
            Mutex<Result<ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepositoryError>>,
        >,
    }

    impl FakeFacts {
        fn ready(facts: ExperimentAnalysisFacts) -> Self {
            Self {
                outcome: Arc::new(Mutex::new(Ok(ExperimentAnalysisFactsOutcome::Ready(facts)))),
            }
        }

        fn waiting() -> Self {
            Self {
                outcome: Arc::new(Mutex::new(Ok(
                    ExperimentAnalysisFactsOutcome::WaitingForMatureWindows,
                ))),
            }
        }
    }

    #[async_trait]
    impl ExperimentAnalysisFactsRepository for FakeFacts {
        async fn load_language_profile_onboarding_analysis_facts(
            &self,
            _analysis_cutoff: ServerInstant,
        ) -> Result<ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepositoryError>
        {
            self.outcome.lock().expect("facts").clone()
        }
    }

    #[derive(Clone)]
    struct FakeSnapshots {
        by_cutoff: Arc<Mutex<HashMap<i64, ExperimentReport>>>,
        persist_calls: Arc<Mutex<u32>>,
        load_calls: Arc<Mutex<u32>>,
        persist_error: Arc<Mutex<Option<ExperimentAnalysisSnapshotRepositoryError>>>,
        load_error: Arc<Mutex<Option<ExperimentAnalysisSnapshotRepositoryError>>>,
    }

    impl FakeSnapshots {
        fn new() -> Self {
            Self {
                by_cutoff: Arc::new(Mutex::new(HashMap::new())),
                persist_calls: Arc::new(Mutex::new(0)),
                load_calls: Arc::new(Mutex::new(0)),
                persist_error: Arc::new(Mutex::new(None)),
                load_error: Arc::new(Mutex::new(None)),
            }
        }
    }

    fn report_from_engine(snapshot: &ExperimentAnalysisSnapshot) -> ExperimentReport {
        ExperimentReport::try_from_stored(
            AnalysisSnapshotId::from_bytes([0x51; 16]),
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            snapshot.analysis_cutoff(),
            snapshot.configuration_digest(),
            snapshot.input_watermark(),
            snapshot.outcome_rule_version(),
            snapshot.interval_algorithm_version(),
            snapshot.guided_exposures(),
            snapshot.guided_completions(),
            snapshot.compact_exposures(),
            snapshot.compact_completions(),
            snapshot.guardrail_counts(),
            snapshot.effect_point(),
            snapshot.effect_lower(),
            snapshot.effect_upper(),
            snapshot.decision(),
            snapshot.decision_reason(),
            snapshot.analysis_cutoff(),
            snapshot.analysis_cutoff(),
        )
        .expect("report")
    }

    #[async_trait]
    impl ExperimentAnalysisSnapshotRepository for FakeSnapshots {
        async fn load_language_profile_onboarding_snapshot(
            &self,
            analysis_cutoff: ServerInstant,
        ) -> Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError> {
            *self.load_calls.lock().expect("load calls") += 1;
            if let Some(error) = *self.load_error.lock().expect("load error") {
                return Err(error);
            }
            Ok(self
                .by_cutoff
                .lock()
                .expect("snapshots")
                .get(&analysis_cutoff.as_unix_micros())
                .cloned())
        }

        async fn persist_language_profile_onboarding_snapshot(
            &self,
            snapshot: &ExperimentAnalysisSnapshot,
        ) -> Result<PersistExperimentAnalysisOutcome, ExperimentAnalysisSnapshotRepositoryError>
        {
            *self.persist_calls.lock().expect("persist calls") += 1;
            if let Some(error) = *self.persist_error.lock().expect("persist error") {
                return Err(error);
            }
            let mut stored = self.by_cutoff.lock().expect("snapshots");
            let key = snapshot.analysis_cutoff().as_unix_micros();
            if stored.contains_key(&key) {
                return Ok(PersistExperimentAnalysisOutcome::AlreadyPresent);
            }
            stored.insert(key, report_from_engine(snapshot));
            Ok(PersistExperimentAnalysisOutcome::Inserted)
        }
    }

    struct RejectingAudit;

    #[async_trait]
    impl OnboardingAudit for RejectingAudit {
        async fn append(
            &self,
            _record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            unreachable!("stop use case must not append through the policy writer");
        }
    }

    #[derive(Clone)]
    struct FakeStop {
        persist_calls: Arc<Mutex<u32>>,
        outcome: Arc<Mutex<Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError>>>,
    }

    impl FakeStop {
        fn stopped() -> Self {
            Self {
                persist_calls: Arc::new(Mutex::new(0)),
                outcome: Arc::new(Mutex::new(Ok(StopExperimentDeliveryOutcome::Stopped))),
            }
        }

        fn already_inactive() -> Self {
            Self {
                persist_calls: Arc::new(Mutex::new(0)),
                outcome: Arc::new(Mutex::new(Ok(
                    StopExperimentDeliveryOutcome::AlreadyInactive,
                ))),
            }
        }

        fn unavailable() -> Self {
            Self {
                persist_calls: Arc::new(Mutex::new(0)),
                outcome: Arc::new(Mutex::new(Err(StopExperimentDeliveryError::Unavailable))),
            }
        }
    }

    #[async_trait]
    impl StopExperimentDeliveryRepository for FakeStop {
        async fn stop_language_profile_onboarding_experiment_delivery(
            &self,
            _audit: AppendOnboardingAuditRecord,
        ) -> Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError> {
            *self.persist_calls.lock().expect("stop calls") += 1;
            *self.outcome.lock().expect("stop outcome")
        }
    }

    fn outbox(store: FakeOutboxStore) -> ProfileOutbox {
        ProfileOutbox::new(
            Arc::new(store),
            DEFAULT_MAX_DELIVERY_ATTEMPTS,
            DEFAULT_CLAIM_LEASE_MICROS,
        )
        .expect("outbox")
    }

    fn stop_service(repository: FakeStop) -> StopExperimentDelivery {
        StopExperimentDelivery::new(
            Arc::new(repository),
            OnboardingAuditPolicy::new(Arc::new(RejectingAudit), "onboarding-audit-v1")
                .expect("policy"),
        )
    }

    fn worker_bundle(
        store: FakeOutboxStore,
        facts: FakeFacts,
        snapshots: FakeSnapshots,
        stop: FakeStop,
        signals: RecordingSignals,
    ) -> (
        ExperimentAnalysisWorker,
        FakeSnapshots,
        FakeStop,
        RecordingSignals,
    ) {
        worker_bundle_with_idle(store, facts, snapshots, stop, signals, Duration::ZERO)
    }

    fn worker_bundle_with_idle(
        store: FakeOutboxStore,
        facts: FakeFacts,
        snapshots: FakeSnapshots,
        stop: FakeStop,
        signals: RecordingSignals,
        idle_poll_interval: Duration,
    ) -> (
        ExperimentAnalysisWorker,
        FakeSnapshots,
        FakeStop,
        RecordingSignals,
    ) {
        let snapshots_clone = snapshots.clone();
        let stop_clone = stop.clone();
        let signals_clone = signals.clone();
        let worker = ExperimentAnalysisWorker::new(
            outbox(store),
            Arc::new(facts),
            Arc::new(snapshots),
            stop_service(stop),
            Arc::new(FixedClock {
                now: ServerInstant::from_unix_micros(NOW_MICROS),
            }),
            Arc::new(signals),
            idle_poll_interval,
        );
        (worker, snapshots_clone, stop_clone, signals_clone)
    }

    #[test]
    fn experiment_analysis_worker_source_does_not_query_private_tables_or_drivers() {
        let source = include_str!("experiment_analysis_worker.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("SELECT"));
        assert!(!production.contains("INSERT"));
        assert!(!production.contains("UPDATE"));
        assert!(!production.contains("FOR UPDATE"));
        assert!(!production.contains("SKIP LOCKED"));
        assert!(!production.contains("language_profile."));
        assert!(!production.contains("onboarding."));
        assert!(!production.contains("infrastructure"));
    }

    #[test]
    fn experiment_analysis_cutoff_is_stable_across_the_outcome_window() {
        let first = analysis_cutoff_at(ServerInstant::from_unix_micros(NOW_MICROS));
        let later = analysis_cutoff_at(ServerInstant::from_unix_micros(NOW_MICROS + 1_000));
        assert_eq!(first, later);
        assert_eq!(first, cutoff());
        let next = next_analysis_cutoff(ServerInstant::from_unix_micros(NOW_MICROS));
        assert_eq!(
            next.as_unix_micros() - first.as_unix_micros(),
            ANALYSIS_CUTOFF_GRAIN_MICROS
        );
        assert!(next > ServerInstant::from_unix_micros(NOW_MICROS));
    }

    #[tokio::test]
    async fn experiment_analysis_tick_waits_for_mature_outcome_windows_without_persisting() {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, signals) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::waiting(),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::WaitingForMatureWindows
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 0);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
        assert!(
            signals
                .snapshot()
                .contains(&ExperimentAnalysisWorkerSignal::WaitingForMatureWindows)
        );
    }

    #[tokio::test]
    async fn experiment_analysis_tick_treats_open_windows_in_ready_facts_as_immature() {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, _) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(incomplete_facts()),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::WaitingForMatureWindows
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 0);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
    }

    #[tokio::test]
    async fn experiment_analysis_tick_verifies_outbox_watermark_and_withholds_analysis() {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, signals) = worker_bundle(
            FakeOutboxStore::pending(),
            FakeFacts::ready(winner_facts()),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::PendingOutboxBacklog
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 0);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
        let emitted = signals.snapshot();
        assert!(emitted.contains(&ExperimentAnalysisWorkerSignal::Backlog {
            eligible_count: 1,
            delayed_count: 0,
            exhausted_count: 0,
        }));
        assert!(emitted.contains(&ExperimentAnalysisWorkerSignal::PendingOutboxBacklog));
    }

    #[tokio::test]
    async fn experiment_analysis_tick_decides_and_persists_one_immutable_result_per_cutoff() {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, signals) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(winner_facts()),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::Persisted
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 1);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
        let stored = snapshots
            .by_cutoff
            .lock()
            .expect("snapshots")
            .get(&cutoff().as_unix_micros())
            .cloned()
            .expect("stored");
        assert_eq!(stored.decision(), ExperimentDecision::CompactWinner);
        assert_eq!(
            stored.decision_reason(),
            ExperimentDecisionReason::CompactWinner
        );
        assert_eq!(
            stored.interval_algorithm_version(),
            INTERVAL_ALGORITHM_VERSION
        );
        assert!(
            signals
                .snapshot()
                .contains(&ExperimentAnalysisWorkerSignal::Persisted {
                    decision: ExperimentDecision::CompactWinner,
                })
        );
        assert!(
            signals
                .snapshot()
                .contains(&ExperimentAnalysisWorkerSignal::DerivedOutcomes {
                    abandonments: 170,
                    completions: 230,
                })
        );
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::AlreadyPersisted
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 1);
        assert_eq!(
            snapshots.by_cutoff.lock().expect("snapshots").len(),
            1,
            "restart at the same cutoff must not insert a second snapshot"
        );
    }

    #[tokio::test]
    async fn experiment_analysis_tick_stops_delivery_when_decision_is_safety_stopped() {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, signals) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(protection_facts()),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::SafetyStopped
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 1);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 1);
        assert!(
            signals
                .snapshot()
                .contains(&ExperimentAnalysisWorkerSignal::SafetyStopInvoked)
        );
    }

    #[tokio::test]
    async fn experiment_analysis_tick_is_idempotent_on_restart_and_retries_safety_stop() {
        let snapshots = FakeSnapshots::new();
        let decided = decide_experiment(
            OUTCOME_RULE_VERSION,
            &protection_facts()
                .analysis_input(cutoff(), ExperimentOutboxWatermark::drained())
                .expect("input"),
        )
        .expect("snapshot");
        snapshots
            .by_cutoff
            .lock()
            .expect("snapshots")
            .insert(cutoff().as_unix_micros(), report_from_engine(&decided));
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, _) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(protection_facts()),
            snapshots,
            FakeStop::already_inactive(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        assert_eq!(
            worker.tick(&halt).await,
            ExperimentAnalysisWorkerTick::SafetyStopped
        );
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 0);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 1);
    }

    #[tokio::test]
    async fn experiment_analysis_run_until_stopped_returns_immediately_when_stop_is_already_requested()
     {
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, _) = worker_bundle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(winner_facts()),
            FakeSnapshots::new(),
            FakeStop::stopped(),
            signals,
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        halt.request_stop();
        worker.run_until_stopped(&halt).await;
        assert_eq!(*snapshots.persist_calls.lock().expect("persist"), 0);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
    }

    fn remember_snapshot(snapshots: &FakeSnapshots, facts: ExperimentAnalysisFacts) {
        let decided = decide_experiment(
            OUTCOME_RULE_VERSION,
            &facts
                .analysis_input(cutoff(), ExperimentOutboxWatermark::drained())
                .expect("input"),
        )
        .expect("snapshot");
        snapshots
            .by_cutoff
            .lock()
            .expect("snapshots")
            .insert(cutoff().as_unix_micros(), report_from_engine(&decided));
    }

    fn already_persisted_signals(signals: &RecordingSignals) -> usize {
        signals
            .snapshot()
            .iter()
            .filter(|signal| {
                matches!(
                    signal,
                    ExperimentAnalysisWorkerSignal::AlreadyPersisted { .. }
                )
            })
            .count()
    }

    async fn settle_then_stop(
        halt: &ExperimentAnalysisWorkerStop,
        ready: impl Future<Output = ()>,
    ) {
        tokio::time::timeout(Duration::from_secs(2), ready)
            .await
            .expect("settled tick");
        tokio::time::sleep(Duration::from_millis(120)).await;
        halt.request_stop();
    }

    #[tokio::test]
    async fn experiment_analysis_run_until_stopped_waits_for_the_next_cutoff_when_already_persisted()
     {
        let snapshots = FakeSnapshots::new();
        remember_snapshot(&snapshots, winner_facts());
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, signals) = worker_bundle_with_idle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(winner_facts()),
            snapshots,
            FakeStop::stopped(),
            signals,
            Duration::from_millis(20),
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        let halt_for_run = halt.clone();
        let run = tokio::spawn(async move { worker.run_until_stopped(&halt_for_run).await });
        settle_then_stop(&halt, async {
            while already_persisted_signals(&signals) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(already_persisted_signals(&signals), 1);
        assert_eq!(*snapshots.load_calls.lock().expect("loads"), 1);
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 0);
        tokio::time::timeout(Duration::from_secs(2), run)
            .await
            .expect("run joined")
            .expect("run task");
    }

    #[tokio::test]
    async fn experiment_analysis_run_until_stopped_does_not_repeat_a_successful_safety_stop() {
        let snapshots = FakeSnapshots::new();
        remember_snapshot(&snapshots, protection_facts());
        let signals = RecordingSignals::new();
        let (worker, snapshots, stop, _) = worker_bundle_with_idle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(protection_facts()),
            snapshots,
            FakeStop::already_inactive(),
            signals,
            Duration::from_millis(20),
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        let halt_for_run = halt.clone();
        let run = tokio::spawn(async move { worker.run_until_stopped(&halt_for_run).await });
        let stop_calls = stop.persist_calls.clone();
        settle_then_stop(&halt, async {
            while *stop_calls.lock().expect("stop") == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(*stop.persist_calls.lock().expect("stop"), 1);
        assert_eq!(*snapshots.load_calls.lock().expect("loads"), 1);
        tokio::time::timeout(Duration::from_secs(2), run)
            .await
            .expect("run joined")
            .expect("run task");
    }

    #[tokio::test]
    async fn experiment_analysis_run_until_stopped_retries_unavailable_safety_stop() {
        let snapshots = FakeSnapshots::new();
        remember_snapshot(&snapshots, protection_facts());
        let signals = RecordingSignals::new();
        let (worker, _, stop, _) = worker_bundle_with_idle(
            FakeOutboxStore::drained(),
            FakeFacts::ready(protection_facts()),
            snapshots,
            FakeStop::unavailable(),
            signals,
            Duration::from_millis(20),
        );
        let halt = ExperimentAnalysisWorkerStop::new();
        let halt_for_run = halt.clone();
        let run = tokio::spawn(async move { worker.run_until_stopped(&halt_for_run).await });
        let stop_calls = stop.persist_calls.clone();
        tokio::time::timeout(Duration::from_secs(2), async {
            while *stop_calls.lock().expect("stop") < 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("unavailable stop is retried");
        halt.request_stop();
        tokio::time::timeout(Duration::from_secs(2), run)
            .await
            .expect("run joined")
            .expect("run task");
        assert!(*stop.persist_calls.lock().expect("stop") >= 2);
    }

    #[test]
    fn experiment_analysis_registry_construction_still_starts_no_tasks() {
        let registry = crate::workers::WorkerRegistry::new();
        assert!(registry.starts_no_tasks());
        assert!(registry.is_empty());
    }

    #[test]
    fn experiment_analysis_facts_debug_redacts_configuration_digest() {
        let rendered = format!("{:?}", winner_facts());
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("A5"));
    }
}
