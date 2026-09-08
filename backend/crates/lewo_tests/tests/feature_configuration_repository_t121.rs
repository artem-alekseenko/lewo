//! T121 SQLx feature-configuration repository regressions.
//!
//! Production module registration remains T125. Including the exact source file here
//! compiles and exercises T121 without registering neighboring onboarding adapters.

use std::path::Path;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ports::{
    FeatureConfigurationRepository, FeatureConfigurationRepositoryError, FeatureDefaultBehavior,
    LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) mod feature_configuration_repository {
            pub(crate) use onboarding::application::ports::feature_configuration_repository::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/feature_configuration_repository.rs"]
mod feature_configuration_repository;

use feature_configuration_repository::SqlxFeatureConfigurationRepository;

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

async fn clear_feature_row(pool: &PgPool) -> Result<()> {
    sqlx::query("DELETE FROM onboarding.onboarding_feature_configurations WHERE feature_key = $1")
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .execute(pool)
        .await
        .context("clear reviewed feature-configuration row")?;
    Ok(())
}

async fn insert_feature_row(pool: &PgPool, enabled: bool, version: &str) -> Result<()> {
    clear_feature_row(pool).await?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_feature_configurations(
            feature_key, enabled, default_behavior, configuration_version, updated_at)
         VALUES ($1, $2, 'guided', $3, TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond')",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
    .bind(enabled)
    .bind(version)
    .bind(1_700_000_000_000_000_i64)
    .execute(pool)
    .await
    .context("insert reviewed feature-configuration row")?;
    Ok(())
}

async fn insert_active_experiment(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .execute(pool)
    .await
    .context("clear reviewed experiment-configuration seed")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_configurations(
            experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
            assignment_rule_version, outcome_window, review_window, started_at, updated_at)
         VALUES (
            'language-profile-onboarding-layout', 1, 'active', 5000, 5000, 'v1',
            INTERVAL '24 hours', INTERVAL '90 days', now(), now())",
    )
    .execute(pool)
    .await
    .context("insert active experiment-configuration row")?;
    Ok(())
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../onboarding/src/infrastructure/repositories/feature_configuration_repository.rs",
        ),
    )?)
}

#[test]
fn feature_configuration_repository_source_does_not_read_experiment_configuration() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        !source.contains("experiment_configurations"),
        "feature-configuration adapter must not read experiment_configurations"
    );
    assert!(
        !source.contains("experiment_config"),
        "feature-configuration adapter must stay separate from experiment configuration"
    );
    assert!(
        !source.contains("language-profile-onboarding-layout"),
        "feature-configuration adapter must not name the experiment id"
    );
    assert!(
        source.contains("onboarding.onboarding_feature_configurations"),
        "feature-configuration adapter must query the owning feature-configuration table"
    );
    Ok(())
}

#[tokio::test]
async fn feature_configuration_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_feature_cfg_missing")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_feature_row(&pool).await?;
    insert_active_experiment(&pool).await?;
    let repository = SqlxFeatureConfigurationRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_feature()
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn feature_configuration_repository_loads_enabled_and_disabled_independently_of_experiment()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_feature_cfg_enabled")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    insert_active_experiment(&pool).await?;
    insert_feature_row(&pool, true, "cfg-v1").await?;
    let repository = SqlxFeatureConfigurationRepository::new(pool.clone());

    let enabled = repository
        .load_language_profile_onboarding_feature()
        .await?
        .expect("enabled feature row");
    assert_eq!(
        enabled.feature_key.as_str(),
        LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY
    );
    assert!(enabled.enabled);
    assert_eq!(enabled.default_behavior, FeatureDefaultBehavior::Guided);
    assert_eq!(enabled.configuration_version.as_str(), "cfg-v1");
    assert_eq!(enabled.updated_at.as_unix_micros(), 1_700_000_000_000_000);

    sqlx::query("UPDATE onboarding.onboarding_feature_configurations SET enabled = false")
        .execute(&pool)
        .await?;
    let disabled = repository
        .load_language_profile_onboarding_feature()
        .await?
        .expect("disabled feature row");
    assert!(!disabled.enabled);
    assert_eq!(disabled.default_behavior, FeatureDefaultBehavior::Guided);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn feature_configuration_repository_loads_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_feature_cfg_role")
        .await?;
    migrate(&db).await?;
    let owner_pool = db.connect_pool().await?;
    insert_feature_row(&owner_pool, false, "role-v1").await?;

    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime_pool)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_select: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_feature_configurations',
            'SELECT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(can_select);
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_feature_configurations',
            'INSERT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        !can_insert,
        "lewo_onboarding must not insert feature configuration"
    );

    let repository = SqlxFeatureConfigurationRepository::new(runtime_pool);
    let loaded = repository
        .load_language_profile_onboarding_feature()
        .await
        .with_context(|| "load under lewo_onboarding")?
        .expect("feature row visible to runtime role");
    assert!(!loaded.enabled);
    assert_eq!(loaded.configuration_version.as_str(), "role-v1");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn feature_configuration_repository_rejects_malformed_stored_default_behavior() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_feature_cfg_corrupt")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    clear_feature_row(&pool).await?;
    sqlx::query(
        "ALTER TABLE onboarding.onboarding_feature_configurations
            DROP CONSTRAINT onboarding_feature_configurations_default_behavior_chk",
    )
    .execute(&pool)
    .await
    .context("drop default-behavior check to insert corrupt fixture")?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_feature_configurations(
            feature_key, enabled, default_behavior, configuration_version, updated_at)
         VALUES ($1, true, 'compact', 'cfg-v1', now())",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
    .execute(&pool)
    .await
    .context("insert compact default-behavior fixture")?;

    let repository = SqlxFeatureConfigurationRepository::new(pool);
    let loaded = repository.load_language_profile_onboarding_feature().await;
    assert_eq!(
        loaded,
        Err(FeatureConfigurationRepositoryError::CorruptStoredState)
    );
    let rendered = format!(
        "{loaded:?} {}",
        FeatureConfigurationRepositoryError::CorruptStoredState
    );
    assert!(!rendered.to_ascii_lowercase().contains("postgres"));
    assert!(!rendered.to_ascii_lowercase().contains("password"));

    db.cleanup().await?;
    Ok(())
}
