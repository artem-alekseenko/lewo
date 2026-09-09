//! Persistence boundary for the public `ReadExperimentReport` surface.
//!
//! Returns one immutable `onboarding.experiment_analysis_snapshots` row for the
//! reviewed layout experiment at a server cutoff (data-model Ownership
//! `ReadExperimentReport`). The port reconstructs persisted decision inputs,
//! algorithm version, interval, guardrails, and result, and inserts one
//! immutable row per cutoff. It does not recompute Newcombe–Wilson decisions
//! (T175) or stop experimental delivery (T177).
//!
//! The port contains application/domain types only. SQLx, pools, transactions,
//! SQL text, credentials, and schema-qualified table names remain adapter
//! concerns (ADR-0001). Snapshots are de-identified aggregates: the surface
//! has no `ProductUserId`, `AccountBindingId`, selected-language value, or
//! external identity.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

use super::experiment_configuration_repository::{
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
};
use crate::application::decide_experiment::{
    ExperimentAnalysisSnapshot, ExperimentDecision, ExperimentDecisionReason,
    ExperimentGuardrailCounts, ExperimentOutboxWatermark, INTERVAL_ALGORITHM_VERSION,
};
use crate::application::derive_experiment_outcomes::OUTCOME_RULE_VERSION;

/// Opaque identity of one persisted analysis snapshot.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct AnalysisSnapshotId([u8; 16]);

impl AnalysisSnapshotId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for AnalysisSnapshotId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AnalysisSnapshotId(REDACTED)")
    }
}

/// Persisted experiment-analysis report restored without a persistence-framework type.
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentReport {
    analysis_snapshot_id: AnalysisSnapshotId,
    experiment_id: LanguageProfileOnboardingExperimentId,
    experiment_version: LanguageProfileOnboardingExperimentVersion,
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
    created_at: ServerInstant,
    expires_at: ServerInstant,
}

impl ExperimentReport {
    /// Reconstruct one persisted snapshot. Unknown versions, decisions, or inverted
    /// primary-metric counts fail closed as corrupt stored state.
    #[allow(
        clippy::too_many_arguments,
        reason = "closed persisted snapshot field set from experiment_analysis_snapshots"
    )]
    pub fn try_from_stored(
        analysis_snapshot_id: AnalysisSnapshotId,
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        analysis_cutoff: ServerInstant,
        configuration_digest: [u8; 32],
        input_watermark: ExperimentOutboxWatermark,
        outcome_rule_version: &str,
        interval_algorithm_version: &str,
        guided_exposures: u64,
        guided_completions: u64,
        compact_exposures: u64,
        compact_completions: u64,
        guardrail_counts: ExperimentGuardrailCounts,
        effect_point: &str,
        effect_lower: &str,
        effect_upper: &str,
        decision: ExperimentDecision,
        decision_reason: ExperimentDecisionReason,
        created_at: ServerInstant,
        expires_at: ServerInstant,
    ) -> Result<Self, ExperimentAnalysisSnapshotRepositoryError> {
        if outcome_rule_version != OUTCOME_RULE_VERSION
            || interval_algorithm_version != INTERVAL_ALGORITHM_VERSION
            || guided_completions > guided_exposures
            || compact_completions > compact_exposures
            || effect_point.is_empty()
            || effect_lower.is_empty()
            || effect_upper.is_empty()
        {
            return Err(ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState);
        }
        Ok(Self {
            analysis_snapshot_id,
            experiment_id,
            experiment_version,
            analysis_cutoff,
            configuration_digest,
            input_watermark,
            outcome_rule_version: OUTCOME_RULE_VERSION,
            interval_algorithm_version: INTERVAL_ALGORITHM_VERSION,
            guided_exposures,
            guided_completions,
            compact_exposures,
            compact_completions,
            guardrail_counts,
            effect_point: effect_point.into(),
            effect_lower: effect_lower.into(),
            effect_upper: effect_upper.into(),
            decision,
            decision_reason,
            created_at,
            expires_at,
        })
    }

    #[must_use]
    pub const fn analysis_snapshot_id(&self) -> AnalysisSnapshotId {
        self.analysis_snapshot_id
    }

    #[must_use]
    pub const fn experiment_id(&self) -> LanguageProfileOnboardingExperimentId {
        self.experiment_id
    }

    #[must_use]
    pub const fn experiment_version(&self) -> LanguageProfileOnboardingExperimentVersion {
        self.experiment_version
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

    #[must_use]
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }

    #[must_use]
    pub const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }
}

impl fmt::Debug for ExperimentReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExperimentReport")
            .field("analysis_snapshot_id", &self.analysis_snapshot_id)
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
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
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// First insert versus unique-cutoff replay for one immutable analysis snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistExperimentAnalysisOutcome {
    /// The cutoff had no snapshot; the engine result was stored.
    Inserted,
    /// The cutoff already had an immutable snapshot; that first row is retained.
    AlreadyPresent,
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExperimentAnalysisSnapshotRepositoryError {
    /// Storage was unavailable or the bounded read could not be completed.
    #[error("onboarding analysis-snapshot repository unavailable")]
    Unavailable,
    /// Stored values do not reconstruct one valid analysis snapshot.
    #[error("stored analysis snapshot is invalid")]
    CorruptStoredState,
}

/// Analysis-snapshot persistence owned by `onboarding`.
///
/// Implementations of [`Self::load_language_profile_onboarding_snapshot`] must:
///
/// 1. read only the reviewed `language-profile-onboarding-layout` version `1` snapshot
///    at the supplied server cutoff;
/// 2. never join, load, or interpret owner-scoped onboarding rows;
/// 3. return `Ok(None)` when the cutoff has no snapshot;
/// 4. return `Err(CorruptStoredState)` when stored values are malformed; and
/// 5. return `Err(Unavailable)` when storage cannot complete the read.
///
/// Missing snapshots are not invented. Retrying the same cutoff must return the
/// first immutable row. Persist must insert at most one row per cutoff and never
/// UPDATE a stored snapshot.
#[async_trait]
pub trait ExperimentAnalysisSnapshotRepository: Send + Sync {
    /// Load the immutable snapshot for the reviewed layout experiment at `cutoff`.
    async fn load_language_profile_onboarding_snapshot(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError>;

    /// Persist one immutable engine snapshot, or replay the first row for the cutoff.
    async fn persist_language_profile_onboarding_snapshot(
        &self,
        snapshot: &ExperimentAnalysisSnapshot,
    ) -> Result<PersistExperimentAnalysisOutcome, ExperimentAnalysisSnapshotRepositoryError>;
}
