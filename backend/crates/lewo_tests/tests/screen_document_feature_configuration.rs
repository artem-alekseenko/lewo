//! T123 feature-enablement outcomes for ScreenDocument delivery (FR-EXP-001).
//!
//! Applies the reviewed onboarding feature seed (in `3001`) through the T052 migrate
//! binary, then distinguishes enabled, disabled, missing, and malformed
//! configuration through the T121 feature-configuration port. Production module
//! registration remains T125; the adapter is compiled here via `#[path]` without
//! registering neighboring onboarding adapters. Experiment activation is never a
//! substitute for this flag.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use onboarding::application::ports::{
    FeatureConfigurationRepository, FeatureConfigurationRepositoryError, FeatureDefaultBehavior,
    LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
};
use serde_json::Value;
use sqlx::PgPool;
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

const FEATURE_SEED_VERSION: i64 = 3001;
const REVIEWED_CONFIGURATION_VERSION: &str = "v1";

static MIGRATE_BINARY: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();

fn backend_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn migrate_binary() -> Result<PathBuf> {
    match MIGRATE_BINARY.get_or_init(build_migrate_binary) {
        Ok(path) => Ok(path.clone()),
        Err(message) => bail!("{message}"),
    }
}

fn build_migrate_binary() -> std::result::Result<PathBuf, String> {
    let output = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "-p",
            "api_runtime",
            "--bin",
            "migrate",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(backend_root())
        .output()
        .map_err(|error| format!("failed to invoke cargo build: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "migrate binary build failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(Value::as_str) == Some("compiler-artifact")
            && message.pointer("/target/name").and_then(Value::as_str) == Some("migrate")
            && let Some(executable) = message.get("executable").and_then(Value::as_str)
        {
            return Ok(PathBuf::from(executable));
        }
    }
    Err("cargo build did not report the migrate executable".to_owned())
}

fn combined_output(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn binary_output_hides_connection_material(haystack: &str) -> bool {
    ![
        "postgres://",
        "postgresql://",
        "lewo_test",
        "password",
        "@127.",
    ]
    .iter()
    .any(|marker| haystack.contains(marker))
}

fn apply_feature_seed_via_migrate_binary(db: &IsolatedDatabase) -> Result<()> {
    let binary = migrate_binary()?;
    let output = Command::new(&binary)
        .env("LEWO_DATABASE_MIGRATION_URL", db.database_url())
        .output()
        .context("run migrate binary")?;
    let rendered = combined_output(&output);
    if !output.status.success() {
        bail!(
            "migrate binary failed for {}: {rendered}",
            db.safe_endpoint()
        );
    }
    assert!(
        rendered.contains("newly applied"),
        "first migrate binary run must apply reviewed migrations including the feature seed"
    );
    assert!(
        binary_output_hides_connection_material(&rendered),
        "migrate binary must not emit connection material"
    );
    Ok(())
}

async fn assert_feature_seed_applied(pool: &PgPool) -> Result<()> {
    let seed_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public._sqlx_migrations WHERE version = $1)",
    )
    .bind(FEATURE_SEED_VERSION)
    .fetch_one(pool)
    .await
    .context("check feature seed migration version")?;
    assert!(
        seed_recorded,
        "migrate binary must record onboarding feature seed {FEATURE_SEED_VERSION}"
    );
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

async fn prepared_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    apply_feature_seed_via_migrate_binary(db)?;
    let pool = db.connect_pool().await?;
    assert_feature_seed_applied(&pool).await?;
    insert_active_experiment(&pool).await?;
    Ok(pool)
}

#[tokio::test]
async fn screen_document_feature_configuration_enabled_after_migrate_binary_seed() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("screen_doc_feature_enabled")
        .await?;
    let pool = prepared_pool(&db).await?;
    let repository = SqlxFeatureConfigurationRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_feature()
        .await?
        .expect("reviewed feature seed must produce an enabled row");
    assert_eq!(
        loaded.feature_key.as_str(),
        LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY
    );
    assert!(
        loaded.enabled,
        "reviewed seed must enable onboarding independently of experiment activation"
    );
    assert_eq!(loaded.default_behavior, FeatureDefaultBehavior::Guided);
    assert_eq!(
        loaded.configuration_version.as_str(),
        REVIEWED_CONFIGURATION_VERSION
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn screen_document_feature_configuration_disabled_independent_of_experiment() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("screen_doc_feature_disabled")
        .await?;
    let pool = prepared_pool(&db).await?;
    sqlx::query(
        "UPDATE onboarding.onboarding_feature_configurations
            SET enabled = false
          WHERE feature_key = $1",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
    .execute(&pool)
    .await
    .context("disable reviewed feature after seed")?;
    let repository = SqlxFeatureConfigurationRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_feature()
        .await?
        .expect("disabled feature row");
    assert!(
        !loaded.enabled,
        "disabled feature configuration must remain disabled while an experiment is active"
    );
    assert_eq!(loaded.default_behavior, FeatureDefaultBehavior::Guided);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn screen_document_feature_configuration_missing_after_seed_row_removed() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("screen_doc_feature_missing")
        .await?;
    let pool = prepared_pool(&db).await?;
    sqlx::query("DELETE FROM onboarding.onboarding_feature_configurations WHERE feature_key = $1")
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .execute(&pool)
        .await
        .context("remove reviewed feature row after seed")?;
    let repository = SqlxFeatureConfigurationRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_feature()
        .await?;
    assert_eq!(
        loaded, None,
        "missing feature configuration must not invent an enabled default from experiment activation"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn screen_document_feature_configuration_malformed_fails_closed() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("screen_doc_feature_malformed")
        .await?;
    let pool = prepared_pool(&db).await?;
    sqlx::query(
        "ALTER TABLE onboarding.onboarding_feature_configurations
            DROP CONSTRAINT onboarding_feature_configurations_default_behavior_chk",
    )
    .execute(&pool)
    .await
    .context("drop default-behavior check to insert malformed fixture")?;
    sqlx::query(
        "UPDATE onboarding.onboarding_feature_configurations
            SET default_behavior = 'compact'
          WHERE feature_key = $1",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
    .execute(&pool)
    .await
    .context("store compact default-behavior as malformed fixture")?;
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
