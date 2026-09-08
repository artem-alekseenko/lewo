//! Application-port adapter for persisted experiment-analysis reads (DM-012, ADR-0001).
//!
//! Connects [`SqlxAnalysisSnapshotRepository`] to
//! [`ExperimentAnalysisSnapshotRepository`] without exposing SQLx types through the
//! application boundary. Identity and cutoff uniqueness remain adapter/SQL concerns.
//! Production worker composition remains T180.

#![allow(
    dead_code,
    reason = "T180 analysis worker and runtime composition consume the read adapter"
)]

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::application::decide_experiment::{
    ExperimentDecision, ExperimentDecisionReason, ExperimentGuardrailCounts,
    ExperimentOutboxWatermark,
};
use crate::application::ports::read_experiment_report::{
    AnalysisSnapshotId, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport,
};
use crate::infrastructure::repositories::analysis_snapshot_repository::{
    AnalysisDecision, AnalysisSnapshotRepositoryError, ExperimentAnalysisSnapshot,
    SqlxAnalysisSnapshotRepository,
};

#[async_trait]
impl ExperimentAnalysisSnapshotRepository for SqlxAnalysisSnapshotRepository {
    async fn load_language_profile_onboarding_snapshot(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<Option<ExperimentReport>, ExperimentAnalysisSnapshotRepositoryError> {
        match self.load_persisted_snapshot(analysis_cutoff).await {
            Ok(Some(stored)) => Ok(Some(map_stored_snapshot(stored)?)),
            Ok(None) => Ok(None),
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

fn map_stored_snapshot(
    stored: ExperimentAnalysisSnapshot,
) -> Result<ExperimentReport, ExperimentAnalysisSnapshotRepositoryError> {
    let decision = match stored.decision() {
        AnalysisDecision::CompactWinner => ExperimentDecision::CompactWinner,
        AnalysisDecision::Inconclusive => ExperimentDecision::Inconclusive,
        AnalysisDecision::SafetyStopped => ExperimentDecision::SafetyStopped,
    };
    let decision_reason =
        ExperimentDecisionReason::try_from_stored(stored.decision_reason().as_str())
            .ok_or(ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let watermark = stored.input_watermark();
    let guardrails = stored.guardrail_counts();
    ExperimentReport::try_from_stored(
        AnalysisSnapshotId::from_bytes(stored.analysis_snapshot_id()),
        stored.experiment_id(),
        stored.experiment_version(),
        stored.analysis_cutoff(),
        stored.configuration_digest(),
        ExperimentOutboxWatermark::new(
            non_negative_count(watermark.eligible_count())?,
            non_negative_count(watermark.delayed_count())?,
            non_negative_count(watermark.exhausted_count())?,
            watermark.oldest_eligible_occurred_at(),
        ),
        stored.outcome_rule_version().as_str(),
        stored.interval_algorithm_version().as_str(),
        non_negative_count(stored.guided_exposures())?,
        non_negative_count(stored.guided_completions())?,
        non_negative_count(stored.compact_exposures())?,
        non_negative_count(stored.compact_completions())?,
        ExperimentGuardrailCounts::new(
            non_negative_count(guardrails.sync())?,
            non_negative_count(guardrails.fallback())?,
            non_negative_count(guardrails.validation())?,
            non_negative_count(guardrails.abandonment())?,
            non_negative_count(guardrails.diagnostic())?,
            non_negative_count(guardrails.unassociated())?,
            non_negative_count(guardrails.protection())?,
        ),
        stored.effect_point().as_str(),
        stored.effect_lower().as_str(),
        stored.effect_upper().as_str(),
        decision,
        decision_reason,
        stored.created_at(),
        stored.expires_at(),
    )
}

fn non_negative_count(value: i64) -> Result<u64, ExperimentAnalysisSnapshotRepositoryError> {
    u64::try_from(value).map_err(|_| ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState)
}

fn map_repository_error(
    error: AnalysisSnapshotRepositoryError,
) -> ExperimentAnalysisSnapshotRepositoryError {
    match error {
        AnalysisSnapshotRepositoryError::Unavailable
        | AnalysisSnapshotRepositoryError::Conflict
        | AnalysisSnapshotRepositoryError::InvalidInput => {
            ExperimentAnalysisSnapshotRepositoryError::Unavailable
        }
        AnalysisSnapshotRepositoryError::CorruptStoredState => {
            ExperimentAnalysisSnapshotRepositoryError::CorruptStoredState
        }
    }
}
