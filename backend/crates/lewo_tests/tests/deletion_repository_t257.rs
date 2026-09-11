//! T257 language-profile deletion-repository PostgreSQL regressions.
//!
//! Production public composition registration remains T262. This test compiles the
//! exact T257 source without exposing neighboring export/deletion adapters.

use std::time::Duration;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::deletion_contribution::{
    DeletionCleanupOutcome, LanguageProfileDeletionRepository,
};
use language_profile::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditCorrelationId, ProfileAuditDetail,
    ProfileAuditDetailValue, ProfileAuditLabel, ProfileAuditOperationId, ProfileAuditVersion,
};
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod authorize_profile_operation {
        pub(crate) use language_profile::application::authorize_profile_operation::ProfileOperationId;
    }
    pub(crate) mod compact_operations {
        pub(crate) use language_profile::application::compact_operations::OperationTombstoneContribution;
    }
    pub(crate) mod deletion_contribution {
        pub(crate) use language_profile::application::deletion_contribution::{
            DeletionCleanupOutcome, LanguageProfileDeletionCleanup,
            LanguageProfileDeletionRepository, LanguageProfileDeletionRepositoryError,
        };
    }
    pub(crate) mod ports {
        pub(crate) mod profile_audit {
            pub(crate) use language_profile::application::ports::profile_audit::*;
        }
    }
}

#[path = "../../language_profile/src/infrastructure/repositories/deletion_repository.rs"]
#[allow(dead_code)] // SQL constants and classifiers are exercised through cleanup_and_deidentify.
mod deletion_repository;
#[path = "../../language_profile/src/infrastructure/repositories/profile_audit_repository.rs"]
#[allow(dead_code)] // SQL constants are exercised through ProfileAudit::append.
mod profile_audit_repository;

use deletion_repository::SqlxLanguageProfileDeletionRepository;
use profile_audit_repository::SqlxProfileAuditRepository;

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let encoded = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &encoded[0..8],
        &encoded[8..12],
        &encoded[12..16],
        &encoded[16..20],
        &encoded[20..32]
    )
}

fn owner_id() -> ProductUserId {
    ProductUserId::from_bytes(uuid_bytes(0x11))
}

fn other_id() -> ProductUserId {
    ProductUserId::from_bytes(uuid_bytes(0x99))
}

fn unknown_id() -> ProductUserId {
    ProductUserId::from_bytes(uuid_bytes(0x0a))
}

fn binding(seed: u8) -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("synthetic binding")
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn runtime_role_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_language_profile")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect lewo_language_profile runtime-role pool")
}

fn independent_authorization_audit(owner: ProductUserId, seed: u8) -> AppendProfileAuditRecord {
    AppendProfileAuditRecord {
        category: ProfileAuditLabel::new("operation_authorization".to_owned())
            .expect("bounded category"),
        outcome: ProfileAuditLabel::new("created".to_owned()).expect("bounded outcome"),
        reason: ProfileAuditLabel::new("operation_authorized".to_owned()).expect("bounded reason"),
        product_user_id: Some(owner),
        operation_id: Some(ProfileAuditOperationId::from_bytes(uuid_bytes(seed))),
        correlation_id: Some(ProfileAuditCorrelationId::from_bytes(uuid_bytes(
            seed.wrapping_add(3),
        ))),
        rule_version: ProfileAuditVersion::new("profile-audit-v1".to_owned())
            .expect("bounded version"),
        details: vec![ProfileAuditDetail::OperationState(
            ProfileAuditDetailValue::new("authorized".to_owned()).expect("bounded detail"),
        )],
    }
}

async fn wait_for_lock_waiters(pool: &PgPool, minimum: i64) -> Result<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
               FROM pg_catalog.pg_stat_activity
              WHERE datname = pg_catalog.current_database()
                AND wait_event_type = 'Lock'
                AND pid <> pg_backend_pid()",
        )
        .fetch_one(pool)
        .await?;
        if waiting >= minimum {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            anyhow::bail!("timed out waiting for {minimum} lock waiters; saw {waiting}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn seed_owner(
    pool: &PgPool,
    owner: ProductUserId,
    head_binding: AccountBindingId,
    operation_binding: AccountBindingId,
    seed: u8,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO language_profile.language_profiles(
            product_user_id, account_binding_id, active_language_set_id,
            active_version, updated_at)
         VALUES ($1::uuid, $2::uuid, NULL, 0, clock_timestamp())",
    )
    .bind(uuid_text(owner.as_bytes()))
    .bind(head_binding.to_canonical_uuid_text())
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO language_profile.profile_operations(
            operation_id, product_user_id, account_binding_id,
            onboarding_session_id, document_id, correlation_id,
            authorized_at, expires_at, state)
         VALUES (
            $1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
            clock_timestamp(), clock_timestamp() + interval '1 hour', 'authorized')",
    )
    .bind(uuid_text(&uuid_bytes(seed)))
    .bind(uuid_text(owner.as_bytes()))
    .bind(operation_binding.to_canonical_uuid_text())
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(1))))
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(2))))
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(3))))
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO language_profile.operation_nonreuse_tombstones(
            operation_id, product_user_id, expired_at)
         VALUES ($1::uuid, $2::uuid, clock_timestamp())",
    )
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(4))))
    .bind(uuid_text(owner.as_bytes()))
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO language_profile.profile_outbox(
            event_id, event_type, event_version, aggregate_id, product_user_id,
            occurred_at, payload, available_at, attempt_count, processed_at, last_error_code)
         VALUES (
            $1::uuid, 'FirstLanguageSetAcceptedV1', 1, $2::uuid, $3::uuid,
            clock_timestamp(), $4::jsonb, clock_timestamp(), 0, NULL, NULL)",
    )
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(6))))
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(7))))
    .bind(uuid_text(owner.as_bytes()))
    .bind(serde_json::json!({
        "language_set_version": 1,
        "operation_id": uuid_text(&uuid_bytes(seed))
    }))
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO language_profile.profile_audit_records(
            audit_id, occurred_at, category, outcome, reason,
            product_user_id, operation_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'profile_change', 'accepted', 'profile_mutated',
            $2::uuid, $3::uuid, $4::uuid, 'profile-audit-v1',
            $5::jsonb)",
    )
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(5))))
    .bind(uuid_text(owner.as_bytes()))
    .bind(uuid_text(&uuid_bytes(seed)))
    .bind(uuid_text(&uuid_bytes(seed.wrapping_add(3))))
    .bind(serde_json::json!({"mutation_result": "changed"}))
    .execute(pool)
    .await?;
    Ok(())
}

async fn count_owner_heads(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_operations(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_tombstones(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.operation_nonreuse_tombstones
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_outbox(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_outbox
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_audit_links(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

#[tokio::test]
async fn deletion_repository_postgres_clears_head_binding_compacts_operations_and_retains_tombstones()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_deletion_repo")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let other = other_id();
    let owner_head_binding = binding(0x21);
    let owner_operation_binding = binding(0x22);
    let other_head_binding = binding(0x31);
    let other_operation_binding = binding(0x32);
    seed_owner(
        &admin,
        owner,
        owner_head_binding,
        owner_operation_binding,
        0x41,
    )
    .await?;
    seed_owner(
        &admin,
        other,
        other_head_binding,
        other_operation_binding,
        0x61,
    )
    .await?;

    let repository = SqlxLanguageProfileDeletionRepository::new(runtime_role_pool(&db).await?);

    let unknown = repository.cleanup_and_deidentify(unknown_id()).await?;
    assert_eq!(unknown.outcome(), DeletionCleanupOutcome::NotApplicable);
    assert!(unknown.tombstones().is_empty());

    let cleaned = repository.cleanup_and_deidentify(owner).await?;
    assert_eq!(cleaned.outcome(), DeletionCleanupOutcome::Cleaned);
    assert_eq!(cleaned.tombstones().len(), 2);
    assert!(
        cleaned
            .tombstones()
            .iter()
            .all(|tombstone| tombstone.product_user_id() == owner)
    );
    let tombstone_debug = format!("{:?}", cleaned.tombstones());
    assert!(
        !tombstone_debug
            .to_ascii_lowercase()
            .contains("account_binding")
    );
    assert!(!tombstone_debug.contains(&owner_head_binding.to_canonical_uuid_text()));
    assert!(!tombstone_debug.contains(&owner_operation_binding.to_canonical_uuid_text()));

    assert_eq!(count_owner_heads(&admin, owner).await?, 0);
    assert_eq!(count_owner_operations(&admin, owner).await?, 0);
    assert_eq!(count_owner_tombstones(&admin, owner).await?, 2);
    assert_eq!(count_owner_outbox(&admin, owner).await?, 0);
    assert_eq!(count_owner_audit_links(&admin, owner).await?, 0);
    let remaining_audit_facts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
          WHERE audit_id = $1::uuid
            AND product_user_id IS NULL",
    )
    .bind(uuid_text(&uuid_bytes(0x41_u8.wrapping_add(5))))
    .fetch_one(&admin)
    .await?;
    assert_eq!(remaining_audit_facts, 1);

    let owner_binding_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
          WHERE account_binding_id = $1::uuid",
    )
    .bind(owner_head_binding.to_canonical_uuid_text())
    .fetch_one(&admin)
    .await?;
    assert_eq!(owner_binding_rows, 0);
    let owner_operation_binding_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
          WHERE account_binding_id = $1::uuid",
    )
    .bind(owner_operation_binding.to_canonical_uuid_text())
    .fetch_one(&admin)
    .await?;
    assert_eq!(owner_operation_binding_rows, 0);

    let retry = repository.cleanup_and_deidentify(owner).await?;
    assert_eq!(retry.outcome(), DeletionCleanupOutcome::AlreadyCleaned);
    assert_eq!(retry.tombstones().len(), 2);

    assert_eq!(count_owner_heads(&admin, other).await?, 1);
    assert_eq!(count_owner_operations(&admin, other).await?, 1);
    assert_eq!(count_owner_tombstones(&admin, other).await?, 1);
    assert_eq!(count_owner_outbox(&admin, other).await?, 1);
    assert_eq!(count_owner_audit_links(&admin, other).await?, 1);
    let other_head_still_bound: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid
            AND account_binding_id = $2::uuid",
    )
    .bind(uuid_text(other.as_bytes()))
    .bind(other_head_binding.to_canonical_uuid_text())
    .fetch_one(&admin)
    .await?;
    assert_eq!(other_head_still_bound, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deletion_repository_postgres_independent_audit_append_cannot_relink_after_cleanup()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_deletion_audit_relink")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    seed_owner(&admin, owner, binding(0x21), binding(0x22), 0x41).await?;
    let runtime = runtime_role_pool(&db).await?;
    let deletion = SqlxLanguageProfileDeletionRepository::new(runtime.clone());
    let audits = SqlxProfileAuditRepository::new(runtime);

    let cleaned = deletion.cleanup_and_deidentify(owner).await?;
    assert_eq!(cleaned.outcome(), DeletionCleanupOutcome::Cleaned);
    assert_eq!(count_owner_audit_links(&admin, owner).await?, 0);

    audits
        .append(independent_authorization_audit(owner, 0x71))
        .await?;
    assert_eq!(
        count_owner_audit_links(&admin, owner).await?,
        0,
        "independent authorization audit must not relink a deleted owner"
    );
    let unlinked_facts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
          WHERE product_user_id IS NULL",
    )
    .fetch_one(&admin)
    .await?;
    assert!(
        unlinked_facts >= 2,
        "cleanup unlink and the late authorization append must both retain unlinked facts"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deletion_repository_postgres_inflight_audit_append_cannot_remain_linked_after_cleanup()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_deletion_audit_race")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let other = other_id();
    seed_owner(&admin, owner, binding(0x21), binding(0x22), 0x41).await?;
    seed_owner(&admin, other, binding(0x31), binding(0x32), 0x61).await?;
    let runtime = runtime_role_pool(&db).await?;
    let deletion = SqlxLanguageProfileDeletionRepository::new(runtime.clone());
    let audits = SqlxProfileAuditRepository::new(runtime);

    let mut blocker = admin.begin().await?;
    sqlx::query(
        "SELECT operation_id FROM language_profile.profile_operations
          WHERE product_user_id = $1::uuid FOR UPDATE",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_all(&mut *blocker)
    .await?;
    sqlx::query(
        "SELECT product_user_id FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid FOR UPDATE",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_optional(&mut *blocker)
    .await?;

    let cleanup = tokio::spawn(async move { deletion.cleanup_and_deidentify(owner).await });
    let append = tokio::spawn(async move {
        audits
            .append(independent_authorization_audit(owner, 0x71))
            .await
    });
    wait_for_lock_waiters(&admin, 2).await?;
    blocker.rollback().await?;

    let (cleanup, append) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(cleanup, append)
    })
    .await
    .context("cleanup and in-flight audit append must not deadlock")??;
    let cleaned = cleanup?;
    append?;
    assert_eq!(cleaned.outcome(), DeletionCleanupOutcome::Cleaned);
    assert_eq!(
        count_owner_audit_links(&admin, owner).await?,
        0,
        "in-flight independent audit must not remain owner-linked after cleanup commits"
    );
    assert_eq!(count_owner_heads(&admin, owner).await?, 0);
    assert_eq!(count_owner_audit_links(&admin, other).await?, 1);

    db.cleanup().await?;
    Ok(())
}
