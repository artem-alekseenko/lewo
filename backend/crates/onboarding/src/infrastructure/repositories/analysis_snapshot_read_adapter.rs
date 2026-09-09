//! Application-port adapter for persisted experiment-analysis snapshots (DM-012, ADR-0001).
//!
//! Connects [`SqlxAnalysisSnapshotRepository`] to
//! [`ExperimentAnalysisSnapshotRepository`] without exposing SQLx types through the
//! application boundary. Identity and cutoff uniqueness remain adapter/SQL concerns.
//! The T180 worker persists and reads through this port; process registration remains T181.

#![allow(
    dead_code,
    reason = "T180 analysis worker and later runtime composition consume the snapshot adapter"
)]

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::application::decide_experiment::{
    ExperimentAnalysisSnapshot as EngineSnapshot, ExperimentDecision, ExperimentDecisionReason,
    ExperimentGuardrailCounts, ExperimentOutboxWatermark,
};
use crate::application::ports::read_experiment_report::{
    AnalysisSnapshotId, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport, PersistExperimentAnalysisOutcome,
};
use crate::infrastructure::repositories::analysis_snapshot_repository::{
    AnalysisDecision, AnalysisSnapshotRepositoryError, ExperimentAnalysisSnapshot, GuardrailCounts,
    InputWatermark, PersistAnalysisSnapshot, PersistAnalysisSnapshotOutcome,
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

    async fn persist_language_profile_onboarding_snapshot(
        &self,
        snapshot: &EngineSnapshot,
    ) -> Result<PersistExperimentAnalysisOutcome, ExperimentAnalysisSnapshotRepositoryError> {
        let command = persist_command(snapshot)?;
        match self.persist(command).await {
            Ok(PersistAnalysisSnapshotOutcome::Inserted(_)) => {
                Ok(PersistExperimentAnalysisOutcome::Inserted)
            }
            Ok(PersistAnalysisSnapshotOutcome::AlreadyPresent(_)) => {
                Ok(PersistExperimentAnalysisOutcome::AlreadyPresent)
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

fn persist_command(
    snapshot: &EngineSnapshot,
) -> Result<PersistAnalysisSnapshot, ExperimentAnalysisSnapshotRepositoryError> {
    let watermark = snapshot.input_watermark();
    let guardrails = snapshot.guardrail_counts();
    PersistAnalysisSnapshot::new(
        snapshot.analysis_cutoff(),
        snapshot.configuration_digest(),
        InputWatermark::new(
            signed_count(watermark.eligible_count())?,
            signed_count(watermark.delayed_count())?,
            signed_count(watermark.exhausted_count())?,
            watermark.oldest_eligible_occurred_at(),
        )
        .map_err(map_repository_error)?,
        snapshot.outcome_rule_version(),
        snapshot.interval_algorithm_version(),
        signed_count(snapshot.guided_exposures())?,
        signed_count(snapshot.guided_completions())?,
        signed_count(snapshot.compact_exposures())?,
        signed_count(snapshot.compact_completions())?,
        GuardrailCounts::new(
            signed_count(guardrails.sync())?,
            signed_count(guardrails.fallback())?,
            signed_count(guardrails.validation())?,
            signed_count(guardrails.abandonment())?,
            signed_count(guardrails.diagnostic())?,
            signed_count(guardrails.unassociated())?,
            signed_count(guardrails.protection())?,
        )
        .map_err(map_repository_error)?,
        snapshot.effect_point(),
        snapshot.effect_lower(),
        snapshot.effect_upper(),
        map_engine_decision(snapshot.decision()),
        snapshot.decision_reason().as_str(),
    )
    .map_err(map_repository_error)
}

fn map_engine_decision(decision: ExperimentDecision) -> AnalysisDecision {
    match decision {
        ExperimentDecision::CompactWinner => AnalysisDecision::CompactWinner,
        ExperimentDecision::Inconclusive => AnalysisDecision::Inconclusive,
        ExperimentDecision::SafetyStopped => AnalysisDecision::SafetyStopped,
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

fn signed_count(value: u64) -> Result<i64, ExperimentAnalysisSnapshotRepositoryError> {
    i64::try_from(value).map_err(|_| ExperimentAnalysisSnapshotRepositoryError::Unavailable)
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
