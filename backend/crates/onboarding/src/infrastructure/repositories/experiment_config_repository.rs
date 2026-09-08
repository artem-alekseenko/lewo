//! SQLx adapter for the single onboarding layout-experiment row.
//!
//! Reads only `onboarding.experiment_configurations` for
//! `language-profile-onboarding-layout` version `1`. Feature configuration is a
//! separate persistence concept (FR-EXP-001/002, ADR-0002) and is never joined,
//! loaded, or interpreted here. Missing configuration is `Ok(None)`; this adapter
//! does not invent an active experiment or substitute feature enablement.
//!
//! Protection-regression stop (T177) calls the table-owner SECURITY DEFINER
//! function so the runtime role never receives table UPDATE. Production module
//! registration remains T151; transactional stop+audit wiring is the T177 adapter.

use std::time::Duration;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};

use crate::application::ports::experiment_configuration_repository::{
    AssignmentRuleVersion, ExperimentConfiguration, ExperimentConfigurationRepository,
    ExperimentConfigurationRepositoryError, ExperimentLifecycle, ExperimentOutcomeWindow,
    ExperimentReviewWindow, ExperimentVariantWeights, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion,
};

/// PostgreSQL implementation of [`ExperimentConfigurationRepository`].
///
/// Composition supplies the onboarding schema-scoped pool's inner [`PgPool`]
/// through [`crate::interface::onboarding_runtime::OnboardingRuntime`].
#[derive(Clone)]
pub(crate) struct SqlxExperimentConfigurationRepository {
    pool: PgPool,
}

/// Closed persist result of the protection-regression stop function (T177).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PersistProtectionRegressionStopOutcome {
    Stopped,
    AlreadyInactive,
}

impl SqlxExperimentConfigurationRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    #[must_use]
    #[allow(dead_code)] // Used by the T177 stop+audit adapter; T148 path-includes this file alone.
    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }
}

/// Run the closed stop function on a caller-owned connection/transaction.
pub(crate) async fn persist_protection_regression_stop_on(
    connection: &mut PgConnection,
) -> Result<PersistProtectionRegressionStopOutcome, ExperimentConfigurationRepositoryError> {
    let result: String = sqlx::query_scalar(
        "SELECT onboarding.stop_language_profile_onboarding_experiment_delivery()",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| ExperimentConfigurationRepositoryError::Unavailable)?;
    match result.as_str() {
        "stopped" => Ok(PersistProtectionRegressionStopOutcome::Stopped),
        "already_inactive" => Ok(PersistProtectionRegressionStopOutcome::AlreadyInactive),
        _ => Err(ExperimentConfigurationRepositoryError::CorruptStoredState),
    }
}

#[async_trait]
impl ExperimentConfigurationRepository for SqlxExperimentConfigurationRepository {
    async fn load_language_profile_onboarding_experiment(
        &self,
    ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError> {
        let rows = sqlx::query(
            "SELECT experiment_id,
                    experiment_version,
                    status,
                    guided_weight_bps,
                    compact_weight_bps,
                    assignment_rule_version,
                    (EXTRACT(EPOCH FROM outcome_window) * 1000000)::bigint AS outcome_window_micros,
                    (EXTRACT(EPOCH FROM review_window) * 1000000)::bigint AS review_window_micros,
                    (EXTRACT(EPOCH FROM started_at) * 1000000)::bigint AS started_at_micros,
                    (EXTRACT(EPOCH FROM stopped_at) * 1000000)::bigint AS stopped_at_micros,
                    stop_reason,
                    (EXTRACT(EPOCH FROM updated_at) * 1000000)::bigint AS updated_at_micros
               FROM onboarding.experiment_configurations
              WHERE experiment_id = $1
                AND experiment_version = $2
              LIMIT 2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| ExperimentConfigurationRepositoryError::Unavailable)?;

        match rows.as_slice() {
            [] => Ok(None),
            [row] => Ok(Some(parse_experiment_configuration(row)?)),
            _ => Err(ExperimentConfigurationRepositoryError::CorruptStoredState),
        }
    }
}

fn parse_experiment_configuration(
    row: &PgRow,
) -> Result<ExperimentConfiguration, ExperimentConfigurationRepositoryError> {
    let experiment_id_text: String = row
        .try_get("experiment_id")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let experiment_id =
        LanguageProfileOnboardingExperimentId::try_from_stored(&experiment_id_text)?;
    let experiment_version_value: i32 = row
        .try_get("experiment_version")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let experiment_version =
        LanguageProfileOnboardingExperimentVersion::try_from_stored(experiment_version_value)?;
    let status: String = row
        .try_get("status")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let guided_weight_bps: i32 = row
        .try_get("guided_weight_bps")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let compact_weight_bps: i32 = row
        .try_get("compact_weight_bps")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let weights = ExperimentVariantWeights::try_from_stored(guided_weight_bps, compact_weight_bps)?;
    let assignment_rule_version_text: String = row
        .try_get("assignment_rule_version")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let assignment_rule_version =
        AssignmentRuleVersion::try_from_stored(&assignment_rule_version_text)?;
    let outcome_window_micros: i64 = row
        .try_get("outcome_window_micros")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let outcome_window = ExperimentOutcomeWindow::try_from_stored(duration_from_stored_micros(
        outcome_window_micros,
    )?)?;
    let review_window_micros: i64 = row
        .try_get("review_window_micros")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let review_window = ExperimentReviewWindow::try_from_stored(duration_from_stored_micros(
        review_window_micros,
    )?)?;
    let started_at_micros: Option<i64> = row
        .try_get("started_at_micros")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let stopped_at_micros: Option<i64> = row
        .try_get("stopped_at_micros")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let stop_reason: Option<String> = row
        .try_get("stop_reason")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let lifecycle = ExperimentLifecycle::try_from_stored(
        &status,
        started_at_micros.map(ServerInstant::from_unix_micros),
        stopped_at_micros.map(ServerInstant::from_unix_micros),
        stop_reason.as_deref(),
    )?;
    let updated_at_micros: i64 = row
        .try_get("updated_at_micros")
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    Ok(ExperimentConfiguration::new(
        experiment_id,
        experiment_version,
        lifecycle,
        weights,
        assignment_rule_version,
        outcome_window,
        review_window,
        ServerInstant::from_unix_micros(updated_at_micros),
    ))
}

fn duration_from_stored_micros(
    micros: i64,
) -> Result<Duration, ExperimentConfigurationRepositoryError> {
    let micros = u64::try_from(micros)
        .map_err(|_| ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    let nanos = micros
        .checked_mul(1_000)
        .ok_or(ExperimentConfigurationRepositoryError::CorruptStoredState)?;
    Ok(Duration::from_nanos(nanos))
}
