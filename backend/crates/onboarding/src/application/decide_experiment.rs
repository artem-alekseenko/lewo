//! Experiment decision engine (FR-EXP-013..015, CL-003, ADR-0005, RISK-008).
//!
//! Produces an immutable analysis snapshot from a server cutoff, outbox-backlog
//! watermark, derived variant sufficient statistics, and allowlisted guardrail
//! counts. The versioned rule is Newcombe (1998) Method 10: two-sided
//! Newcombe–Wilson 95% interval for the compact−guided completion-rate
//! difference. Persistence and delivery-stop remain later workers.

use std::fmt;

use shared_kernel::ServerInstant;
use thiserror::Error;

use super::derive_experiment_outcomes::{DerivedExperimentOutcomes, OUTCOME_RULE_VERSION};

/// Versioned two-sided Newcombe–Wilson 95% interval identifier (data-model).
pub const INTERVAL_ALGORITHM_VERSION: &str = "newcombe-wilson-95-v1";

/// CL-003 / ADR-0005 minimum counted exposures in each variant before a winner.
pub const MINIMUM_EXPOSURES_PER_VARIANT: u64 = 100;

/// Observed absolute completion-rate uplift required to declare compact winner.
pub const MINIMUM_UPLIFT_PERCENTAGE_POINTS: u64 = 5;

/// Synchronization-failure rate ceiling among counted exposures (CL-003).
pub const SYNC_FAILURE_RATE_PERCENT: u64 = 2;

/// Safe-fallback rate ceiling among assigned render attempts (CL-003).
pub const FALLBACK_RATE_PERCENT: u64 = 1;

/// Compact validation/abandonment rates may not exceed guided by more than this.
pub const COMPACT_RATE_DELTA_PERCENTAGE_POINTS: u64 = 3;

const Z_975: f64 = 1.959_963_984_540_054;
const EFFECT_SCALE: i64 = 100_000_000;
const EFFECT_MAX_INTEGER_DIGITS: usize = 4;
const MAXIMUM_DECISION_REASON_CHARS: usize = 64;

/// Closed analysis decision persisted with an immutable snapshot (CL-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentDecision {
    CompactWinner,
    Inconclusive,
    SafetyStopped,
}

impl ExperimentDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CompactWinner => "compact_winner",
            Self::Inconclusive => "inconclusive",
            Self::SafetyStopped => "safety_stopped",
        }
    }

    /// Accept only the closed persisted decisions; any other value is unknown.
    #[must_use]
    pub fn try_from_stored(value: &str) -> Option<Self> {
        match value {
            "compact_winner" => Some(Self::CompactWinner),
            "inconclusive" => Some(Self::Inconclusive),
            "safety_stopped" => Some(Self::SafetyStopped),
            _ => None,
        }
    }
}

/// Bounded decision reason stored with the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentDecisionReason {
    CompactWinner,
    ProtectionRegression,
    PendingOutboxBacklog,
    IncompleteWindows,
    NoCountedExposure,
    InsufficientSample,
    UpliftBelowThreshold,
    IntervalCrossesZero,
    SyncGuardrail,
    FallbackGuardrail,
    ValidationGuardrail,
    AbandonmentGuardrail,
}

impl ExperimentDecisionReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CompactWinner => "compact_winner",
            Self::ProtectionRegression => "protection_regression",
            Self::PendingOutboxBacklog => "pending_outbox_backlog",
            Self::IncompleteWindows => "incomplete_windows",
            Self::NoCountedExposure => "no_counted_exposure",
            Self::InsufficientSample => "insufficient_sample",
            Self::UpliftBelowThreshold => "uplift_below_threshold",
            Self::IntervalCrossesZero => "interval_crosses_zero",
            Self::SyncGuardrail => "sync_guardrail",
            Self::FallbackGuardrail => "fallback_guardrail",
            Self::ValidationGuardrail => "validation_guardrail",
            Self::AbandonmentGuardrail => "abandonment_guardrail",
        }
    }

    /// Accept only the closed persisted reasons; any other value is unknown.
    #[must_use]
    pub fn try_from_stored(value: &str) -> Option<Self> {
        match value {
            "compact_winner" => Some(Self::CompactWinner),
            "protection_regression" => Some(Self::ProtectionRegression),
            "pending_outbox_backlog" => Some(Self::PendingOutboxBacklog),
            "incomplete_windows" => Some(Self::IncompleteWindows),
            "no_counted_exposure" => Some(Self::NoCountedExposure),
            "insufficient_sample" => Some(Self::InsufficientSample),
            "uplift_below_threshold" => Some(Self::UpliftBelowThreshold),
            "interval_crosses_zero" => Some(Self::IntervalCrossesZero),
            "sync_guardrail" => Some(Self::SyncGuardrail),
            "fallback_guardrail" => Some(Self::FallbackGuardrail),
            "validation_guardrail" => Some(Self::ValidationGuardrail),
            "abandonment_guardrail" => Some(Self::AbandonmentGuardrail),
            _ => None,
        }
    }
}

/// Closed engine failures. Variants never carry owner, digest, or payload bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DecideExperimentError {
    #[error("onboarding outcome-rule version is invalid")]
    InvalidOutcomeRuleVersion,
    #[error("onboarding experiment-analysis input is invalid")]
    InvalidInput,
}

/// Outbox-backlog watermark recorded as complete-consumer evidence (ADR-0005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentOutboxWatermark {
    eligible_count: u64,
    delayed_count: u64,
    exhausted_count: u64,
    oldest_eligible_occurred_at: Option<ServerInstant>,
}

impl ExperimentOutboxWatermark {
    #[must_use]
    pub const fn new(
        eligible_count: u64,
        delayed_count: u64,
        exhausted_count: u64,
        oldest_eligible_occurred_at: Option<ServerInstant>,
    ) -> Self {
        Self {
            eligible_count,
            delayed_count,
            exhausted_count,
            oldest_eligible_occurred_at,
        }
    }

    #[must_use]
    pub const fn drained() -> Self {
        Self::new(0, 0, 0, None)
    }

    #[must_use]
    pub const fn eligible_count(self) -> u64 {
        self.eligible_count
    }

    #[must_use]
    pub const fn delayed_count(self) -> u64 {
        self.delayed_count
    }

    #[must_use]
    pub const fn exhausted_count(self) -> u64 {
        self.exhausted_count
    }

    #[must_use]
    pub const fn oldest_eligible_occurred_at(self) -> Option<ServerInstant> {
        self.oldest_eligible_occurred_at
    }

    #[must_use]
    pub const fn is_drained(self) -> bool {
        self.eligible_count == 0 && self.delayed_count == 0 && self.exhausted_count == 0
    }
}

/// Per-variant primary-metric and window counts after T174 derivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VariantPrimaryCounts {
    exposures: u64,
    completions: u64,
    abandonments: u64,
    open_windows: u64,
    repeated_validations: u64,
}

impl VariantPrimaryCounts {
    pub fn new(
        exposures: u64,
        completions: u64,
        abandonments: u64,
        open_windows: u64,
        repeated_validations: u64,
    ) -> Result<Self, DecideExperimentError> {
        let accounted = completions
            .checked_add(abandonments)
            .and_then(|value| value.checked_add(open_windows))
            .ok_or(DecideExperimentError::InvalidInput)?;
        if accounted != exposures || repeated_validations > exposures {
            return Err(DecideExperimentError::InvalidInput);
        }
        Ok(Self {
            exposures,
            completions,
            abandonments,
            open_windows,
            repeated_validations,
        })
    }

    /// Map one variant's T174 derivation into engine counts.
    pub fn from_derived(
        outcomes: &DerivedExperimentOutcomes,
        repeated_validations: u64,
    ) -> Result<Self, DecideExperimentError> {
        let exposures = u64::try_from(outcomes.counted_outcomes().len())
            .map_err(|_| DecideExperimentError::InvalidInput)?;
        let completions = u64::try_from(outcomes.completed_count())
            .map_err(|_| DecideExperimentError::InvalidInput)?;
        let abandonments = u64::try_from(outcomes.abandoned_count())
            .map_err(|_| DecideExperimentError::InvalidInput)?;
        let open_windows = u64::try_from(outcomes.window_open_count())
            .map_err(|_| DecideExperimentError::InvalidInput)?;
        Self::new(
            exposures,
            completions,
            abandonments,
            open_windows,
            repeated_validations,
        )
    }

    #[must_use]
    pub const fn exposures(self) -> u64 {
        self.exposures
    }

    #[must_use]
    pub const fn completions(self) -> u64 {
        self.completions
    }

    #[must_use]
    pub const fn abandonments(self) -> u64 {
        self.abandonments
    }

    #[must_use]
    pub const fn open_windows(self) -> u64 {
        self.open_windows
    }

    #[must_use]
    pub const fn repeated_validations(self) -> u64 {
        self.repeated_validations
    }
}

/// Allowlisted guardrail counts stored with the snapshot (data-model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentGuardrailCounts {
    sync: u64,
    fallback: u64,
    validation: u64,
    abandonment: u64,
    diagnostic: u64,
    unassociated: u64,
    protection: u64,
}

impl ExperimentGuardrailCounts {
    /// Reconstruct the allowlisted guardrail counts persisted with a snapshot.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "fixed data-model allowlist of guardrail count fields"
    )]
    pub const fn new(
        sync: u64,
        fallback: u64,
        validation: u64,
        abandonment: u64,
        diagnostic: u64,
        unassociated: u64,
        protection: u64,
    ) -> Self {
        Self {
            sync,
            fallback,
            validation,
            abandonment,
            diagnostic,
            unassociated,
            protection,
        }
    }

    #[must_use]
    pub const fn sync(self) -> u64 {
        self.sync
    }

    #[must_use]
    pub const fn fallback(self) -> u64 {
        self.fallback
    }

    #[must_use]
    pub const fn validation(self) -> u64 {
        self.validation
    }

    #[must_use]
    pub const fn abandonment(self) -> u64 {
        self.abandonment
    }

    #[must_use]
    pub const fn diagnostic(self) -> u64 {
        self.diagnostic
    }

    #[must_use]
    pub const fn unassociated(self) -> u64 {
        self.unassociated
    }

    #[must_use]
    pub const fn protection(self) -> u64 {
        self.protection
    }
}

/// Reviewed sufficient statistics for one cutoff (DM-012).
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentAnalysisInput {
    analysis_cutoff: ServerInstant,
    configuration_digest: [u8; 32],
    input_watermark: ExperimentOutboxWatermark,
    guided: VariantPrimaryCounts,
    compact: VariantPrimaryCounts,
    assigned_render_attempts: u64,
    sync_failures: u64,
    fallback_attempts: u64,
    diagnostic_exposures: u64,
    unassociated_completions: u64,
    protection_regressions: u64,
}

impl ExperimentAnalysisInput {
    #[allow(
        clippy::too_many_arguments,
        reason = "closed snapshot input set matching the analysis-snapshot schema"
    )]
    pub fn new(
        analysis_cutoff: ServerInstant,
        configuration_digest: [u8; 32],
        input_watermark: ExperimentOutboxWatermark,
        guided: VariantPrimaryCounts,
        compact: VariantPrimaryCounts,
        assigned_render_attempts: u64,
        sync_failures: u64,
        fallback_attempts: u64,
        diagnostic_exposures: u64,
        unassociated_completions: u64,
        protection_regressions: u64,
    ) -> Result<Self, DecideExperimentError> {
        if fallback_attempts > assigned_render_attempts {
            return Err(DecideExperimentError::InvalidInput);
        }
        Ok(Self {
            analysis_cutoff,
            configuration_digest,
            input_watermark,
            guided,
            compact,
            assigned_render_attempts,
            sync_failures,
            fallback_attempts,
            diagnostic_exposures,
            unassociated_completions,
            protection_regressions,
        })
    }

    #[must_use]
    pub const fn analysis_cutoff(&self) -> ServerInstant {
        self.analysis_cutoff
    }

    #[must_use]
    pub const fn configuration_digest(&self) -> [u8; 32] {
        self.configuration_digest
    }

    #[must_use]
    pub const fn input_watermark(&self) -> ExperimentOutboxWatermark {
        self.input_watermark
    }

    #[must_use]
    pub const fn guided(&self) -> VariantPrimaryCounts {
        self.guided
    }

    #[must_use]
    pub const fn compact(&self) -> VariantPrimaryCounts {
        self.compact
    }
}

impl fmt::Debug for ExperimentAnalysisInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExperimentAnalysisInput")
            .field("analysis_cutoff", &self.analysis_cutoff)
            .field("configuration_digest", &"REDACTED")
            .field("input_watermark", &self.input_watermark)
            .field("guided", &self.guided)
            .field("compact", &self.compact)
            .field("assigned_render_attempts", &self.assigned_render_attempts)
            .field("sync_failures", &self.sync_failures)
            .field("fallback_attempts", &self.fallback_attempts)
            .field("diagnostic_exposures", &self.diagnostic_exposures)
            .field("unassociated_completions", &self.unassociated_completions)
            .field("protection_regressions", &self.protection_regressions)
            .finish()
    }
}

/// Immutable analysis snapshot produced for one server cutoff.
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentAnalysisSnapshot {
    analysis_cutoff: ServerInstant,
    configuration_digest: [u8; 32],
    input_watermark: ExperimentOutboxWatermark,
    outcome_rule_version: &'static str,
    interval_algorithm_version: &'static str,
    guided_exposures: u64,
    guided_completions: u64,
    compact_exposures: u64,
    compact_completions: u64,
    guardrail_counts: ExperimentGuardrailCounts,
    effect_point: Box<str>,
    effect_lower: Box<str>,
    effect_upper: Box<str>,
    decision: ExperimentDecision,
    decision_reason: ExperimentDecisionReason,
}

impl ExperimentAnalysisSnapshot {
    #[must_use]
    pub const fn analysis_cutoff(&self) -> ServerInstant {
        self.analysis_cutoff
    }

    #[must_use]
    pub const fn configuration_digest(&self) -> [u8; 32] {
        self.configuration_digest
    }

    #[must_use]
    pub const fn input_watermark(&self) -> ExperimentOutboxWatermark {
        self.input_watermark
    }

    #[must_use]
    pub const fn outcome_rule_version(&self) -> &'static str {
        self.outcome_rule_version
    }

    #[must_use]
    pub const fn interval_algorithm_version(&self) -> &'static str {
        self.interval_algorithm_version
    }

    #[must_use]
    pub const fn guided_exposures(&self) -> u64 {
        self.guided_exposures
    }

    #[must_use]
    pub const fn guided_completions(&self) -> u64 {
        self.guided_completions
    }

    #[must_use]
    pub const fn compact_exposures(&self) -> u64 {
        self.compact_exposures
    }

    #[must_use]
    pub const fn compact_completions(&self) -> u64 {
        self.compact_completions
    }

    #[must_use]
    pub const fn guardrail_counts(&self) -> ExperimentGuardrailCounts {
        self.guardrail_counts
    }

    #[must_use]
    pub fn effect_point(&self) -> &str {
        &self.effect_point
    }

    #[must_use]
    pub fn effect_lower(&self) -> &str {
        &self.effect_lower
    }

    #[must_use]
    pub fn effect_upper(&self) -> &str {
        &self.effect_upper
    }

    #[must_use]
    pub const fn decision(&self) -> ExperimentDecision {
        self.decision
    }

    #[must_use]
    pub const fn decision_reason(&self) -> ExperimentDecisionReason {
        self.decision_reason
    }
}

impl fmt::Debug for ExperimentAnalysisSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExperimentAnalysisSnapshot")
            .field("analysis_cutoff", &self.analysis_cutoff)
            .field("configuration_digest", &"REDACTED")
            .field("input_watermark", &self.input_watermark)
            .field("outcome_rule_version", &self.outcome_rule_version)
            .field(
                "interval_algorithm_version",
                &self.interval_algorithm_version,
            )
            .field("guided_exposures", &self.guided_exposures)
            .field("guided_completions", &self.guided_completions)
            .field("compact_exposures", &self.compact_exposures)
            .field("compact_completions", &self.compact_completions)
            .field("guardrail_counts", &self.guardrail_counts)
            .field("effect_point", &self.effect_point)
            .field("effect_lower", &self.effect_lower)
            .field("effect_upper", &self.effect_upper)
            .field("decision", &self.decision)
            .field("decision_reason", &self.decision_reason)
            .finish()
    }
}

/// Apply the reviewed CL-003 decision policy at one server cutoff.
pub fn decide_experiment(
    outcome_rule_version: &str,
    input: &ExperimentAnalysisInput,
) -> Result<ExperimentAnalysisSnapshot, DecideExperimentError> {
    if outcome_rule_version != OUTCOME_RULE_VERSION {
        return Err(DecideExperimentError::InvalidOutcomeRuleVersion);
    }

    let effects = effect_interval(input)?;
    let reason = decision_reason(input, &effects.lower)?;
    let (decision, decision_reason) = match reason {
        ExperimentDecisionReason::CompactWinner => (ExperimentDecision::CompactWinner, reason),
        ExperimentDecisionReason::ProtectionRegression => {
            (ExperimentDecision::SafetyStopped, reason)
        }
        other => (ExperimentDecision::Inconclusive, other),
    };
    debug_assert!(decision_reason.as_str().chars().count() <= MAXIMUM_DECISION_REASON_CHARS);

    let validation = input
        .guided
        .repeated_validations
        .checked_add(input.compact.repeated_validations)
        .ok_or(DecideExperimentError::InvalidInput)?;
    let abandonment = input
        .guided
        .abandonments
        .checked_add(input.compact.abandonments)
        .ok_or(DecideExperimentError::InvalidInput)?;

    Ok(ExperimentAnalysisSnapshot {
        analysis_cutoff: input.analysis_cutoff,
        configuration_digest: input.configuration_digest,
        input_watermark: input.input_watermark,
        outcome_rule_version: OUTCOME_RULE_VERSION,
        interval_algorithm_version: INTERVAL_ALGORITHM_VERSION,
        guided_exposures: input.guided.exposures,
        guided_completions: input.guided.completions,
        compact_exposures: input.compact.exposures,
        compact_completions: input.compact.completions,
        guardrail_counts: ExperimentGuardrailCounts {
            sync: input.sync_failures,
            fallback: input.fallback_attempts,
            validation,
            abandonment,
            diagnostic: input.diagnostic_exposures,
            unassociated: input.unassociated_completions,
            protection: input.protection_regressions,
        },
        effect_point: effects.point,
        effect_lower: effects.lower,
        effect_upper: effects.upper,
        decision,
        decision_reason,
    })
}

fn decision_reason(
    input: &ExperimentAnalysisInput,
    effect_lower: &str,
) -> Result<ExperimentDecisionReason, DecideExperimentError> {
    if input.protection_regressions > 0 {
        return Ok(ExperimentDecisionReason::ProtectionRegression);
    }
    if !input.input_watermark.is_drained() {
        return Ok(ExperimentDecisionReason::PendingOutboxBacklog);
    }
    if input.guided.open_windows > 0 || input.compact.open_windows > 0 {
        return Ok(ExperimentDecisionReason::IncompleteWindows);
    }
    let total_exposures = input
        .guided
        .exposures
        .checked_add(input.compact.exposures)
        .ok_or(DecideExperimentError::InvalidInput)?;
    if total_exposures == 0 {
        return Ok(ExperimentDecisionReason::NoCountedExposure);
    }
    if input.guided.exposures < MINIMUM_EXPOSURES_PER_VARIANT
        || input.compact.exposures < MINIMUM_EXPOSURES_PER_VARIANT
    {
        return Ok(ExperimentDecisionReason::InsufficientSample);
    }
    if rate_above_percent(
        input.sync_failures,
        total_exposures,
        SYNC_FAILURE_RATE_PERCENT,
    ) {
        return Ok(ExperimentDecisionReason::SyncGuardrail);
    }
    if input.assigned_render_attempts == 0 {
        if input.fallback_attempts > 0 {
            return Ok(ExperimentDecisionReason::FallbackGuardrail);
        }
    } else if rate_above_percent(
        input.fallback_attempts,
        input.assigned_render_attempts,
        FALLBACK_RATE_PERCENT,
    ) {
        return Ok(ExperimentDecisionReason::FallbackGuardrail);
    }
    if compact_rate_exceeds_guided_by_more_than_pp(
        input.compact.repeated_validations,
        input.compact.exposures,
        input.guided.repeated_validations,
        input.guided.exposures,
        COMPACT_RATE_DELTA_PERCENTAGE_POINTS,
    ) {
        return Ok(ExperimentDecisionReason::ValidationGuardrail);
    }
    if compact_rate_exceeds_guided_by_more_than_pp(
        input.compact.abandonments,
        input.compact.exposures,
        input.guided.abandonments,
        input.guided.exposures,
        COMPACT_RATE_DELTA_PERCENTAGE_POINTS,
    ) {
        return Ok(ExperimentDecisionReason::AbandonmentGuardrail);
    }
    if !compact_uplift_at_least_pp(
        input.compact.completions,
        input.compact.exposures,
        input.guided.completions,
        input.guided.exposures,
        MINIMUM_UPLIFT_PERCENTAGE_POINTS,
    ) {
        return Ok(ExperimentDecisionReason::UpliftBelowThreshold);
    }
    if !effect_lower_is_positive(effect_lower) {
        return Ok(ExperimentDecisionReason::IntervalCrossesZero);
    }
    Ok(ExperimentDecisionReason::CompactWinner)
}

struct FormattedEffectInterval {
    point: Box<str>,
    lower: Box<str>,
    upper: Box<str>,
}

fn effect_interval(
    input: &ExperimentAnalysisInput,
) -> Result<FormattedEffectInterval, DecideExperimentError> {
    if input.guided.exposures == 0 || input.compact.exposures == 0 {
        let zero = format_effect(0.0)?;
        return Ok(FormattedEffectInterval {
            point: zero.clone(),
            lower: zero.clone(),
            upper: zero,
        });
    }
    let (point, lower, upper) = newcombe_wilson_difference(
        input.guided.completions,
        input.guided.exposures,
        input.compact.completions,
        input.compact.exposures,
    );
    Ok(FormattedEffectInterval {
        point: format_effect(point)?,
        lower: format_effect(lower)?,
        upper: format_effect(upper)?,
    })
}

fn newcombe_wilson_difference(
    guided_completions: u64,
    guided_exposures: u64,
    compact_completions: u64,
    compact_exposures: u64,
) -> (f64, f64, f64) {
    let (guided_rate, guided_lower, guided_upper) =
        wilson_score_interval(guided_completions, guided_exposures);
    let (compact_rate, compact_lower, compact_upper) =
        wilson_score_interval(compact_completions, compact_exposures);
    let point = compact_rate - guided_rate;
    // Newcombe (1998) Method 10 for θ = p_compact − p_guided. The lower bound
    // pairs compact's lower Wilson deviation with guided's upper deviation; the
    // upper bound pairs compact's upper deviation with guided's lower deviation.
    let lower_spread = ((compact_rate - compact_lower).powi(2)
        + (guided_upper - guided_rate).powi(2))
    .max(0.0)
    .sqrt();
    let upper_spread = ((compact_upper - compact_rate).powi(2)
        + (guided_rate - guided_lower).powi(2))
    .max(0.0)
    .sqrt();
    (point, point - lower_spread, point + upper_spread)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "newcombe-wilson-95-v1 uses f64; onboarding analysis counts fit the 53-bit mantissa"
)]
fn wilson_score_interval(successes: u64, n: u64) -> (f64, f64, f64) {
    debug_assert!(n > 0);
    debug_assert!(successes <= n);
    let n = n as f64;
    let proportion = successes as f64 / n;
    let z_squared = Z_975 * Z_975;
    let denominator = 1.0 + z_squared / n;
    let center = (proportion + z_squared / (2.0 * n)) / denominator;
    let inner = (proportion * (1.0 - proportion) / n + z_squared / (4.0 * n * n)).max(0.0);
    let margin = Z_975 * inner.sqrt() / denominator;
    (
        proportion,
        (center - margin).max(0.0),
        (center + margin).min(1.0),
    )
}

fn rate_above_percent(numerator: u64, denominator: u64, percent: u64) -> bool {
    if denominator == 0 {
        return numerator > 0;
    }
    u128::from(numerator) * 100 > u128::from(denominator) * u128::from(percent)
}

fn compact_rate_exceeds_guided_by_more_than_pp(
    compact_numerator: u64,
    compact_denominator: u64,
    guided_numerator: u64,
    guided_denominator: u64,
    percentage_points: u64,
) -> bool {
    if compact_denominator == 0 || guided_denominator == 0 {
        return false;
    }
    let difference = i128::from(compact_numerator) * i128::from(guided_denominator)
        - i128::from(guided_numerator) * i128::from(compact_denominator);
    difference.saturating_mul(100)
        > i128::from(percentage_points)
            * i128::from(compact_denominator)
            * i128::from(guided_denominator)
}

fn compact_uplift_at_least_pp(
    compact_numerator: u64,
    compact_denominator: u64,
    guided_numerator: u64,
    guided_denominator: u64,
    percentage_points: u64,
) -> bool {
    if compact_denominator == 0 || guided_denominator == 0 {
        return false;
    }
    let difference = i128::from(compact_numerator) * i128::from(guided_denominator)
        - i128::from(guided_numerator) * i128::from(compact_denominator);
    difference.saturating_mul(100)
        >= i128::from(percentage_points)
            * i128::from(compact_denominator)
            * i128::from(guided_denominator)
}

fn effect_lower_is_positive(effect_lower: &str) -> bool {
    !effect_lower.starts_with('-') && effect_lower != "0.00000000"
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "newcombe-wilson-95-v1 rounds f64 effects onto numeric(12,8) text"
)]
fn format_effect(value: f64) -> Result<Box<str>, DecideExperimentError> {
    if !value.is_finite() {
        return Err(DecideExperimentError::InvalidInput);
    }
    let scaled = (value * (EFFECT_SCALE as f64)).round();
    if !scaled.is_finite() {
        return Err(DecideExperimentError::InvalidInput);
    }
    let scaled_i = scaled as i64;
    if (scaled_i as f64) != scaled {
        return Err(DecideExperimentError::InvalidInput);
    }
    if scaled_i == 0 {
        return Ok(Box::from("0.00000000"));
    }
    let negative = scaled_i < 0;
    let magnitude = scaled_i.unsigned_abs();
    let integer = magnitude / (EFFECT_SCALE as u64);
    let fraction = magnitude % (EFFECT_SCALE as u64);
    let integer_digits = integer.to_string();
    if integer_digits.len() > EFFECT_MAX_INTEGER_DIGITS {
        return Err(DecideExperimentError::InvalidInput);
    }
    let body = format!("{integer}.{fraction:08}");
    if negative {
        Ok(format!("-{body}").into_boxed_str())
    } else {
        Ok(body.into_boxed_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::derive_experiment_outcomes::{
        CompletionProjectionFacts, CountedExposureFacts, derive_experiment_outcomes,
    };
    use crate::application::ports::OUTCOME_WINDOW;
    use crate::domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};
    use shared_kernel::ProductUserId;

    const CUTOFF_MICROS: i64 = 1_800_000_000_000_000;

    fn cutoff() -> ServerInstant {
        ServerInstant::from_unix_micros(CUTOFF_MICROS)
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

    fn decide(input: &ExperimentAnalysisInput) -> ExperimentAnalysisSnapshot {
        decide_experiment(OUTCOME_RULE_VERSION, input).expect("reviewed outcome rule")
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    #[test]
    fn reviewed_interval_algorithm_is_newcombe_wilson_v1() {
        assert_eq!(INTERVAL_ALGORITHM_VERSION, "newcombe-wilson-95-v1");
        assert_eq!(OUTCOME_WINDOW.as_secs(), 24 * 60 * 60);
        assert_eq!(MINIMUM_EXPOSURES_PER_VARIANT, 100);
        assert_eq!(MINIMUM_UPLIFT_PERCENTAGE_POINTS, 5);
    }

    #[test]
    fn unknown_outcome_rule_version_is_rejected() {
        assert_eq!(
            decide_experiment("unknown-v1", &winner_input()).err(),
            Some(DecideExperimentError::InvalidOutcomeRuleVersion)
        );
    }

    #[test]
    fn completions_beyond_exposures_are_invalid() {
        assert_eq!(
            VariantPrimaryCounts::new(10, 11, 0, 0, 0),
            Err(DecideExperimentError::InvalidInput)
        );
        assert_eq!(
            ExperimentAnalysisInput::new(
                cutoff(),
                digest(),
                ExperimentOutboxWatermark::drained(),
                mature(10, 5),
                mature(10, 5),
                1,
                0,
                2,
                0,
                0,
                0,
            ),
            Err(DecideExperimentError::InvalidInput)
        );
    }

    #[test]
    fn compact_winner_requires_sample_uplift_interval_and_guardrails() {
        let snapshot = decide(&winner_input());
        assert_eq!(snapshot.decision(), ExperimentDecision::CompactWinner);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::CompactWinner
        );
        assert_eq!(snapshot.outcome_rule_version(), OUTCOME_RULE_VERSION);
        assert_eq!(
            snapshot.interval_algorithm_version(),
            INTERVAL_ALGORITHM_VERSION
        );
        assert_eq!(snapshot.analysis_cutoff(), cutoff());
        assert_eq!(snapshot.configuration_digest(), digest());
        assert!(snapshot.input_watermark().is_drained());
        assert_eq!(snapshot.guided_exposures(), 200);
        assert_eq!(snapshot.guided_completions(), 100);
        assert_eq!(snapshot.compact_exposures(), 200);
        assert_eq!(snapshot.compact_completions(), 130);
        assert_eq!(snapshot.effect_point(), "0.15000000");
        assert_eq!(snapshot.effect_lower(), "0.05312300");
        assert_eq!(snapshot.effect_upper(), "0.24297363");
        assert_eq!(snapshot.decision().as_str(), "compact_winner");
    }

    #[test]
    fn identical_inputs_are_deterministic() {
        let first = decide(&winner_input());
        let second = decide(&winner_input());
        assert_eq!(first, second);
    }

    #[test]
    fn insufficient_sample_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::InsufficientSample
        );
    }

    #[test]
    fn five_percentage_point_uplift_at_minimum_sample_still_crosses_zero() {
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
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::IntervalCrossesZero
        );
        assert!(snapshot.effect_lower().starts_with('-'));
    }

    #[test]
    fn ten_point_uplift_at_one_hundred_exposures_crosses_zero() {
        let input = input_with(
            mature(100, 50),
            mature(100, 60),
            ExperimentOutboxWatermark::drained(),
            200,
            0,
            0,
            0,
            0,
            0,
        );
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::IntervalCrossesZero
        );
        assert_eq!(snapshot.effect_point(), "0.10000000");
        assert_eq!(snapshot.effect_lower(), "-0.03730210");
        assert_eq!(snapshot.effect_upper(), "0.23212305");
    }

    #[test]
    fn asymmetric_rates_cannot_treat_reversed_pairing_as_compact_winner() {
        // 14/100 guided vs 25/100 compact: 11pp observed uplift at n=100, so every
        // CL-003 winner check except the interval would pass. The reversed
        // (guided−compact) Newcombe pairing overstates the lower bound to a
        // positive ~0.00204911; Method 10 for compact−guided is ~-0.00035747.
        let (point, lower, upper) = newcombe_wilson_difference(14, 100, 25, 100);
        assert!((point - 0.11).abs() < 1e-12);
        assert!(
            lower < 0.0,
            "compact−guided lower bound must cross zero, got {lower}"
        );
        assert!(upper > 0.0);

        let (guided_rate, guided_lower, _guided_upper) = wilson_score_interval(14, 100);
        let (compact_rate, _compact_lower, compact_upper) = wilson_score_interval(25, 100);
        let reversed_lower_spread = ((guided_rate - guided_lower).powi(2)
            + (compact_upper - compact_rate).powi(2))
        .max(0.0)
        .sqrt();
        let reversed_lower = point - reversed_lower_spread;
        assert!(
            reversed_lower > 0.0,
            "fixture must keep the reversed pairing positive, got {reversed_lower}"
        );
        assert!(
            lower < 0.0 && reversed_lower > 0.0,
            "implemented lower bound {lower} must not replace reversed positive {reversed_lower}"
        );

        let input = input_with(
            mature(100, 14),
            mature(100, 25),
            ExperimentOutboxWatermark::drained(),
            200,
            0,
            0,
            0,
            0,
            0,
        );
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::IntervalCrossesZero
        );
        assert_eq!(snapshot.effect_point(), "0.11000000");
        assert_eq!(snapshot.effect_lower(), "-0.00035747");
        assert_eq!(snapshot.effect_upper(), "0.21795089");
        assert!(snapshot.effect_lower().starts_with('-'));
    }

    #[test]
    fn four_point_uplift_with_positive_interval_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::UpliftBelowThreshold
        );
        assert!(effect_lower_is_positive(snapshot.effect_lower()));
    }

    #[test]
    fn exact_five_point_uplift_with_positive_lower_bound_wins() {
        let input = input_with(
            mature(1_000, 500),
            mature(1_000, 550),
            ExperimentOutboxWatermark::drained(),
            2_000,
            0,
            0,
            0,
            0,
            0,
        );
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::CompactWinner);
        assert_eq!(snapshot.effect_point(), "0.05000000");
        assert!(effect_lower_is_positive(snapshot.effect_lower()));
    }

    #[test]
    fn sync_guardrail_failure_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::SyncGuardrail
        );
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
        assert_eq!(snapshot.guardrail_counts().sync(), 9);
    }

    #[test]
    fn sync_guardrail_equal_to_two_percent_passes() {
        let input = input_with(
            mature(200, 100),
            mature(200, 130),
            ExperimentOutboxWatermark::drained(),
            400,
            8,
            0,
            0,
            0,
            0,
        );
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::CompactWinner);
    }

    #[test]
    fn fallback_guardrail_failure_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::FallbackGuardrail
        );
    }

    #[test]
    fn validation_guardrail_failure_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::ValidationGuardrail
        );
        assert_eq!(snapshot.guardrail_counts().validation(), 7);
    }

    #[test]
    fn validation_guardrail_equal_to_three_points_passes() {
        let guided = VariantPrimaryCounts::new(200, 100, 100, 0, 0).expect("guided");
        let compact = VariantPrimaryCounts::new(200, 130, 70, 0, 6).expect("compact");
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
        assert_eq!(decide(&input).decision(), ExperimentDecision::CompactWinner);
    }

    #[test]
    fn abandonment_guardrail_failure_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::AbandonmentGuardrail
        );
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
    }

    #[test]
    fn protection_regression_is_safety_stopped() {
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
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::SafetyStopped);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::ProtectionRegression
        );
        assert_eq!(snapshot.decision().as_str(), "safety_stopped");
        assert_eq!(snapshot.guardrail_counts().protection(), 1);
    }

    #[test]
    fn protection_regression_precedes_insufficient_sample() {
        let input = input_with(
            mature(10, 5),
            mature(10, 8),
            ExperimentOutboxWatermark::drained(),
            20,
            0,
            0,
            0,
            0,
            1,
        );
        let snapshot = decide(&input);
        assert_eq!(snapshot.decision(), ExperimentDecision::SafetyStopped);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::ProtectionRegression
        );
    }

    #[test]
    fn incomplete_windows_are_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::IncompleteWindows
        );
        assert_eq!(snapshot.decision(), ExperimentDecision::Inconclusive);
    }

    #[test]
    fn pending_outbox_backlog_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::PendingOutboxBacklog
        );
        assert!(!snapshot.input_watermark().is_drained());
    }

    #[test]
    fn delayed_or_exhausted_outbox_is_pending() {
        let delayed = input_with(
            mature(200, 100),
            mature(200, 130),
            ExperimentOutboxWatermark::new(0, 1, 0, None),
            400,
            0,
            0,
            0,
            0,
            0,
        );
        assert_eq!(
            decide(&delayed).decision_reason(),
            ExperimentDecisionReason::PendingOutboxBacklog
        );
        let exhausted = input_with(
            mature(200, 100),
            mature(200, 130),
            ExperimentOutboxWatermark::new(0, 0, 1, None),
            400,
            0,
            0,
            0,
            0,
            0,
        );
        assert_eq!(
            decide(&exhausted).decision_reason(),
            ExperimentDecisionReason::PendingOutboxBacklog
        );
    }

    #[test]
    fn no_counted_exposure_is_inconclusive() {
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
        let snapshot = decide(&input);
        assert_eq!(
            snapshot.decision_reason(),
            ExperimentDecisionReason::NoCountedExposure
        );
        assert_eq!(snapshot.effect_point(), "0.00000000");
        assert_eq!(snapshot.effect_lower(), "0.00000000");
        assert_eq!(snapshot.effect_upper(), "0.00000000");
    }

    #[test]
    fn from_derived_maps_t174_outcomes() {
        let exposure = CountedExposureFacts::new(
            ProductUserId::from_bytes(uuid_bytes(0x41)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x42)),
            OperationId::from_bytes(uuid_bytes(0x43)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x44)),
            ServerInstant::from_unix_micros(CUTOFF_MICROS - 24 * 60 * 60 * 1_000_000),
        );
        let completion = CompletionProjectionFacts::new(
            crate::application::deliver_profile_event::LanguageSetId::from_bytes(uuid_bytes(0x45)),
            exposure.product_user_id(),
            exposure.operation_id(),
            exposure.onboarding_session_id(),
            exposure.document_id(),
            ServerInstant::from_unix_micros(exposure.canonical_exposure_at().as_unix_micros() + 1),
        );
        let outcomes = derive_experiment_outcomes(
            OUTCOME_RULE_VERSION,
            cutoff(),
            &[exposure],
            &[completion],
            &[],
        )
        .expect("derived");
        let counts = VariantPrimaryCounts::from_derived(&outcomes, 0).expect("counts");
        assert_eq!(counts.exposures(), 1);
        assert_eq!(counts.completions(), 1);
        assert_eq!(counts.abandonments(), 0);
        assert_eq!(counts.open_windows(), 0);
    }

    #[test]
    fn debug_redacts_digest_and_errors_omit_bytes() {
        let watermark = ExperimentOutboxWatermark::new(1, 2, 3, Some(cutoff()));
        let watermark_debug = format!("{watermark:?}");
        assert!(watermark_debug.contains("ExperimentOutboxWatermark"));
        assert!(watermark_debug.contains("eligible_count: 1"));
        assert!(watermark_debug.contains("delayed_count: 2"));
        assert!(watermark_debug.contains("exhausted_count: 3"));
        let rendered = format!("{:?}", winner_input());
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("a5a5a5a5"));
        let snapshot = decide(&winner_input());
        let snapshot_debug = format!("{snapshot:?}");
        assert!(snapshot_debug.contains("REDACTED"));
        assert!(!snapshot_debug.contains("a5a5a5a5"));
        let error = DecideExperimentError::InvalidInput;
        let error_text = format!("{error:?} {error}");
        let lower = error_text.to_ascii_lowercase();
        assert!(!lower.contains("postgres"));
        assert!(!lower.contains("a5a5"));
    }
}
