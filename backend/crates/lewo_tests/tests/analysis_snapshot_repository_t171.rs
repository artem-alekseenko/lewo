//! T171 SQLx analysis-snapshot repository regressions.
//!
//! Production composition registration remains T172. Including the exact source
//! file here compiles and exercises T171 without wiring neighboring decision
//! application services.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use shared_kernel::ServerInstant;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::{
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
        };
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/analysis_snapshot_repository.rs"]
mod analysis_snapshot_repository;

use analysis_snapshot_repository::{
    AnalysisDecision, AnalysisSnapshotRepositoryError, GuardrailCounts, InputWatermark,
    PersistAnalysisSnapshot, PersistAnalysisSnapshotOutcome, SqlxAnalysisSnapshotRepository,
};

fn now_micros() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_micros(),
    )
    .expect("current epoch micros fit i64")
}

fn digest(seed: u8) -> [u8; 32] {
    [seed; 32]
}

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

fn empty_guardrails() -> Result<GuardrailCounts, AnalysisSnapshotRepositoryError> {
    GuardrailCounts::new(0, 0, 0, 0, 0, 0, 0)
}

fn empty_watermark() -> Result<InputWatermark, AnalysisSnapshotRepositoryError> {
    InputWatermark::new(0, 0, 0, None)
}

fn persist_command(
    cutoff: ServerInstant,
    decision: AnalysisDecision,
    reason: &str,
    digest_seed: u8,
) -> Result<PersistAnalysisSnapshot, AnalysisSnapshotRepositoryError> {
    PersistAnalysisSnapshot::new(
        cutoff,
        digest(digest_seed),
        empty_watermark()?,
        "outcome-window-24h-v1",
        "newcombe-wilson-95-v1",
        120,
        70,
        120,
        80,
        empty_guardrails()?,
        "0.08333333",
        "0.01000000",
        "0.15000000",
        decision,
        reason,
    )
}

fn assert_redacted_error(error: AnalysisSnapshotRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/analysis_snapshot_repository.rs"),
    )?)
}

#[test]
fn analysis_snapshot_repository_source_stays_append_only_and_cutoff_unique() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.experiment_analysis_snapshots"),
        "analysis adapter must query the owning analysis-snapshot table"
    );
    assert!(
        source.contains("on conflict (experiment_id, experiment_version, analysis_cutoff)"),
        "analysis adapter must be unique per experiment cutoff"
    );
    assert!(
        !source.contains("update onboarding.experiment_analysis_snapshots"),
        "analysis adapter must not UPDATE stored snapshots"
    );
    assert!(
        !source.contains("language_profile."),
        "onboarding analysis adapter must not read private language_profile tables"
    );
    assert!(
        source.contains("compact_winner")
            && source.contains("inconclusive")
            && source.contains("safety_stopped"),
        "analysis adapter must persist the closed decision set"
    );
    Ok(())
}

#[test]
fn analysis_snapshot_repository_rejects_invalid_counts_and_guardrails() {
    assert_eq!(
        GuardrailCounts::new(0, 0, 0, -1, 0, 0, 0),
        Err(AnalysisSnapshotRepositoryError::InvalidInput)
    );
    let cutoff = ServerInstant::from_unix_micros(1_000_000);
    let invalid = PersistAnalysisSnapshot::new(
        cutoff,
        digest(0x11),
        empty_watermark().expect("watermark"),
        "outcome-window-24h-v1",
        "newcombe-wilson-95-v1",
        10,
        11,
        10,
        1,
        empty_guardrails().expect("guardrails"),
        "0.1",
        "0.0",
        "0.2",
        AnalysisDecision::Inconclusive,
        "insufficient_sample",
    );
    assert_eq!(invalid, Err(AnalysisSnapshotRepositoryError::InvalidInput));
}

#[tokio::test]
async fn analysis_snapshot_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_missing").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxAnalysisSnapshotRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_snapshot(ServerInstant::from_unix_micros(now_micros()))
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn analysis_snapshot_repository_inserts_and_loads_snapshot() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_insert").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let cutoff = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxAnalysisSnapshotRepository::new(pool);
    let outcome = repository
        .persist(persist_command(
            cutoff,
            AnalysisDecision::CompactWinner,
            "compact_uplift",
            0x21,
        )?)
        .await?;
    assert!(matches!(
        outcome,
        PersistAnalysisSnapshotOutcome::Inserted(_)
    ));
    let stored = outcome.stored_snapshot();
    assert_eq!(stored.analysis_cutoff(), cutoff);
    assert_eq!(stored.decision(), AnalysisDecision::CompactWinner);
    assert_eq!(stored.decision_reason().as_str(), "compact_uplift");
    assert_eq!(stored.guided_exposures(), 120);
    assert_eq!(stored.compact_completions(), 80);
    assert_eq!(stored.configuration_digest(), digest(0x21));
    assert_eq!(stored.input_watermark().eligible_count(), 0);
    assert!(stored.expires_at().as_unix_micros() > stored.created_at().as_unix_micros());
    let retention_micros =
        stored.expires_at().as_unix_micros() - stored.created_at().as_unix_micros();
    assert_eq!(retention_micros, 90 * 24 * 60 * 60 * 1_000_000);

    let loaded = repository
        .load_language_profile_onboarding_snapshot(cutoff)
        .await?
        .expect("stored snapshot");
    assert_eq!(loaded.analysis_snapshot_id(), stored.analysis_snapshot_id());
    assert_eq!(loaded.decision(), stored.decision());
    assert_eq!(
        loaded.effect_point().as_str(),
        stored.effect_point().as_str()
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn analysis_snapshot_repository_cutoff_retry_returns_existing_without_overwrite() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_retry").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let cutoff = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxAnalysisSnapshotRepository::new(pool.clone());
    let first = repository
        .persist(persist_command(
            cutoff,
            AnalysisDecision::Inconclusive,
            "insufficient_sample",
            0x31,
        )?)
        .await?;
    assert!(matches!(first, PersistAnalysisSnapshotOutcome::Inserted(_)));
    let original_id = first.stored_snapshot().analysis_snapshot_id();
    let original_created = first.stored_snapshot().created_at();

    let retry = repository
        .persist(persist_command(
            cutoff,
            AnalysisDecision::SafetyStopped,
            "protection_regression",
            0x32,
        )?)
        .await?;
    assert!(matches!(
        retry,
        PersistAnalysisSnapshotOutcome::AlreadyPresent(_)
    ));
    assert_eq!(retry.stored_snapshot().analysis_snapshot_id(), original_id);
    assert_eq!(
        retry.stored_snapshot().decision(),
        AnalysisDecision::Inconclusive
    );
    assert_eq!(retry.stored_snapshot().created_at(), original_created);
    assert_eq!(retry.stored_snapshot().configuration_digest(), digest(0x31));

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.experiment_analysis_snapshots
          WHERE experiment_id = $1
            AND experiment_version = $2
            AND analysis_cutoff = TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond'",
    )
    .bind(application::ports::LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(application::ports::LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(cutoff.as_unix_micros())
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn analysis_snapshot_repository_distinct_cutoffs_remain_independent() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_cutoffs").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let first_cutoff = ServerInstant::from_unix_micros(now_micros());
    let second_cutoff = ServerInstant::from_unix_micros(first_cutoff.as_unix_micros() + 1_000);
    let repository = SqlxAnalysisSnapshotRepository::new(pool.clone());
    let first = repository
        .persist(persist_command(
            first_cutoff,
            AnalysisDecision::Inconclusive,
            "insufficient_sample",
            0x41,
        )?)
        .await?;
    let second = repository
        .persist(persist_command(
            second_cutoff,
            AnalysisDecision::CompactWinner,
            "compact_uplift",
            0x42,
        )?)
        .await?;
    assert!(matches!(first, PersistAnalysisSnapshotOutcome::Inserted(_)));
    assert!(matches!(
        second,
        PersistAnalysisSnapshotOutcome::Inserted(_)
    ));
    assert_ne!(
        first.stored_snapshot().analysis_snapshot_id(),
        second.stored_snapshot().analysis_snapshot_id()
    );

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.experiment_analysis_snapshots")
            .fetch_one(&pool)
            .await?;
    assert_eq!(count, 2);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn analysis_snapshot_repository_persists_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_role").await?;
    migrate(&db).await?;
    let runtime = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_analysis_snapshots',
            'INSERT')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_analysis_snapshots',
            'UPDATE')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE analysis snapshots"
    );

    let cutoff = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxAnalysisSnapshotRepository::new(runtime);
    let outcome = repository
        .persist(persist_command(
            cutoff,
            AnalysisDecision::SafetyStopped,
            "protection_regression",
            0x51,
        )?)
        .await?;
    assert!(matches!(
        outcome,
        PersistAnalysisSnapshotOutcome::Inserted(_)
    ));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn analysis_snapshot_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("analysis_errors").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.experiment_analysis_snapshots CASCADE")
        .execute(&pool)
        .await
        .context("drop analysis-snapshot table to force unavailable")?;
    let repository = SqlxAnalysisSnapshotRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_snapshot(ServerInstant::from_unix_micros(now_micros()))
        .await;
    assert_eq!(loaded, Err(AnalysisSnapshotRepositoryError::Unavailable));
    assert_redacted_error(AnalysisSnapshotRepositoryError::Unavailable);
    assert_redacted_error(AnalysisSnapshotRepositoryError::CorruptStoredState);
    assert_redacted_error(AnalysisSnapshotRepositoryError::Conflict);
    assert_redacted_error(AnalysisSnapshotRepositoryError::InvalidInput);

    db.cleanup().await?;
    Ok(())
}
