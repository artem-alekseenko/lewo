//! T183 experiment-analysis decision policy (`experiment_analysis_*`).
//!
//! 90-day CL-003 / RISK-008 fixtures: compact wins only with ≥100 counted
//! exposures per variant, ≥5pp observed completion uplift, Newcombe–Wilson 95%
//! lower bound above zero, and every guardrail passing. Otherwise the snapshot
//! is inconclusive and guided stays default. Confirmed protection regression is
//! `safety_stopped` and the analysis worker stops new experimental delivery
//! (FR-EXP-014/015). Incomplete windows and pending outbox backlog withhold a
//! persist; repeating analysis at the same cutoff does not insert a second row.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Result, ensure};
use api_runtime::workers::{
    ExperimentAnalysisWorker, ExperimentAnalysisWorkerSignal, ExperimentAnalysisWorkerSignals,
    ExperimentAnalysisWorkerStop, ExperimentAnalysisWorkerTick, analysis_cutoff_at,
};
use async_trait::async_trait;
use language_profile::application::profile_outbox::{
    ProfileOutboxClaimBounds, ProfileOutboxStore, ProfileOutboxStoreError,
};
use language_profile::application::{
    ClaimedFirstLanguageSetAcceptedV1, DEFAULT_CLAIM_LEASE_MICROS, DEFAULT_MAX_DELIVERY_ATTEMPTS,
    OutboxAcknowledgement, OutboxFailure, OutboxRelease, ProfileOutbox, ProfileOutboxClaim,
    ProfileOutboxErrorCode, ProfileOutboxWatermark,
};
use onboarding::application::ports::{
    AnalysisSnapshotId, AppendOnboardingAuditRecord, ExperimentAnalysisFacts,
    ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepository,
    ExperimentAnalysisFactsRepositoryError, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport,
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
    OnboardingAudit, OnboardingAuditAppended, OnboardingAuditError,
    PersistExperimentAnalysisOutcome,
};
use onboarding::application::{
    ExperimentAnalysisInput, ExperimentAnalysisSnapshot, ExperimentDecision,
    ExperimentDecisionReason, ExperimentOutboxWatermark, INTERVAL_ALGORITHM_VERSION,
    MINIMUM_EXPOSURES_PER_VARIANT, OUTCOME_RULE_VERSION, OnboardingAuditPolicy,
    StopExperimentDelivery, StopExperimentDeliveryError, StopExperimentDeliveryOutcome,
    StopExperimentDeliveryRepository, VariantPrimaryCounts, decide_experiment,
};
use shared_kernel::{ServerClock, ServerInstant};

const NOW_MICROS: i64 = 1_800_000_000_000_000;

fn cutoff() -> ServerInstant {
    ServerInstant::from_unix_micros(NOW_MICROS)
}

fn digest() -> [u8; 32] {
    [0xA5; 32]
}

fn mature(exposures: u64, completions: u64) -> VariantPrimaryCounts {
    VariantPrimaryCounts::new(exposures, completions, exposures - completions, 0, 0)
        .expect("variant counts")
}

#[allow(
    clippy::too_many_arguments,
    reason = "test helper mirrors the closed analysis input set"
)]
fn input_with(
    guided: VariantPrimaryCounts,
    compact: VariantPrimaryCounts,
    watermark: ExperimentOutboxWatermark,
    assigned_render_attempts: u64,
    sync_failures: u64,
    fallback_attempts: u64,
    diagnostic_exposures: u64,
    unassociated_completions: u64,
    protection_regressions: u64,
) -> ExperimentAnalysisInput {
    ExperimentAnalysisInput::new(
        cutoff(),
        digest(),
        watermark,
        guided,
        compact,
        assigned_render_attempts,
        sync_failures,
        fallback_attempts,
        diagnostic_exposures,
        unassociated_completions,
        protection_regressions,
    )
    .expect("analysis input")
}

fn winner_input() -> ExperimentAnalysisInput {
    input_with(
        mature(200, 100),
        mature(200, 130),
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        0,
        0,
        0,
        0,
    )
}

fn decide(input: &ExperimentAnalysisInput) -> Result<ExperimentAnalysisSnapshot> {
    decide_experiment(OUTCOME_RULE_VERSION, input)
        .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))
}

fn facts_from(
    guided: VariantPrimaryCounts,
    compact: VariantPrimaryCounts,
    assigned_render_attempts: u64,
    sync_failures: u64,
    fallback_attempts: u64,
    protection_regressions: u64,
) -> ExperimentAnalysisFacts {
    ExperimentAnalysisFacts::new(
        digest(),
        guided,
        compact,
        assigned_render_attempts,
        sync_failures,
        fallback_attempts,
        0,
        0,
        protection_regressions,
    )
    .expect("facts")
}

fn winner_facts() -> ExperimentAnalysisFacts {
    facts_from(mature(200, 100), mature(200, 130), 400, 0, 0, 0)
}

fn protection_facts() -> ExperimentAnalysisFacts {
    facts_from(mature(200, 100), mature(200, 130), 400, 0, 0, 1)
}

fn incomplete_facts() -> ExperimentAnalysisFacts {
    facts_from(
        VariantPrimaryCounts::new(200, 100, 99, 1, 0).expect("guided"),
        mature(200, 130),
        400,
        0,
        0,
        0,
    )
}

#[test]
fn experiment_analysis_compact_winner_requires_sample_uplift_interval_and_guardrails() -> Result<()>
{
    let snapshot = decide(&winner_input())?;
    ensure!(snapshot.decision() == ExperimentDecision::CompactWinner);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::CompactWinner);
    ensure!(snapshot.outcome_rule_version() == OUTCOME_RULE_VERSION);
    ensure!(snapshot.interval_algorithm_version() == INTERVAL_ALGORITHM_VERSION);
    ensure!(snapshot.guided_exposures() >= MINIMUM_EXPOSURES_PER_VARIANT);
    ensure!(snapshot.compact_exposures() >= MINIMUM_EXPOSURES_PER_VARIANT);
    ensure!(snapshot.effect_point() == "0.15000000");
    ensure!(snapshot.effect_lower() == "0.05312300");
    ensure!(!snapshot.effect_lower().starts_with('-'));
    ensure!(snapshot.effect_lower() != "0.00000000");
    ensure!(snapshot.input_watermark().is_drained());
    ensure!(snapshot.decision().as_str() == "compact_winner");
    Ok(())
}

#[test]
fn experiment_analysis_insufficient_sample_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(99, 80),
        mature(200, 160),
        ExperimentOutboxWatermark::drained(),
        299,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::InsufficientSample);
    Ok(())
}

#[test]
fn experiment_analysis_uplift_below_threshold_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(2_000, 1_000),
        mature(2_000, 1_080),
        ExperimentOutboxWatermark::drained(),
        4_000,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::UpliftBelowThreshold);
    ensure!(!snapshot.effect_lower().starts_with('-'));
    ensure!(snapshot.effect_lower() != "0.00000000");
    Ok(())
}

#[test]
fn experiment_analysis_interval_crossing_zero_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(100, 50),
        mature(100, 55),
        ExperimentOutboxWatermark::drained(),
        200,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::IntervalCrossesZero);
    ensure!(snapshot.effect_lower().starts_with('-'));
    Ok(())
}

#[test]
fn experiment_analysis_sync_guardrail_failure_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(200, 100),
        mature(200, 130),
        ExperimentOutboxWatermark::drained(),
        400,
        9,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::SyncGuardrail);
    ensure!(snapshot.guardrail_counts().sync() == 9);
    Ok(())
}

#[test]
fn experiment_analysis_fallback_guardrail_failure_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(200, 100),
        mature(200, 130),
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        5,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::FallbackGuardrail);
    Ok(())
}

#[test]
fn experiment_analysis_validation_guardrail_failure_is_inconclusive() -> Result<()> {
    let guided = VariantPrimaryCounts::new(200, 100, 100, 0, 0).expect("guided");
    let compact = VariantPrimaryCounts::new(200, 130, 70, 0, 7).expect("compact");
    let input = input_with(
        guided,
        compact,
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::ValidationGuardrail);
    ensure!(snapshot.guardrail_counts().validation() == 7);
    Ok(())
}

#[test]
fn experiment_analysis_abandonment_guardrail_failure_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(200, 130),
        mature(200, 100),
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::AbandonmentGuardrail);
    Ok(())
}

#[test]
fn experiment_analysis_protection_regression_is_safety_stopped() -> Result<()> {
    let input = input_with(
        mature(200, 100),
        mature(200, 130),
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        0,
        0,
        0,
        1,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::SafetyStopped);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::ProtectionRegression);
    ensure!(snapshot.decision().as_str() == "safety_stopped");
    ensure!(snapshot.guardrail_counts().protection() == 1);
    Ok(())
}

#[test]
fn experiment_analysis_incomplete_windows_are_inconclusive() -> Result<()> {
    let guided = VariantPrimaryCounts::new(200, 100, 99, 1, 0).expect("guided");
    let input = input_with(
        guided,
        mature(200, 130),
        ExperimentOutboxWatermark::drained(),
        400,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::IncompleteWindows);
    Ok(())
}

#[test]
fn experiment_analysis_pending_outbox_backlog_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(200, 100),
        mature(200, 130),
        ExperimentOutboxWatermark::new(1, 0, 0, Some(cutoff())),
        400,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::PendingOutboxBacklog);
    ensure!(!snapshot.input_watermark().is_drained());
    Ok(())
}

#[test]
fn experiment_analysis_no_counted_exposure_is_inconclusive() -> Result<()> {
    let input = input_with(
        mature(0, 0),
        mature(0, 0),
        ExperimentOutboxWatermark::drained(),
        0,
        0,
        0,
        0,
        0,
        0,
    );
    let snapshot = decide(&input)?;
    ensure!(snapshot.decision() == ExperimentDecision::Inconclusive);
    ensure!(snapshot.decision_reason() == ExperimentDecisionReason::NoCountedExposure);
    ensure!(snapshot.effect_point() == "0.00000000");
    ensure!(snapshot.effect_lower() == "0.00000000");
    ensure!(snapshot.effect_upper() == "0.00000000");
    Ok(())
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
    watermark: Arc<Mutex<std::result::Result<ProfileOutboxWatermark, ProfileOutboxStoreError>>>,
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
    ) -> std::result::Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError>
    {
        Ok(None)
    }

    async fn acknowledge(
        &self,
        _claim: &ProfileOutboxClaim,
    ) -> std::result::Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
        Ok(OutboxAcknowledgement::StaleClaim)
    }

    async fn release(
        &self,
        _claim: &ProfileOutboxClaim,
    ) -> std::result::Result<OutboxRelease, ProfileOutboxStoreError> {
        Ok(OutboxRelease::StaleClaim)
    }

    async fn record_failure(
        &self,
        _claim: &ProfileOutboxClaim,
        _error_code: &ProfileOutboxErrorCode,
        _max_delivery_attempts: i32,
    ) -> std::result::Result<OutboxFailure, ProfileOutboxStoreError> {
        Ok(OutboxFailure::StaleClaim)
    }

    async fn watermark(
        &self,
        _max_delivery_attempts: i32,
    ) -> std::result::Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
        *self.watermark.lock().expect("watermark")
    }
}

#[derive(Clone)]
struct FakeFacts {
    outcome: Arc<
        Mutex<
            std::result::Result<
                ExperimentAnalysisFactsOutcome,
                ExperimentAnalysisFactsRepositoryError,
            >,
        >,
    >,
}

impl FakeFacts {
    fn ready(facts: ExperimentAnalysisFacts) -> Self {
        Self {
            outcome: Arc::new(Mutex::new(Ok(ExperimentAnalysisFactsOutcome::Ready(facts)))),
        }
    }
}

#[async_trait]
impl ExperimentAnalysisFactsRepository for FakeFacts {
    async fn load_language_profile_onboarding_analysis_facts(
        &self,
        _analysis_cutoff: ServerInstant,
    ) -> std::result::Result<ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepositoryError>
    {
        self.outcome.lock().expect("facts").clone()
    }
}

#[derive(Clone)]
struct FakeSnapshots {
    by_cutoff: Arc<Mutex<HashMap<i64, ExperimentReport>>>,
    persist_calls: Arc<Mutex<u32>>,
}

impl FakeSnapshots {
    fn new() -> Self {
        Self {
            by_cutoff: Arc::new(Mutex::new(HashMap::new())),
            persist_calls: Arc::new(Mutex::new(0)),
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
    ) -> std::result::Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError>
    {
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
    ) -> std::result::Result<
        PersistExperimentAnalysisOutcome,
        ExperimentAnalysisSnapshotRepositoryError,
    > {
        *self.persist_calls.lock().expect("persist calls") += 1;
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
    ) -> std::result::Result<OnboardingAuditAppended, OnboardingAuditError> {
        unreachable!("stop use case must not append through the policy writer");
    }
}

#[derive(Clone)]
struct FakeStop {
    persist_calls: Arc<Mutex<u32>>,
    outcome:
        Arc<Mutex<std::result::Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError>>>,
}

impl FakeStop {
    fn stopped() -> Self {
        Self {
            persist_calls: Arc::new(Mutex::new(0)),
            outcome: Arc::new(Mutex::new(Ok(StopExperimentDeliveryOutcome::Stopped))),
        }
    }
}

#[async_trait]
impl StopExperimentDeliveryRepository for FakeStop {
    async fn stop_language_profile_onboarding_experiment_delivery(
        &self,
        _audit: AppendOnboardingAuditRecord,
    ) -> std::result::Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError> {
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
        Duration::ZERO,
    );
    (worker, snapshots_clone, stop_clone, signals_clone)
}

#[tokio::test]
async fn experiment_analysis_worker_waits_for_incomplete_windows() -> Result<()> {
    let signals = RecordingSignals::new();
    let (worker, snapshots, stop, signals) = worker_bundle(
        FakeOutboxStore::drained(),
        FakeFacts::ready(incomplete_facts()),
        FakeSnapshots::new(),
        FakeStop::stopped(),
        signals,
    );
    let halt = ExperimentAnalysisWorkerStop::new();
    ensure!(worker.tick(&halt).await == ExperimentAnalysisWorkerTick::WaitingForMatureWindows);
    ensure!(*snapshots.persist_calls.lock().expect("persist") == 0);
    ensure!(*stop.persist_calls.lock().expect("stop") == 0);
    ensure!(
        signals
            .snapshot()
            .contains(&ExperimentAnalysisWorkerSignal::WaitingForMatureWindows)
    );
    Ok(())
}

#[tokio::test]
async fn experiment_analysis_worker_waits_for_pending_outbox_backlog() -> Result<()> {
    let signals = RecordingSignals::new();
    let (worker, snapshots, stop, signals) = worker_bundle(
        FakeOutboxStore::pending(),
        FakeFacts::ready(winner_facts()),
        FakeSnapshots::new(),
        FakeStop::stopped(),
        signals,
    );
    let halt = ExperimentAnalysisWorkerStop::new();
    ensure!(worker.tick(&halt).await == ExperimentAnalysisWorkerTick::PendingOutboxBacklog);
    ensure!(*snapshots.persist_calls.lock().expect("persist") == 0);
    ensure!(*stop.persist_calls.lock().expect("stop") == 0);
    let emitted = signals.snapshot();
    ensure!(emitted.contains(&ExperimentAnalysisWorkerSignal::Backlog {
        eligible_count: 1,
        delayed_count: 0,
        exhausted_count: 0,
    }));
    ensure!(emitted.contains(&ExperimentAnalysisWorkerSignal::PendingOutboxBacklog));
    Ok(())
}

#[tokio::test]
async fn experiment_analysis_worker_stops_delivery_on_protection_regression() -> Result<()> {
    let signals = RecordingSignals::new();
    let (worker, snapshots, stop, signals) = worker_bundle(
        FakeOutboxStore::drained(),
        FakeFacts::ready(protection_facts()),
        FakeSnapshots::new(),
        FakeStop::stopped(),
        signals,
    );
    let halt = ExperimentAnalysisWorkerStop::new();
    ensure!(worker.tick(&halt).await == ExperimentAnalysisWorkerTick::SafetyStopped);
    ensure!(*snapshots.persist_calls.lock().expect("persist") == 1);
    ensure!(*stop.persist_calls.lock().expect("stop") == 1);
    let stored = snapshots
        .by_cutoff
        .lock()
        .expect("snapshots")
        .get(&analysis_cutoff_at(cutoff()).as_unix_micros())
        .cloned()
        .expect("stored");
    ensure!(stored.decision() == ExperimentDecision::SafetyStopped);
    ensure!(stored.decision_reason() == ExperimentDecisionReason::ProtectionRegression);
    ensure!(
        signals
            .snapshot()
            .contains(&ExperimentAnalysisWorkerSignal::SafetyStopInvoked)
    );
    Ok(())
}

#[tokio::test]
async fn experiment_analysis_repeated_analysis_at_the_same_cutoff_is_idempotent() -> Result<()> {
    let signals = RecordingSignals::new();
    let (worker, snapshots, stop, _) = worker_bundle(
        FakeOutboxStore::drained(),
        FakeFacts::ready(winner_facts()),
        FakeSnapshots::new(),
        FakeStop::stopped(),
        signals,
    );
    let halt = ExperimentAnalysisWorkerStop::new();
    ensure!(worker.tick(&halt).await == ExperimentAnalysisWorkerTick::Persisted);
    ensure!(*snapshots.persist_calls.lock().expect("persist") == 1);
    ensure!(*stop.persist_calls.lock().expect("stop") == 0);
    let first = snapshots
        .by_cutoff
        .lock()
        .expect("snapshots")
        .get(&analysis_cutoff_at(cutoff()).as_unix_micros())
        .cloned()
        .expect("stored");
    ensure!(first.decision() == ExperimentDecision::CompactWinner);
    ensure!(first.decision_reason() == ExperimentDecisionReason::CompactWinner);
    ensure!(worker.tick(&halt).await == ExperimentAnalysisWorkerTick::AlreadyPersisted);
    ensure!(*snapshots.persist_calls.lock().expect("persist") == 1);
    ensure!(snapshots.by_cutoff.lock().expect("snapshots").len() == 1);
    let second = snapshots
        .by_cutoff
        .lock()
        .expect("snapshots")
        .get(&analysis_cutoff_at(cutoff()).as_unix_micros())
        .cloned()
        .expect("stored after repeat");
    ensure!(second == first);
    Ok(())
}
