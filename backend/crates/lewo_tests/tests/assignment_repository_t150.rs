//! T150 SQLx sticky-assignment repository regressions.
//!
//! Production module registration remains T151. Including the exact source file here
//! compiles and exercises T150 without registering neighboring onboarding adapters.

use std::path::Path;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ports::{
    AssignmentRuleVersion, EligibilityPolicyVersion, ExperimentAssignmentBucket,
    ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
    ExperimentAssignmentVariant, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
    PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
};
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv, synthetic_owner};

mod application {
    pub(crate) mod ports {
        pub(crate) mod assignment_repository {
            pub(crate) use onboarding::application::ports::assignment_repository::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/assignment_repository.rs"]
mod assignment_repository;

use assignment_repository::{
    INSERT_LANGUAGE_PROFILE_ONBOARDING_ASSIGNMENT_WHILE_ACTIVE, SqlxExperimentAssignmentRepository,
};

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

fn persist_command(
    product_user_id: ProductUserId,
    variant: ExperimentAssignmentVariant,
    bucket: i32,
) -> PersistExperimentAssignment {
    PersistExperimentAssignment::new(
        product_user_id,
        LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion,
        variant,
        ExperimentAssignmentBucket::try_from_stored(bucket).expect("reviewed bucket"),
        AssignmentRuleVersion::try_from_stored("layout-v1").expect("reviewed rule version"),
        EligibilityPolicyVersion::try_from_stored("adult-confirmed-v1")
            .expect("reviewed eligibility version"),
    )
}

async fn activate_layout_experiment(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'active',
                started_at = now(),
                updated_at = now()
          WHERE experiment_id = $1
            AND experiment_version = $2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .execute(pool)
    .await
    .context("activate layout experiment")?;
    Ok(())
}

async fn stop_layout_experiment(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'stopped',
                started_at = COALESCE(started_at, now()),
                stopped_at = now(),
                stop_reason = 'protection_regression',
                updated_at = now()
          WHERE experiment_id = $1
            AND experiment_version = $2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .execute(pool)
    .await
    .context("stop layout experiment")?;
    Ok(())
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/assignment_repository.rs"),
    )?)
}

fn active_lock_migration_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../migrations/onboarding/3006_experiment_assignment_active_lock.sql"),
    )?)
}

fn is_lock_timeout(error: &sqlx::Error) -> bool {
    matches!(
        error,
        sqlx::Error::Database(database) if database.code().as_deref() == Some("55P03")
    )
}

fn assert_redacted_error(error: ExperimentAssignmentRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

#[test]
fn assignment_repository_source_stays_sticky_and_separate_from_feature_and_hashing() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.experiment_assignments"),
        "assignment adapter must query the owning assignment table"
    );
    assert!(
        source.contains("onboarding.experiment_configurations"),
        "assignment adapter must observe experiment lifecycle in the persist transaction"
    );
    assert!(
        source.contains("status = 'active'"),
        "assignment adapter must insert only while the experiment is active"
    );
    assert!(
        source.contains("on conflict (product_user_id, experiment_id, experiment_version)"),
        "assignment adapter must use the sticky unique key"
    );
    assert!(
        source.contains("do nothing"),
        "assignment adapter must not overwrite on sticky conflict"
    );
    assert!(
        !source.contains("update "),
        "assignment adapter must never UPDATE a stored assignment"
    );
    assert!(
        !source.contains("sha-256") && !source.contains("sha256") && !source.contains("digest"),
        "assignment adapter must not compute the SHA-256 assignment rule"
    );
    assert!(
        !source.contains("onboarding_feature_configurations"),
        "assignment adapter must not read onboarding_feature_configurations"
    );
    assert!(
        !source.contains("language-profile-onboarding-enabled"),
        "assignment adapter must not name the feature key"
    );
    assert!(
        source.contains("language-profile-onboarding-layout"),
        "assignment adapter must name the reviewed experiment id"
    );
    Ok(())
}

#[tokio::test]
async fn assignment_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_missing")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool);

    let loaded = repository
        .load_language_profile_onboarding_assignment(synthetic_owner(1))
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_inserts_and_loads_sticky_version_one_assignment() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_insert")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    activate_layout_experiment(&pool).await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool.clone());
    let owner = synthetic_owner(2);

    let outcome = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Compact,
            4321,
        ))
        .await?;
    assert!(outcome.inserted());
    let stored = outcome.assignment().expect("inserted assignment").clone();
    assert_eq!(
        stored.experiment_id.as_str(),
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
    );
    assert_eq!(
        stored.experiment_version.as_i32(),
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
    );
    assert_eq!(stored.variant, ExperimentAssignmentVariant::Compact);
    assert_eq!(stored.bucket.as_i32(), 4321);
    assert_eq!(stored.assignment_rule_version.as_str(), "layout-v1");
    assert_eq!(
        stored.eligibility_policy_version.as_str(),
        "adult-confirmed-v1"
    );
    assert_eq!(stored.product_user_id, owner);
    assert!(stored.assigned_at.as_unix_micros() > 0);
    assert_ne!(stored.assignment_id.as_bytes(), [0_u8; 16]);

    let loaded = repository
        .load_language_profile_onboarding_assignment(owner)
        .await?
        .expect("persisted assignment");
    assert_eq!(loaded, stored.clone());

    let other = repository
        .load_language_profile_onboarding_assignment(synthetic_owner(3))
        .await?;
    assert_eq!(other, None);

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM onboarding.experiment_assignments
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_conflict_returns_existing_row_without_overwrite() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_sticky")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    activate_layout_experiment(&pool).await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool.clone());
    let owner = synthetic_owner(4);

    let first = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Guided,
            10,
        ))
        .await?;
    let original = first.assignment().expect("first assignment");
    let original_id = original.assignment_id;
    let original_assigned_at = original.assigned_at;

    let second = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Compact,
            9999,
        ))
        .await?;
    assert!(!second.inserted());
    match second {
        PersistExperimentAssignmentOutcome::AlreadyPresent(existing) => {
            assert_eq!(existing.assignment_id, original_id);
            assert_eq!(existing.variant, ExperimentAssignmentVariant::Guided);
            assert_eq!(existing.bucket.as_i32(), 10);
            assert_eq!(existing.assigned_at, original_assigned_at);
        }
        PersistExperimentAssignmentOutcome::Inserted(_) => {
            panic!("sticky persist must not insert a second version-1 row")
        }
        PersistExperimentAssignmentOutcome::ExperimentInactive => {
            panic!("active experiment must allow sticky reuse")
        }
    }

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM onboarding.experiment_assignments
          WHERE product_user_id = $1::uuid
            AND experiment_id = $2
            AND experiment_version = $3",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_load_ignores_other_experiment_versions() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_version")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let owner = synthetic_owner(5);
    sqlx::query(
        "INSERT INTO onboarding.experiment_configurations(
            experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
            assignment_rule_version, outcome_window, review_window, updated_at)
         VALUES ($1, 2, 'draft', 5000, 5000, 'layout-v1', INTERVAL '24 hours',
                 INTERVAL '90 days', now())",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .execute(&pool)
    .await
    .context("insert version-2 experiment configuration")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_assignments(
            assignment_id, product_user_id, experiment_id, experiment_version, variant,
            bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
         VALUES (
            pg_catalog.gen_random_uuid(), $1::uuid, $2, 2, 'compact', 1, 'layout-v1',
            'adult-confirmed-v1', now())",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .execute(&pool)
    .await
    .context("insert version-2 assignment")?;

    let repository = SqlxExperimentAssignmentRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_assignment(owner)
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_persists_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_role")
        .await?;
    migrate(&db).await?;
    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime_pool)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_select: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_assignments',
            'SELECT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(can_select);
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_assignments',
            'INSERT')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.experiment_assignments',
            'UPDATE')",
    )
    .fetch_one(&runtime_pool)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE sticky assignments"
    );

    let admin = db.connect_pool().await?;
    activate_layout_experiment(&admin).await?;
    let repository = SqlxExperimentAssignmentRepository::new(runtime_pool.clone());
    let owner = synthetic_owner(6);
    let outcome = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Guided,
            0,
        ))
        .await
        .with_context(|| "persist under lewo_onboarding")?;
    assert!(outcome.inserted());
    let loaded = repository
        .load_language_profile_onboarding_assignment(owner)
        .await?
        .expect("assignment visible to runtime role");
    assert_eq!(loaded.variant, ExperimentAssignmentVariant::Guided);

    let update = sqlx::query("UPDATE onboarding.experiment_assignments SET bucket = 1")
        .execute(&runtime_pool)
        .await;
    assert!(update.is_err(), "runtime role must not UPDATE assignments");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_errors")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.experiment_assignments CASCADE")
        .execute(&pool)
        .await
        .context("drop assignment table to force unavailable")?;
    let repository = SqlxExperimentAssignmentRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_assignment(synthetic_owner(7))
        .await;
    assert_eq!(
        loaded,
        Err(ExperimentAssignmentRepositoryError::Unavailable)
    );
    assert_redacted_error(ExperimentAssignmentRepositoryError::Unavailable);
    assert_redacted_error(ExperimentAssignmentRepositoryError::CorruptStoredState);
    assert_redacted_error(ExperimentAssignmentRepositoryError::Conflict);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_does_not_read_feature_enablement() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_feature")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DELETE FROM onboarding.onboarding_feature_configurations WHERE feature_key = $1")
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .execute(&pool)
        .await?;
    activate_layout_experiment(&pool).await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool);
    let owner = synthetic_owner(8);
    let outcome = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Guided,
            100,
        ))
        .await?;
    assert!(outcome.inserted());
    let loaded = repository
        .load_language_profile_onboarding_assignment(owner)
        .await?
        .expect("assignment independent of feature row");
    assert_eq!(loaded.variant, ExperimentAssignmentVariant::Guided);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_refuses_persist_when_experiment_is_draft() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_draft")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool.clone());
    let owner = synthetic_owner(9);

    let outcome = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Compact,
            1,
        ))
        .await?;
    assert_eq!(
        outcome,
        PersistExperimentAssignmentOutcome::ExperimentInactive
    );
    assert!(outcome.assignment().is_none());
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM onboarding.experiment_assignments
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 0);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn assignment_repository_refuses_persist_and_reuse_when_experiment_is_stopped() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_stopped")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    activate_layout_experiment(&pool).await?;
    let repository = SqlxExperimentAssignmentRepository::new(pool.clone());
    let owner = synthetic_owner(10);

    let inserted = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Guided,
            2,
        ))
        .await?;
    assert!(inserted.inserted());
    stop_layout_experiment(&pool).await?;

    let refused = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            owner,
            ExperimentAssignmentVariant::Compact,
            3,
        ))
        .await?;
    assert_eq!(
        refused,
        PersistExperimentAssignmentOutcome::ExperimentInactive
    );
    let loaded = repository
        .load_language_profile_onboarding_assignment(owner)
        .await?
        .expect("sticky row remains dormant");
    assert_eq!(loaded.variant, ExperimentAssignmentVariant::Guided);
    assert_eq!(loaded.bucket.as_i32(), 2);

    let other = synthetic_owner(11);
    let new_row = repository
        .persist_language_profile_onboarding_assignment(persist_command(
            other,
            ExperimentAssignmentVariant::Compact,
            4,
        ))
        .await?;
    assert_eq!(
        new_row,
        PersistExperimentAssignmentOutcome::ExperimentInactive
    );
    let missing = repository
        .load_language_profile_onboarding_assignment(other)
        .await?;
    assert_eq!(missing, None);

    db.cleanup().await?;
    Ok(())
}

#[test]
fn assignment_repository_active_lock_migration_serializes_with_share_lock() -> Result<()> {
    let source = active_lock_migration_source()?.to_ascii_lowercase();
    assert!(
        source.contains("security definer"),
        "active-lock trigger must run as table owner so the runtime role needs no configuration write privilege"
    );
    assert!(
        source.contains("for share"),
        "active-lock trigger must take a share row lock on experiment configuration"
    );
    assert!(
        source.contains("before insert"),
        "active-lock trigger must run before assignment insert commits"
    );
    assert!(
        source.contains("onboarding.experiment_configurations"),
        "active-lock trigger must lock the configuration row"
    );
    Ok(())
}

#[tokio::test]
async fn assignment_repository_concurrent_stop_cannot_commit_before_assignment_from_observed_active()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_assignment_stop_race")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    activate_layout_experiment(&admin).await?;
    let runtime_pool = onboarding_runtime_role_pool(&db).await?;
    let owner = synthetic_owner(12);
    let command = persist_command(owner, ExperimentAssignmentVariant::Compact, 77);

    let mut assignment_tx = runtime_pool.begin().await?;
    let inserted = sqlx::query(INSERT_LANGUAGE_PROFILE_ONBOARDING_ASSIGNMENT_WHILE_ACTIVE)
        .bind(uuid_text(owner.as_bytes()))
        .bind(command.experiment_id.as_str())
        .bind(command.experiment_version.as_i32())
        .bind(command.variant.as_str())
        .bind(command.bucket.as_i32())
        .bind(command.assignment_rule_version.as_str())
        .bind(command.eligibility_policy_version.as_str())
        .fetch_optional(&mut *assignment_tx)
        .await
        .context("insert assignment from observed Active configuration")?;
    assert!(
        inserted.is_some(),
        "persist SQL must insert while the experiment is still Active"
    );

    let mut stop_conn = admin.acquire().await?;
    sqlx::query("SET lock_timeout = '250ms'")
        .execute(&mut *stop_conn)
        .await
        .context("set lock_timeout for concurrent stop")?;
    let blocked_stop = sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'stopped',
                started_at = COALESCE(started_at, now()),
                stopped_at = now(),
                stop_reason = 'protection_regression',
                updated_at = now()
          WHERE experiment_id = $1
            AND experiment_version = $2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .execute(&mut *stop_conn)
    .await;
    let blocked_error = blocked_stop.expect_err(
        "concurrent stop must not commit while assignment holds the Active configuration lock",
    );
    assert!(
        is_lock_timeout(&blocked_error),
        "concurrent stop must wait on the assignment share lock, got {blocked_error:?}"
    );
    sqlx::query("SET lock_timeout = '0'")
        .execute(&mut *stop_conn)
        .await
        .context("reset lock_timeout")?;
    drop(stop_conn);

    assignment_tx
        .commit()
        .await
        .context("commit assignment created from observed Active")?;

    stop_layout_experiment(&admin).await?;

    let status: String = sqlx::query_scalar(
        "SELECT status
           FROM onboarding.experiment_configurations
          WHERE experiment_id = $1
            AND experiment_version = $2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_one(&admin)
    .await?;
    assert_eq!(status, "stopped");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM onboarding.experiment_assignments
          WHERE product_user_id = $1::uuid
            AND experiment_id = $2
            AND experiment_version = $3",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_one(&admin)
    .await?;
    assert_eq!(
        count, 1,
        "assignment created from observed Active must commit before the waiting stop"
    );
    let ordering: bool = sqlx::query_scalar(
        "SELECT a.assigned_at <= c.stopped_at
           FROM onboarding.experiment_assignments a
           JOIN onboarding.experiment_configurations c
             ON c.experiment_id = a.experiment_id
            AND c.experiment_version = a.experiment_version
          WHERE a.product_user_id = $1::uuid
            AND a.experiment_id = $2
            AND a.experiment_version = $3",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_one(&admin)
    .await?;
    assert!(
        ordering,
        "assignment created from observed Active must not commit after stop"
    );

    db.cleanup().await?;
    Ok(())
}
