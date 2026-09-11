//! Onboarding-owned experiment-analysis facts adapter (CL-003, DM-012, ADR-0001).
//!
//! Derives sufficient statistics from counted exposures, completion projections,
//! and product facts. Never joins `language_profile` tables. Missing counts are
//! not invented: malformed aggregates fail closed.

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use shared_kernel::ServerInstant;
use sqlx::{PgPool, Row};

use crate::application::decide_experiment::VariantPrimaryCounts;
use crate::application::ports::experiment_configuration_repository::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    PROTECTION_REGRESSION_STOP_REASON,
};
use crate::application::ports::{
    ExperimentAnalysisFacts, ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepository,
    ExperimentAnalysisFactsRepositoryError, ExperimentConfiguration,
    ExperimentConfigurationRepository, ExperimentLifecycle,
};
use crate::infrastructure::repositories::experiment_config_repository::SqlxExperimentConfigurationRepository;

/// PostgreSQL implementation of mature-cohort analysis facts.
pub(crate) struct SqlxExperimentAnalysisFactsRepository {
    pool: PgPool,
    configurations: SqlxExperimentConfigurationRepository,
}

impl SqlxExperimentAnalysisFactsRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self {
            configurations: SqlxExperimentConfigurationRepository::new(pool.clone()),
            pool,
        }
    }
}

#[async_trait]
impl ExperimentAnalysisFactsRepository for SqlxExperimentAnalysisFactsRepository {
    async fn load_language_profile_onboarding_analysis_facts(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepositoryError> {
        let configuration = self
            .configurations
            .load_language_profile_onboarding_experiment()
            .await
            .map_err(map_configuration_error)?
            .ok_or(ExperimentAnalysisFactsRepositoryError::Unavailable)?;
        let outcome_window_micros =
            i64::try_from(configuration.outcome_window.as_duration().as_micros())
                .map_err(|_| ExperimentAnalysisFactsRepositoryError::CorruptStoredState)?;
        let cutoff_micros = analysis_cutoff.as_unix_micros();

        let guided =
            load_variant_counts(&self.pool, "guided", cutoff_micros, outcome_window_micros).await?;
        let compact =
            load_variant_counts(&self.pool, "compact", cutoff_micros, outcome_window_micros)
                .await?;
        if guided.open_windows() > 0 || compact.open_windows() > 0 {
            return Ok(ExperimentAnalysisFactsOutcome::WaitingForMatureWindows);
        }

        let diagnostic_exposures = count_experiment_bound(
            &self.pool,
            "SELECT COUNT(*)::bigint AS n
               FROM onboarding.onboarding_event_ingestions
              WHERE ingestion_result = 'diagnostic_only'
                AND experiment_id = $1
                AND experiment_version = $2",
        )
        .await?;
        let sync_failures = count_unbound(
            &self.pool,
            "SELECT COUNT(*)::bigint AS n
               FROM onboarding.onboarding_product_facts
              WHERE fact_type = 'sync_failure'",
        )
        .await?;
        let fallback_attempts = count_unbound(
            &self.pool,
            "SELECT COUNT(*)::bigint AS n
               FROM onboarding.onboarding_product_facts
              WHERE fact_type = 'fallback'",
        )
        .await?;
        let unassociated_completions = count_unbound(
            &self.pool,
            "SELECT COUNT(*)::bigint AS n
               FROM onboarding.profile_completion_projections AS completion
              WHERE NOT EXISTS (
                    SELECT 1
                      FROM onboarding.counted_exposures AS exposure
                     WHERE exposure.product_user_id = completion.product_user_id
                       AND exposure.onboarding_session_id = completion.onboarding_session_id
                       AND exposure.document_id = completion.document_id
                )",
        )
        .await?;
        let assigned_render_attempts = guided
            .exposures()
            .checked_add(compact.exposures())
            .and_then(|value| value.checked_add(diagnostic_exposures))
            .ok_or(ExperimentAnalysisFactsRepositoryError::CorruptStoredState)?;
        if fallback_attempts > assigned_render_attempts {
            return Err(ExperimentAnalysisFactsRepositoryError::CorruptStoredState);
        }
        let protection_regressions = match &configuration.lifecycle {
            ExperimentLifecycle::Stopped { stop_reason, .. }
                if stop_reason.as_str() == PROTECTION_REGRESSION_STOP_REASON =>
            {
                1
            }
            _ => 0,
        };

        let facts = ExperimentAnalysisFacts::new(
            configuration_digest(&configuration),
            guided,
            compact,
            assigned_render_attempts,
            sync_failures,
            fallback_attempts,
            diagnostic_exposures,
            unassociated_completions,
            protection_regressions,
        )?;
        Ok(ExperimentAnalysisFactsOutcome::Ready(facts))
    }
}

async fn load_variant_counts(
    pool: &PgPool,
    variant: &str,
    cutoff_micros: i64,
    outcome_window_micros: i64,
) -> Result<VariantPrimaryCounts, ExperimentAnalysisFactsRepositoryError> {
    let row = sqlx::query(
        "WITH exposures AS (
            SELECT exposure.product_user_id,
                   exposure.onboarding_session_id,
                   exposure.document_id,
                   (EXTRACT(EPOCH FROM exposure.canonical_exposure_at) * 1000000)::bigint
                       AS exposure_micros
              FROM onboarding.counted_exposures AS exposure
             WHERE exposure.experiment_id = $1
               AND exposure.experiment_version = $2
               AND exposure.variant = $3
        ),
        classified AS (
            SELECT CASE
                       WHEN completion.accepted_at IS NOT NULL
                        AND (EXTRACT(EPOCH FROM completion.accepted_at) * 1000000)::bigint
                            >= exposures.exposure_micros
                        AND (EXTRACT(EPOCH FROM completion.accepted_at) * 1000000)::bigint
                            <= exposures.exposure_micros + $4
                       THEN 'completed'
                       WHEN exposures.exposure_micros + $4 > $5 THEN 'open'
                       ELSE 'abandoned'
                   END AS outcome
              FROM exposures
              LEFT JOIN onboarding.profile_completion_projections AS completion
                ON completion.product_user_id = exposures.product_user_id
               AND completion.onboarding_session_id = exposures.onboarding_session_id
               AND completion.document_id = exposures.document_id
        )
        SELECT COUNT(*) FILTER (WHERE outcome = 'completed')::bigint AS completions,
               COUNT(*) FILTER (WHERE outcome = 'abandoned')::bigint AS abandonments,
               COUNT(*) FILTER (WHERE outcome = 'open')::bigint AS open_windows,
               COUNT(*)::bigint AS exposures
          FROM classified",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(variant)
    .bind(outcome_window_micros)
    .bind(cutoff_micros)
    .fetch_one(pool)
    .await
    .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?;

    let exposures = non_negative_count(
        row.try_get("exposures")
            .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?,
    )?;
    let completions = non_negative_count(
        row.try_get("completions")
            .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?,
    )?;
    let abandonments = non_negative_count(
        row.try_get("abandonments")
            .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?,
    )?;
    let open_windows = non_negative_count(
        row.try_get("open_windows")
            .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?,
    )?;
    let repeated_validations = count_variant_bound(
        pool,
        "SELECT COUNT(*)::bigint AS n
           FROM onboarding.onboarding_product_facts AS fact
           INNER JOIN onboarding.counted_exposures AS exposure
             ON exposure.document_id = fact.document_id
            AND exposure.product_user_id = fact.product_user_id
            AND exposure.onboarding_session_id = fact.onboarding_session_id
          WHERE fact.fact_type = 'validation'
            AND exposure.experiment_id = $1
            AND exposure.experiment_version = $2
            AND exposure.variant = $3",
        variant,
    )
    .await?;
    VariantPrimaryCounts::new(
        exposures,
        completions,
        abandonments,
        open_windows,
        repeated_validations,
    )
    .map_err(|_| ExperimentAnalysisFactsRepositoryError::CorruptStoredState)
}

async fn count_unbound(
    pool: &PgPool,
    sql: &'static str,
) -> Result<u64, ExperimentAnalysisFactsRepositoryError> {
    let row = sqlx::query(sql)
        .fetch_one(pool)
        .await
        .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?;
    scalar_count(row)
}

async fn count_experiment_bound(
    pool: &PgPool,
    sql: &'static str,
) -> Result<u64, ExperimentAnalysisFactsRepositoryError> {
    let row = sqlx::query(sql)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .fetch_one(pool)
        .await
        .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?;
    scalar_count(row)
}

async fn count_variant_bound(
    pool: &PgPool,
    sql: &'static str,
    variant: &str,
) -> Result<u64, ExperimentAnalysisFactsRepositoryError> {
    let row = sqlx::query(sql)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .bind(variant)
        .fetch_one(pool)
        .await
        .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?;
    scalar_count(row)
}

fn scalar_count(row: sqlx::postgres::PgRow) -> Result<u64, ExperimentAnalysisFactsRepositoryError> {
    non_negative_count(
        row.try_get("n")
            .map_err(|_| ExperimentAnalysisFactsRepositoryError::Unavailable)?,
    )
}

fn non_negative_count(value: i64) -> Result<u64, ExperimentAnalysisFactsRepositoryError> {
    u64::try_from(value).map_err(|_| ExperimentAnalysisFactsRepositoryError::CorruptStoredState)
}

fn map_configuration_error(
    error: crate::application::ports::experiment_configuration_repository::ExperimentConfigurationRepositoryError,
) -> ExperimentAnalysisFactsRepositoryError {
    match error {
        crate::application::ports::experiment_configuration_repository::ExperimentConfigurationRepositoryError::Unavailable => {
            ExperimentAnalysisFactsRepositoryError::Unavailable
        }
        crate::application::ports::experiment_configuration_repository::ExperimentConfigurationRepositoryError::CorruptStoredState => {
            ExperimentAnalysisFactsRepositoryError::CorruptStoredState
        }
    }
}

fn configuration_digest(configuration: &ExperimentConfiguration) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(configuration.experiment_id.as_str().as_bytes());
    hasher.update(configuration.experiment_version.as_i32().to_le_bytes());
    hasher.update(configuration.lifecycle.as_str().as_bytes());
    hasher.update(configuration.weights.guided_weight_bps().to_le_bytes());
    hasher.update(configuration.weights.compact_weight_bps().to_le_bytes());
    hasher.update(configuration.assignment_rule_version.as_str().as_bytes());
    hasher.update(
        configuration
            .outcome_window
            .as_duration()
            .as_micros()
            .to_le_bytes(),
    );
    hasher.update(
        configuration
            .review_window
            .as_duration()
            .as_micros()
            .to_le_bytes(),
    );
    hasher.update(configuration.updated_at.as_unix_micros().to_le_bytes());
    hasher.finalize().into()
}
