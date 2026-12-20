//! FR-OBS-004 / CL-002 alert-threshold hooks (T282).
//!
//! Mapping conflicts alert immediately through the identity-module emitter. These
//! hooks evaluate bounded T273 outcomes for the remaining approved conditions: five
//! consecutive synchronization failures, and fallback/error rates that exceed 5%
//! across at least 20 attempts in 24 hours. [`FaultAlertMonitor`] is the in-repo
//! monitoring configuration (ADR-0006): it retains rolling state, is invoked from
//! [`super::signals::ObservabilitySignals`] recording, and emits a closed alert
//! kind to the JSON/OTLP sink. It is not a general observability platform.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Consecutive synchronization failures that raise the FR-OBS-004 alert.
pub const CONSECUTIVE_SYNC_FAILURE_THRESHOLD: u32 = 5;

/// Fallback/error rate percent that must be exceeded (strictly greater than).
pub const FALLBACK_ERROR_RATE_PERCENT_THRESHOLD: u64 = 5;

/// Minimum in-window attempts before the rate alert can fire.
pub const FALLBACK_ERROR_MIN_ATTEMPTS: u64 = 20;

/// Rolling evaluation window for fallback/error rate (CL-002).
pub const FALLBACK_ERROR_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// Closed T273 result code for a recorded synchronization failure.
pub const SYNCHRONIZATION_FAILURE_RESULT_CODE: &str = "synchronization_failure";

/// Closed result code written when the consecutive-sync threshold fires.
pub const CONSECUTIVE_SYNC_ALERT_RESULT_CODE: &str = "consecutive_sync_failures";

/// Closed result code written when the fallback/error-rate threshold fires.
pub const FALLBACK_RATE_ALERT_RESULT_CODE: &str = "fallback_or_error_rate";

/// Knowledge quota used ratio at or above which the quota alert holds (018 spec).
pub const KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD: f64 = 0.9;

/// Closed result code written when the quota ratio held for a whole period.
pub const KNOWLEDGE_QUOTA_RATIO_ALERT_RESULT_CODE: &str = "knowledge_quota_ratio";

/// Closed result code written when no knowledge source version is active.
pub const NO_ACTIVE_SOURCE_VERSION_ALERT_RESULT_CODE: &str = "no_active_source_version";

const MAX_EMITTED_ALERTS: usize = 32;

/// Closed FR-OBS-004 alert kinds emitted by the monitoring configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultAlertKind {
    ConsecutiveSyncFailures,
    FallbackOrErrorRate,
    KnowledgeQuotaRatio,
    NoActiveSourceVersion,
}

impl FaultAlertKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConsecutiveSyncFailures => CONSECUTIVE_SYNC_ALERT_RESULT_CODE,
            Self::FallbackOrErrorRate => FALLBACK_RATE_ALERT_RESULT_CODE,
            Self::KnowledgeQuotaRatio => KNOWLEDGE_QUOTA_RATIO_ALERT_RESULT_CODE,
            Self::NoActiveSourceVersion => NO_ACTIVE_SOURCE_VERSION_ALERT_RESULT_CODE,
        }
    }
}

/// Alert when no knowledge source version is active (018 spec, FM-008).
#[must_use]
pub const fn no_active_source_version_alert(active_versions: usize) -> bool {
    active_versions == 0
}

/// Per-source quota used ratio streaks (018 spec Observability alerts).
///
/// The alert fires once per streak when every observed ratio of a source stayed at
/// or above [`KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD`] for at least one whole quota
/// period. A ratio below the threshold (or not a number) ends the streak. Keys are
/// bounded source labels.
#[derive(Debug, Default)]
pub struct QuotaRatioAlertMonitor {
    streaks: Mutex<BTreeMap<&'static str, QuotaRatioStreak>>,
}

#[derive(Debug, Clone, Copy)]
struct QuotaRatioStreak {
    above_since: SystemTime,
    fired: bool,
}

impl QuotaRatioAlertMonitor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one ratio of `source`; true when the alert fires for this streak.
    pub fn observe(
        &self,
        source: &'static str,
        ratio: f64,
        period: Duration,
        at: SystemTime,
    ) -> bool {
        let mut streaks = self.streaks.lock().expect("quota ratio alert lock");
        if ratio.is_nan() || ratio < KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD {
            streaks.remove(source);
            return false;
        }
        let streak = streaks.entry(source).or_insert(QuotaRatioStreak {
            above_since: at,
            fired: false,
        });
        let held = at
            .duration_since(streak.above_since)
            .unwrap_or(Duration::ZERO);
        if streak.fired || held < period {
            return false;
        }
        streak.fired = true;
        true
    }
}

/// One bounded outcome sample consumed by the FR-OBS-004 hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaultOutcomeSample {
    result_code: &'static str,
    age: Duration,
}

impl FaultOutcomeSample {
    #[must_use]
    pub const fn new(result_code: &'static str, age: Duration) -> Self {
        Self { result_code, age }
    }

    #[must_use]
    pub const fn result_code(self) -> &'static str {
        self.result_code
    }

    #[must_use]
    pub const fn age(self) -> Duration {
        self.age
    }
}

/// Rolling FR-OBS-004 evaluator and in-process alert sink.
#[derive(Debug)]
pub struct FaultAlertMonitor {
    state: Mutex<FaultAlertState>,
}

#[derive(Debug, Default)]
struct FaultAlertState {
    consecutive_samples: Vec<FaultOutcomeSample>,
    window: VecDeque<(SystemTime, &'static str)>,
    emitted: Vec<FaultAlertKind>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConsecutiveSyncScope {
    Include,
    RateOnly,
}

impl Default for FaultAlertMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl FaultAlertMonitor {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(FaultAlertState::default()),
        }
    }

    /// Record a product outcome that participates in consecutive-sync and rate hooks.
    pub fn observe(&self, result_code: &'static str, at: SystemTime) -> Vec<FaultAlertKind> {
        self.observe_with(result_code, at, ConsecutiveSyncScope::Include)
    }

    /// Record a fallback/error sample that does not reset the consecutive-sync streak.
    pub fn observe_rate_sample(
        &self,
        result_code: &'static str,
        at: SystemTime,
    ) -> Vec<FaultAlertKind> {
        self.observe_with(result_code, at, ConsecutiveSyncScope::RateOnly)
    }

    /// Alert kinds emitted since this monitor was created (bounded, oldest dropped).
    #[must_use]
    pub fn emitted_alerts(&self) -> Vec<FaultAlertKind> {
        self.state.lock().expect("fault alert lock").emitted.clone()
    }

    fn observe_with(
        &self,
        result_code: &'static str,
        at: SystemTime,
        consecutive_scope: ConsecutiveSyncScope,
    ) -> Vec<FaultAlertKind> {
        let mut state = self.state.lock().expect("fault alert lock");
        if consecutive_scope == ConsecutiveSyncScope::Include {
            if result_code == SYNCHRONIZATION_FAILURE_RESULT_CODE {
                state
                    .consecutive_samples
                    .push(FaultOutcomeSample::new(result_code, Duration::ZERO));
                if state.consecutive_samples.len() > CONSECUTIVE_SYNC_FAILURE_THRESHOLD as usize {
                    state.consecutive_samples.remove(0);
                }
            } else {
                state.consecutive_samples.clear();
            }
        }
        state.window.push_back((at, result_code));
        state.prune(at);

        let mut fired = Vec::new();
        if consecutive_scope == ConsecutiveSyncScope::Include
            && consecutive_sync_failures_alert(&state.consecutive_samples)
        {
            fired.push(FaultAlertKind::ConsecutiveSyncFailures);
        }
        let samples = state.samples_at(at);
        if fallback_or_error_rate_alert(&samples) {
            fired.push(FaultAlertKind::FallbackOrErrorRate);
        }
        for kind in &fired {
            state.push_emitted(*kind);
        }
        fired
    }
}

impl FaultAlertState {
    fn prune(&mut self, now: SystemTime) {
        self.window.retain(|(recorded_at, _)| {
            now.duration_since(*recorded_at)
                .map(|age| age <= FALLBACK_ERROR_WINDOW)
                .unwrap_or(true)
        });
    }

    fn samples_at(&self, now: SystemTime) -> Vec<FaultOutcomeSample> {
        self.window
            .iter()
            .map(|(recorded_at, result_code)| {
                let age = now.duration_since(*recorded_at).unwrap_or(Duration::ZERO);
                FaultOutcomeSample::new(result_code, age)
            })
            .collect()
    }

    fn push_emitted(&mut self, kind: FaultAlertKind) {
        if self.emitted.len() >= MAX_EMITTED_ALERTS {
            self.emitted.remove(0);
        }
        self.emitted.push(kind);
    }
}

/// True when `result_code` is a fallback or error counted by the rate hook.
#[must_use]
pub fn is_fallback_or_error(result_code: &str) -> bool {
    matches!(
        result_code,
        "document_fallback"
            | "eligibility_fallback"
            | "compatibility_unavailable"
            | "synchronization_failure"
            | "server_error"
            | "unavailable"
    )
}

/// Alert when five consecutive synchronization failures appear in order.
#[must_use]
pub fn consecutive_sync_failures_alert(samples_oldest_first: &[FaultOutcomeSample]) -> bool {
    let mut streak = 0_u32;
    for sample in samples_oldest_first {
        if sample.result_code == SYNCHRONIZATION_FAILURE_RESULT_CODE {
            streak = streak.saturating_add(1);
            if streak >= CONSECUTIVE_SYNC_FAILURE_THRESHOLD {
                return true;
            }
        } else {
            streak = 0;
        }
    }
    false
}

/// Alert when in-window fallback/error rate exceeds 5% across at least 20 attempts.
///
/// Samples older than [`FALLBACK_ERROR_WINDOW`] are excluded from both the
/// numerator and the denominator. Mapping-conflict outcomes alert immediately
/// through the identity emitter and are not part of this rate.
#[must_use]
pub fn fallback_or_error_rate_alert(samples: &[FaultOutcomeSample]) -> bool {
    let mut attempts = 0_u64;
    let mut failures = 0_u64;
    for sample in samples {
        if sample.age > FALLBACK_ERROR_WINDOW {
            continue;
        }
        attempts = attempts.saturating_add(1);
        if is_fallback_or_error(sample.result_code) {
            failures = failures.saturating_add(1);
        }
    }
    if attempts < FALLBACK_ERROR_MIN_ATTEMPTS {
        return false;
    }
    failures.saturating_mul(100) > attempts.saturating_mul(FALLBACK_ERROR_RATE_PERCENT_THRESHOLD)
}
