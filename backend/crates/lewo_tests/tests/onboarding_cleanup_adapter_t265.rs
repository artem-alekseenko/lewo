//! T265 onboarding time-based retention adapter privilege regressions.
//!
//! Crate `infrastructure/repositories/mod.rs` `pub use` remains T266. This test
//! compiles the exact T265 source via `#[path]` without registering the adapter.
//! Bounded deletes must execute under `lewo_onboarding` without UPDATE locks.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ports::{
    OnboardingRetentionRepository, OnboardingRetentionRepositoryError,
};
use shared_kernel::{AccountBindingId, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) mod retention_repository {
            pub(crate) use onboarding::application::ports::retention_repository::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/retention_repository.rs"]
#[allow(dead_code)] // SQL constants are exercised through the port methods.
mod sqlx_adapter;

use sqlx_adapter::SqlxOnboardingRetentionRepository;

const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
const EXPIRED: &str = "2000-01-01T00:00:00Z";
const EXPIRED_PLUS: &str = "2000-01-02T00:00:00Z";

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn now_cutoff() -> ServerInstant {
    let micros = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_micros(),
    )
    .expect("current epoch micros fit i64");
    ServerInstant::from_unix_micros(micros)
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn runtime_role_pool(db: &IsolatedDatabase) -> Result<PgPool> {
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

async fn table_update_granted(pool: &PgPool, qualified_table: &str) -> Result<bool> {
    let granted: bool = sqlx::query_scalar("SELECT has_table_privilege($1, 'UPDATE')")
        .bind(qualified_table)
        .fetch_one(pool)
        .await?;
    Ok(granted)
}

async fn skip_locked_select_fails(pool: &PgPool, sql: &'static str) -> Result<bool> {
    Ok(sqlx::query(sql).execute(pool).await.is_err())
}

async fn count_table(pool: &PgPool, sql: &'static str) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql).fetch_one(pool).await?;
    Ok(count)
}

async fn activate_layout_experiment(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'active',
                started_at = now(),
                updated_at = now()
          WHERE experiment_id = $1
            AND experiment_version = 1",
    )
    .bind(EXPERIMENT_ID)
    .execute(pool)
    .await
    .context("activate layout experiment")?;
    Ok(())
}

async fn seed_expired_rows(pool: &PgPool) -> Result<()> {
    let owner = uuid_text(&uuid_bytes(0x11));
    let session = uuid_text(&uuid_bytes(0x21));
    let correlation = uuid_text(&uuid_bytes(0x22));
    let document = uuid_text(&uuid_bytes(0x23));
    let operation = uuid_text(&uuid_bytes(0x24));
    let assignment = uuid_text(&uuid_bytes(0x25));
    let event = uuid_text(&uuid_bytes(0x26));
    let fact = uuid_text(&uuid_bytes(0x27));
    let exposure = uuid_text(&uuid_bytes(0x28));
    let completion = uuid_text(&uuid_bytes(0x29));
    let completion_event = uuid_text(&uuid_bytes(0x2a));
    let snapshot = uuid_text(&uuid_bytes(0x2b));
    let audit = uuid_text(&uuid_bytes(0x2c));
    let timing_anchor = uuid_text(&uuid_bytes(0x2d));
    let issued_binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x31))
        .expect("synthetic binding");

    sqlx::query(
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status,
            created_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'open', $4::timestamptz, $5::timestamptz)",
    )
    .bind(&session)
    .bind(&owner)
    .bind(&correlation)
    .bind(EXPIRED)
    .bind(EXPIRED_PLUS)
    .execute(pool)
    .await
    .context("seed expired session")?;

    let assignment_inserted = sqlx::query(
        "INSERT INTO onboarding.experiment_assignments(
            assignment_id, product_user_id, experiment_id, experiment_version, variant,
            bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
         VALUES ($1::uuid, $2::uuid, $3, 1, 'guided', 1, 'v1', 'v1', $4::timestamptz)",
    )
    .bind(&assignment)
    .bind(&owner)
    .bind(EXPERIMENT_ID)
    .bind(EXPIRED)
    .execute(pool)
    .await
    .context("seed expired assignment")?;
    anyhow::ensure!(
        assignment_inserted.rows_affected() == 1,
        "assignment insert must persist an Active-experiment row"
    );

    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
            schema_version, document_version, catalogue_version, presentation_locale, direction,
            required_component_manifest, document_digest, assignment_id, experiment_version,
            variant, created_at, issued_at, expires_at,
            timing_anchor_id, timing_anchor_key_id, timing_anchor_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 decode(repeat('11', 32), 'hex'), 'v1', 'issued',
                 '1', 1, 1, 'en', 'ltr', '{}'::jsonb, decode(repeat('22', 32), 'hex'),
                 $7::uuid, 1, 'guided', $8::timestamptz, $8::timestamptz, $9::timestamptz,
                 $10::uuid, 'k1', $8::timestamptz)",
    )
    .bind(&document)
    .bind(&session)
    .bind(&owner)
    .bind(&operation)
    .bind(&correlation)
    .bind(issued_binding.to_canonical_uuid_text())
    .bind(&assignment)
    .bind(EXPIRED)
    .bind(EXPIRED_PLUS)
    .bind(&timing_anchor)
    .execute(pool)
    .await
    .context("seed expired document")?;

    let mut counted = pool.begin().await.context("begin counted-exposure seed")?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_event_ingestions(
             event_id, product_user_id, onboarding_session_id, document_id, event_type,
             schema_version, correlation_id, platform, application_version,
             canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
             occurred_at, received_at, assignment_id, experiment_id, experiment_version,
             ingestion_result, canonical_exposure_at, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'experiment_variant_rendered',
                 1, $5::uuid, 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                 $6::timestamptz, $6::timestamptz, $7::uuid, $8, 1,
                 'counted', $6::timestamptz, $6::timestamptz)",
    )
    .bind(&event)
    .bind(&owner)
    .bind(&session)
    .bind(&document)
    .bind(&correlation)
    .bind(EXPIRED)
    .bind(&assignment)
    .bind(EXPERIMENT_ID)
    .execute(&mut *counted)
    .await
    .context("seed expired counted event")?;
    sqlx::query(
        "INSERT INTO onboarding.counted_exposures(
             counted_exposure_id, product_user_id, experiment_id, experiment_version,
             assignment_id, event_id, onboarding_session_id, document_id, variant,
             canonical_exposure_at, received_at, timing_mode, timing_rule_version)
         VALUES ($1::uuid, $2::uuid, $3, 1,
                 $4::uuid, $5::uuid, $6::uuid, $7::uuid, 'guided',
                 $8::timestamptz, $8::timestamptz, 'online_received', 'v1')",
    )
    .bind(&exposure)
    .bind(&owner)
    .bind(EXPERIMENT_ID)
    .bind(&assignment)
    .bind(&event)
    .bind(&session)
    .bind(&document)
    .bind(EXPIRED)
    .execute(&mut *counted)
    .await
    .context("seed expired counted exposure")?;
    counted
        .commit()
        .await
        .context("commit counted-exposure seed")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_product_facts(
            fact_id, fact_type, natural_key_digest, product_user_id, event_id,
            onboarding_session_id, document_id, occurred_at, received_at)
         VALUES ($1::uuid, 'validation', decode(repeat('a1', 32), 'hex'), $2::uuid, $3::uuid,
                 $4::uuid, $5::uuid, $6::timestamptz, $6::timestamptz)",
    )
    .bind(&fact)
    .bind(&owner)
    .bind(&event)
    .bind(&session)
    .bind(&document)
    .bind(EXPIRED)
    .execute(pool)
    .await
    .context("seed expired product fact")?;

    sqlx::query(
        "INSERT INTO onboarding.profile_completion_projections(
            language_set_id, source_event_id, product_user_id, operation_id,
            onboarding_session_id, document_id, accepted_at, consumed_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 $7::timestamptz, $7::timestamptz)",
    )
    .bind(&completion)
    .bind(&completion_event)
    .bind(&owner)
    .bind(&operation)
    .bind(&session)
    .bind(&document)
    .bind(EXPIRED)
    .execute(pool)
    .await
    .context("seed expired completion")?;

    sqlx::query(
        "INSERT INTO onboarding.experiment_analysis_snapshots(
            analysis_snapshot_id, experiment_id, experiment_version, analysis_cutoff,
            configuration_digest, input_watermark, outcome_rule_version,
            interval_algorithm_version, guided_exposures, guided_completions,
            compact_exposures, compact_completions, guardrail_counts,
            effect_point, effect_lower, effect_upper, decision, decision_reason,
            created_at, expires_at)
         VALUES ($1::uuid, $2, 1, $3::timestamptz,
                 decode(repeat('33', 32), 'hex'), '{}'::jsonb, 'outcome-v1',
                 'interval-v1', 0, 0, 0, 0, '{}'::jsonb,
                 0, 0, 0, 'inconclusive', 'expired-fixture',
                 $3::timestamptz, $4::timestamptz)",
    )
    .bind(&snapshot)
    .bind(EXPERIMENT_ID)
    .bind(EXPIRED)
    .bind(EXPIRED_PLUS)
    .execute(pool)
    .await
    .context("seed expired analysis snapshot")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            rule_version, details)
         VALUES ($1::uuid, $2::timestamptz, 'data_retention', 'completed', 'expired_fact',
                 $3::uuid, 'onboarding-audit-v1', '{}'::jsonb)",
    )
    .bind(&audit)
    .bind(EXPIRED)
    .bind(&owner)
    .execute(pool)
    .await
    .context("seed expired audit")?;
    Ok(())
}

#[tokio::test]
async fn retention_repository_postgres_executes_each_query_under_lewo_onboarding() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_cleanup_t265")
        .await?;
    migrate(&db).await?;
    let runtime = runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");

    for (table, skip_locked) in [
        (
            "onboarding.counted_exposures",
            "SELECT 1 FROM onboarding.counted_exposures LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
        (
            "onboarding.onboarding_product_facts",
            "SELECT 1 FROM onboarding.onboarding_product_facts LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
        (
            "onboarding.onboarding_event_ingestions",
            "SELECT 1 FROM onboarding.onboarding_event_ingestions LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
        (
            "onboarding.profile_completion_projections",
            "SELECT 1 FROM onboarding.profile_completion_projections LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
        (
            "onboarding.experiment_assignments",
            "SELECT 1 FROM onboarding.experiment_assignments LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
        (
            "onboarding.experiment_analysis_snapshots",
            "SELECT 1 FROM onboarding.experiment_analysis_snapshots LIMIT 1 FOR UPDATE SKIP LOCKED",
        ),
    ] {
        anyhow::ensure!(
            !table_update_granted(&runtime, table).await?,
            "{table} must remain non-updatable for lewo_onboarding"
        );
        anyhow::ensure!(
            skip_locked_select_fails(&runtime, skip_locked).await?,
            "{table} row update lock must fail without UPDATE privilege"
        );
    }

    let repository = SqlxOnboardingRetentionRepository::new(runtime.clone());
    let cutoff = now_cutoff();
    let empty_calls = [
        repository
            .delete_expired_counted_exposures(cutoff, 8)
            .await?,
        repository.delete_expired_product_facts(cutoff, 8).await?,
        repository
            .delete_expired_event_ingestions(cutoff, 8)
            .await?,
        repository
            .delete_expired_completion_projections(cutoff, 8)
            .await?,
        repository
            .delete_expired_screen_document_resolutions(cutoff, 8)
            .await?,
        repository.delete_expired_assignments(cutoff, 8).await?,
        repository.delete_expired_sessions(cutoff, 8).await?,
        repository
            .delete_expired_analysis_snapshots(cutoff, 8)
            .await?,
        repository.delete_expired_audit_records(cutoff, 8).await?,
    ];
    for outcome in empty_calls {
        assert!(outcome.is_empty());
        assert_eq!(outcome.deleted_count(), 0);
    }

    let admin = db.connect_pool().await?;
    activate_layout_experiment(&admin).await?;
    seed_expired_rows(&runtime).await?;

    let exposures = repository
        .delete_expired_counted_exposures(cutoff, 8)
        .await
        .context("delete expired counted exposures")?;
    let facts = repository
        .delete_expired_product_facts(cutoff, 8)
        .await
        .context("delete expired product facts")?;
    let events = repository
        .delete_expired_event_ingestions(cutoff, 8)
        .await
        .context("delete expired event ingestions")?;
    let completions = repository
        .delete_expired_completion_projections(cutoff, 8)
        .await
        .context("delete expired completion projections")?;
    let documents = repository
        .delete_expired_screen_document_resolutions(cutoff, 8)
        .await
        .context("delete expired screen documents")?;
    let assignments = repository
        .delete_expired_assignments(cutoff, 8)
        .await
        .context("delete expired assignments")?;
    let sessions = repository
        .delete_expired_sessions(cutoff, 8)
        .await
        .context("delete expired sessions")?;
    let snapshots = repository
        .delete_expired_analysis_snapshots(cutoff, 8)
        .await
        .context("delete expired analysis snapshots")?;
    let audits = repository
        .delete_expired_audit_records(cutoff, 8)
        .await
        .context("delete expired audit records")?;

    assert_eq!(exposures.deleted_count(), 1);
    assert_eq!(facts.deleted_count(), 1);
    assert_eq!(events.deleted_count(), 1);
    assert_eq!(completions.deleted_count(), 1);
    assert_eq!(documents.deleted_count(), 1);
    assert_eq!(assignments.deleted_count(), 1);
    assert_eq!(sessions.deleted_count(), 1);
    assert_eq!(snapshots.deleted_count(), 1);
    assert_eq!(audits.deleted_count(), 1);

    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.counted_exposures"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.profile_completion_projections"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_assignments"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_analysis_snapshots"
        )
        .await?,
        0
    );
    assert_eq!(
        count_table(
            &runtime,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records"
        )
        .await?,
        0
    );

    let invalid = repository.delete_expired_counted_exposures(cutoff, 0).await;
    assert_eq!(
        invalid,
        Err(OnboardingRetentionRepositoryError::InvalidBatchLimit)
    );

    db.cleanup().await?;
    Ok(())
}
