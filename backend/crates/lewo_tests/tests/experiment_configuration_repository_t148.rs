//! T148 SQLx experiment-configuration repository regressions.
//!
//! Production module registration remains T151. Including the exact source file here
//! compiles and exercises T148 without registering neighboring onboarding adapters.

use std::path::Path;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ports::{
    COMPACT_WEIGHT_BPS, ExperimentConfiguration, ExperimentConfigurationRepository,
    ExperimentConfigurationRepositoryError, ExperimentLifecycle, GUIDED_WEIGHT_BPS,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY, OUTCOME_WINDOW, PROTECTION_REGRESSION_STOP_REASON,
    REVIEW_WINDOW,
};
use onboarding::application::{
    OnboardingExperimentStopReason, StopExperimentDeliveryCommand, StopExperimentDeliveryOutcome,
};
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) mod experiment_configuration_repository {
            pub(crate) use onboarding::application::ports::experiment_configuration_repository::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/experiment_config_repository.rs"]
mod experiment_config_repository;

use experiment_config_repository::{
    PersistProtectionRegressionStopOutcome, SqlxExperimentConfigurationRepository,
    persist_protection_regression_stop_on,
};

const REVIEWED_UPDATED_AT_MICROS: i64 = 1_700_000_000_000_000;
const REVIEWED_STARTED_AT_MICROS: i64 = 1_700_000_000_000_100;
const REVIEWED_STOPPED_AT_MICROS: i64 = 1_700_000_000_000_200;

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn onboarding_runtime_role_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_onboarding")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect lewo_onboarding runtime-role pool")
}

async fn clear_experiment_row(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM onboarding.experiment_configurations
          WHERE experiment_id = $1",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .execute(pool)
    .await
    .context("clear reviewed experiment-configuration rows")?;
    Ok(())
}

async fn insert_feature_row(pool: &PgPool, enabled: bool) -> Result<()> {
    sqlx::query("DELETE FROM onboarding.onboarding_feature_configurations WHERE feature_key = $1")
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .execute(pool)
        .await
        .context("clear reviewed feature-configuration row")?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_feature_configurations(
            feature_key, enabled, default_behavior, configuration_version, updated_at)
         VALUES ($1, $2, 'guided', 'cfg-v1', now())",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
    .bind(enabled)
    .execute(pool)
    .await
    .context("insert reviewed feature-configuration row")?;
    Ok(())
}

struct ExperimentRowFixture {
    experiment_version: i32,
    status: &'static str,
    guided_weight_bps: i32,
    compact_weight_bps: i32,
    outcome_window_sql: &'static str,
    review_window_sql: &'static str,
    started_at_micros: Option<i64>,
    stopped_at_micros: Option<i64>,
    stop_reason: Option<&'static str>,
}

impl ExperimentRowFixture {
    fn reviewed_draft() -> Self {
        Self {
            experiment_version: LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            status: "draft",
            guided_weight_bps: GUIDED_WEIGHT_BPS,
            compact_weight_bps: COMPACT_WEIGHT_BPS,
            outcome_window_sql: "24 hours",
            review_window_sql: "90 days",
            started_at_micros: None,
            stopped_at_micros: None,
            stop_reason: None,
        }
    }

    fn reviewed_active() -> Self {
        Self {
            status: "active",
            started_at_micros: Some(REVIEWED_STARTED_AT_MICROS),
            ..Self::reviewed_draft()
        }
    }

    fn with_version(mut self, experiment_version: i32) -> Self {
        self.experiment_version = experiment_version;
        self
    }

    fn with_weights(mut self, guided_weight_bps: i32, compact_weight_bps: i32) -> Self {
        self.guided_weight_bps = guided_weight_bps;
        self.compact_weight_bps = compact_weight_bps;
        self
    }

    fn with_windows(
        mut self,
        outcome_window_sql: &'static str,
        review_window_sql: &'static str,
    ) -> Self {
        self.outcome_window_sql = outcome_window_sql;
        self.review_window_sql = review_window_sql;
        self
    }

    async fn insert(self, pool: &PgPool) -> Result<()> {
        sqlx::query(
            "INSERT INTO onboarding.experiment_configurations(
                experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
                assignment_rule_version, outcome_window, review_window,
                started_at, stopped_at, stop_reason, updated_at)
             VALUES (
                $1, $2, $3, $4, $5, 'layout-v1',
                $6::interval, $7::interval,
                CASE WHEN $8::bigint IS NULL THEN NULL
                     ELSE TIMESTAMPTZ 'epoch' + $8 * INTERVAL '1 microsecond' END,
                CASE WHEN $9::bigint IS NULL THEN NULL
                     ELSE TIMESTAMPTZ 'epoch' + $9 * INTERVAL '1 microsecond' END,
                $10,
                TIMESTAMPTZ 'epoch' + $11 * INTERVAL '1 microsecond')",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(self.experiment_version)
        .bind(self.status)
        .bind(self.guided_weight_bps)
        .bind(self.compact_weight_bps)
        .bind(self.outcome_window_sql)
        .bind(self.review_window_sql)
        .bind(self.started_at_micros)
        .bind(self.stopped_at_micros)
        .bind(self.stop_reason)
        .bind(REVIEWED_UPDATED_AT_MICROS)
        .execute(pool)
        .await
        .with_context(|| format!("insert experiment-configuration row status={}", self.status))?;
        Ok(())
    }
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/experiment_config_repository.rs"),
    )?)
}

fn assert_redacted_error(
    loaded: Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>,
) {
    let rendered = format!(
        "{loaded:?} {}",
        ExperimentConfigurationRepositoryError::CorruptStoredState
    );
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

#[test]
fn experiment_configuration_repository_source_does_not_read_feature_configuration() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        !source.contains("onboarding_feature_configurations"),
        "experiment-configuration adapter must not read onboarding_feature_configurations"
    );
    assert!(
        !source.contains("language-profile-onboarding-enabled"),
        "experiment-configuration adapter must not name the feature key"
    );
    assert!(
        source.contains("onboarding.experiment_configurations"),
        "experiment-configuration adapter must query the owning experiment-configuration table"
    );
    assert!(
        source.contains("language-profile-onboarding-layout"),
        "experiment-configuration adapter must name the reviewed experiment id"
    );
    assert!(
        source.contains("stop_language_profile_onboarding_experiment_delivery"),
        "experiment-configuration adapter must call the closed protection-regression stop function"
    );
    assert!(
        !source.contains("update onboarding.experiment_configurations"),
        "runtime adapter must not UPDATE experiment_configurations directly"
    );
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_missing")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_experiment_row(&pool).await?;
    insert_feature_row(&pool, true).await?;
    ExperimentRowFixture::reviewed_draft()
        .with_version(2)
        .insert(&pool)
        .await?;
    let repository = SqlxExperimentConfigurationRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_experiment()
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_loads_draft_independently_of_feature() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_draft")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_experiment_row(&pool).await?;
    insert_feature_row(&pool, true).await?;
    ExperimentRowFixture::reviewed_draft().insert(&pool).await?;
    let repository = SqlxExperimentConfigurationRepository::new(pool.clone());

    let loaded = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("draft experiment row");
    assert_eq!(
        loaded.experiment_id.as_str(),
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
    );
    assert_eq!(
        loaded.experiment_version.as_i32(),
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
    );
    assert_eq!(loaded.lifecycle, ExperimentLifecycle::Draft);
    assert!(!loaded.lifecycle.is_active());
    assert_eq!(loaded.weights.guided_weight_bps(), GUIDED_WEIGHT_BPS);
    assert_eq!(loaded.weights.compact_weight_bps(), COMPACT_WEIGHT_BPS);
    assert_eq!(loaded.assignment_rule_version.as_str(), "layout-v1");
    assert_eq!(loaded.outcome_window.as_duration(), OUTCOME_WINDOW);
    assert_eq!(loaded.review_window.as_duration(), REVIEW_WINDOW);
    assert_eq!(
        loaded.updated_at.as_unix_micros(),
        REVIEWED_UPDATED_AT_MICROS
    );

    sqlx::query("UPDATE onboarding.onboarding_feature_configurations SET enabled = false")
        .execute(&pool)
        .await?;
    let after_feature_disable = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("draft remains independent of feature disable");
    assert_eq!(after_feature_disable.lifecycle, ExperimentLifecycle::Draft);
    assert!(!after_feature_disable.lifecycle.is_active());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_loads_active_and_stopped_states() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_lifecycle")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_experiment_row(&pool).await?;
    ExperimentRowFixture::reviewed_active()
        .insert(&pool)
        .await?;
    let repository = SqlxExperimentConfigurationRepository::new(pool.clone());

    let active = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("active experiment row");
    assert_eq!(
        active.lifecycle,
        ExperimentLifecycle::Active {
            started_at: shared_kernel::ServerInstant::from_unix_micros(REVIEWED_STARTED_AT_MICROS),
        }
    );
    assert!(active.lifecycle.is_active());

    sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'stopped',
                stopped_at = TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond',
                stop_reason = 'protection_regression'",
    )
    .bind(REVIEWED_STOPPED_AT_MICROS)
    .execute(&pool)
    .await?;

    let stopped = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("stopped experiment row");
    match stopped.lifecycle {
        ExperimentLifecycle::Stopped {
            started_at,
            stopped_at,
            ref stop_reason,
        } => {
            assert_eq!(started_at.as_unix_micros(), REVIEWED_STARTED_AT_MICROS);
            assert_eq!(stopped_at.as_unix_micros(), REVIEWED_STOPPED_AT_MICROS);
            assert_eq!(stop_reason.as_str(), "protection_regression");
        }
        other => panic!("expected stopped lifecycle, got {other:?}"),
    }
    assert!(!stopped.lifecycle.is_active());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_loads_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_role")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    clear_experiment_row(&owner_pool).await?;
    ExperimentRowFixture::reviewed_draft()
        .insert(&owner_pool)
        .await?;

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime_pool)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_select: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_configurations',
            'SELECT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(can_select);
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_configurations',
            'INSERT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        !can_insert,
        "lewo_onboarding must not insert experiment configuration"
    );
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_configurations',
            'UPDATE')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE experiment_configurations; stop uses SECURITY DEFINER"
    );
    let can_execute_stop: bool = sqlx::query_scalar(
        "SELECT has_function_privilege(
            current_user,
            'onboarding.stop_language_profile_onboarding_experiment_delivery()',
            'EXECUTE')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        can_execute_stop,
        "lewo_onboarding must EXECUTE the protection-regression stop function"
    );

    let repository = SqlxExperimentConfigurationRepository::new(runtime_pool);
    let loaded = repository
        .load_language_profile_onboarding_experiment()
        .await
        .with_context(|| "load under lewo_onboarding")?
        .expect("experiment row visible to runtime role");
    assert_eq!(loaded.lifecycle, ExperimentLifecycle::Draft);
    assert_eq!(loaded.weights.guided_weight_bps(), GUIDED_WEIGHT_BPS);
    assert_eq!(loaded.weights.compact_weight_bps(), COMPACT_WEIGHT_BPS);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_rejects_non_reviewed_stored_weights() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_corrupt_weights")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_experiment_row(&pool).await?;
    ExperimentRowFixture::reviewed_draft()
        .with_weights(6_000, 4_000)
        .insert(&pool)
        .await?;

    let repository = SqlxExperimentConfigurationRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_experiment()
        .await;
    assert_eq!(
        loaded,
        Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
    );
    assert_redacted_error(loaded);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_rejects_non_reviewed_stored_windows() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_corrupt_windows")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_experiment_row(&pool).await?;
    ExperimentRowFixture::reviewed_draft()
        .with_windows("1 hour", "90 days")
        .insert(&pool)
        .await?;

    let repository = SqlxExperimentConfigurationRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_experiment()
        .await;
    assert_eq!(
        loaded,
        Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
    );
    assert_redacted_error(loaded);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_stops_active_experiment_through_runtime_role()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_stop_active")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    clear_experiment_row(&owner_pool).await?;
    ExperimentRowFixture::reviewed_active()
        .insert(&owner_pool)
        .await?;

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let mut connection = runtime_pool.acquire().await?;
    let outcome = persist_protection_regression_stop_on(connection.as_mut())
        .await
        .context("persist protection-regression stop")?;
    assert_eq!(outcome, PersistProtectionRegressionStopOutcome::Stopped);

    let repository = SqlxExperimentConfigurationRepository::new(runtime_pool.clone());
    let stopped = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("stopped experiment row");
    match stopped.lifecycle {
        ExperimentLifecycle::Stopped {
            ref stop_reason, ..
        } => {
            assert_eq!(stop_reason.as_str(), PROTECTION_REGRESSION_STOP_REASON);
        }
        other => panic!("expected stopped lifecycle, got {other:?}"),
    }
    assert!(!stopped.lifecycle.is_active());

    let second = persist_protection_regression_stop_on(connection.as_mut()).await?;
    assert_eq!(
        second,
        PersistProtectionRegressionStopOutcome::AlreadyInactive
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_repository_stop_is_inactive_for_draft() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_stop_inactive")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    clear_experiment_row(&owner_pool).await?;
    ExperimentRowFixture::reviewed_draft()
        .insert(&owner_pool)
        .await?;

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let mut connection = runtime_pool.acquire().await?;
    let draft_outcome = persist_protection_regression_stop_on(connection.as_mut()).await?;
    assert_eq!(
        draft_outcome,
        PersistProtectionRegressionStopOutcome::AlreadyInactive
    );
    let repository = SqlxExperimentConfigurationRepository::new(runtime_pool.clone());
    let still_draft = repository
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("draft row unchanged");
    assert_eq!(still_draft.lifecycle, ExperimentLifecycle::Draft);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn experiment_configuration_stop_records_audit_and_forces_guided_without_assignment()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_experiment_cfg_stop_audit")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    clear_experiment_row(&owner_pool).await?;
    ExperimentRowFixture::reviewed_active()
        .insert(&owner_pool)
        .await?;

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let onboarding = OnboardingRuntime::new(runtime_pool.clone()).expect("onboarding runtime");
    let first = onboarding
        .stop_experiment_delivery()
        .stop(StopExperimentDeliveryCommand::new(
            OnboardingExperimentStopReason::ProtectionRegression,
            None,
        ))
        .await
        .context("stop experimental delivery")?;
    assert_eq!(first, StopExperimentDeliveryOutcome::Stopped);

    let loaded = onboarding
        .experiment_configuration()
        .load_language_profile_onboarding_experiment()
        .await?
        .expect("stopped configuration");
    assert!(!loaded.lifecycle.is_active());
    match loaded.lifecycle {
        ExperimentLifecycle::Stopped {
            ref stop_reason, ..
        } => {
            assert_eq!(stop_reason.as_str(), PROTECTION_REGRESSION_STOP_REASON);
        }
        other => panic!("expected stopped lifecycle, got {other:?}"),
    }

    let audits: Vec<(String, String, String, Option<String>, serde_json::Value)> = sqlx::query_as(
        "SELECT category, outcome, reason, product_user_id::pg_catalog.text, details
           FROM onboarding.onboarding_audit_records
          WHERE category = 'experiment_safety_stop'",
    )
    .fetch_all(&runtime_pool)
    .await
    .context("load experiment-stop audits")?;
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].0, "experiment_safety_stop");
    assert_eq!(audits[0].1, "stopped");
    assert_eq!(audits[0].2, "protection_regression");
    assert_eq!(audits[0].3, None);
    assert_eq!(
        audits[0].4["experiment_decision"],
        serde_json::json!("safety_stopped")
    );
    assert_eq!(audits[0].4["fallback_kind"], serde_json::json!("guided"));

    let second = onboarding
        .stop_experiment_delivery()
        .stop(StopExperimentDeliveryCommand::new(
            OnboardingExperimentStopReason::ProtectionRegression,
            None,
        ))
        .await?;
    assert_eq!(second, StopExperimentDeliveryOutcome::AlreadyInactive);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM onboarding.onboarding_audit_records
          WHERE category = 'experiment_safety_stop'",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert_eq!(
        audit_count, 1,
        "already-inactive stop must not duplicate audit"
    );

    db.cleanup().await?;
    Ok(())
}
