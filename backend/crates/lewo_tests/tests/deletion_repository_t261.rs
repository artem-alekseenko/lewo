//! T261 onboarding deletion-repository PostgreSQL regressions.
//!
//! Crate `infrastructure/repositories/mod.rs` registration remains T262. This test
//! compiles the exact T261 source via `#[path]` without registering the adapter.

use std::sync::Arc;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::audit_policy::{OnboardingAuditPolicy, OnboardingDataActionOutcome};
use onboarding::application::deletion_contribution::{
    DeletionCleanupOutcome, DeletionContribution, DeletionContributionCommand,
    OnboardingDeletionRepository,
};
use onboarding::application::ports::onboarding_audit::{
    OnboardingAudit, OnboardingAuditCorrelationId,
};
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod deletion_contribution {
        pub(crate) use onboarding::application::deletion_contribution::{
            DeletionCleanupOutcome, OnboardingDeletionRepository, OnboardingDeletionRepositoryError,
        };
    }
    pub(crate) mod ports {
        pub(crate) mod onboarding_audit {
            pub(crate) use onboarding::application::ports::onboarding_audit::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/deletion_repository.rs"]
#[allow(dead_code)] // SQL constants and classifiers are exercised through cleanup_and_deidentify.
mod deletion_repository;
#[path = "../../onboarding/src/infrastructure/repositories/onboarding_audit_repository.rs"]
#[allow(dead_code)] // SQL constants are exercised through OnboardingAudit::append.
mod onboarding_audit_repository;

use deletion_repository::SqlxOnboardingDeletionRepository;
use onboarding_audit_repository::SqlxOnboardingAuditRepository;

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

async fn seed_owner(
    pool: &PgPool,
    owner: ProductUserId,
    issued_binding: AccountBindingId,
    seed: u8,
) -> Result<()> {
    let session = uuid_bytes(seed);
    let correlation = uuid_bytes(seed.wrapping_add(1));
    let issued_document = uuid_bytes(seed.wrapping_add(2));
    let issued_operation = uuid_bytes(seed.wrapping_add(3));
    let draft_document = uuid_bytes(seed.wrapping_add(4));
    let draft_operation = uuid_bytes(seed.wrapping_add(5));
    let compat_document = uuid_bytes(seed.wrapping_add(6));
    let compat_operation = uuid_bytes(seed.wrapping_add(7));
    let audit_id = uuid_bytes(seed.wrapping_add(8));
    let owner_text = uuid_text(owner.as_bytes());

    sqlx::query(
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status,
            created_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'open', clock_timestamp(),
                 clock_timestamp() + INTERVAL '1 day')",
    )
    .bind(uuid_text(&session))
    .bind(&owner_text)
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed onboarding session")?;

    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
            schema_version, document_version, catalogue_version, presentation_locale, direction,
            required_component_manifest, document_digest, created_at, issued_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 decode(repeat('11', 32), 'hex'), 'capability-rule-v1', 'issued',
                 '1', 1, 1, 'en', 'ltr', '{}'::jsonb, decode(repeat('22', 32), 'hex'),
                 clock_timestamp(), clock_timestamp(),
                 clock_timestamp() + INTERVAL '1 hour')",
    )
    .bind(uuid_text(&issued_document))
    .bind(uuid_text(&session))
    .bind(&owner_text)
    .bind(uuid_text(&issued_operation))
    .bind(uuid_text(&correlation))
    .bind(issued_binding.to_canonical_uuid_text())
    .execute(pool)
    .await
    .context("seed issued resolution")?;

    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            capabilities_digest, capability_rule_version, resolution_state, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid,
                 decode(repeat('11', 32), 'hex'), 'capability-rule-v1', 'draft',
                 clock_timestamp())",
    )
    .bind(uuid_text(&draft_document))
    .bind(uuid_text(&session))
    .bind(&owner_text)
    .bind(uuid_text(&draft_operation))
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed draft resolution")?;

    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            capabilities_digest, capability_rule_version, resolution_state, failure_reason,
            created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid,
                 decode(repeat('11', 32), 'hex'), 'capability-rule-v1',
                 'compatibility_unavailable', 'capability_mismatch', clock_timestamp())",
    )
    .bind(uuid_text(&compat_document))
    .bind(uuid_text(&session))
    .bind(&owner_text)
    .bind(uuid_text(&compat_operation))
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed compatibility resolution")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            document_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'data_deletion', 'completed', 'owner_deletion',
            $2::uuid, $3::uuid, $4::uuid, 'onboarding-audit-v1', $5::jsonb)",
    )
    .bind(uuid_text(&audit_id))
    .bind(&owner_text)
    .bind(uuid_text(&issued_document))
    .bind(uuid_text(&correlation))
    .bind(serde_json::json!({"retention_action": "delete_or_deidentify"}))
    .execute(pool)
    .await
    .context("seed owner audit")?;
    Ok(())
}

async fn count_owner_sessions(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_resolutions(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_owner_audit_links(pool: &PgPool, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records
          WHERE product_user_id = $1::uuid",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_binding_rows(pool: &PgPool, stored_binding: AccountBindingId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions
          WHERE account_binding_id = $1::uuid",
    )
    .bind(stored_binding.to_canonical_uuid_text())
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn count_unlinked_deletion_facts(pool: &PgPool) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records
          WHERE product_user_id IS NULL
            AND category = 'data_deletion'
            AND reason = 'owner_deletion'",
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}

fn contribution_command(owner: ProductUserId) -> DeletionContributionCommand {
    DeletionContributionCommand::new(
        owner,
        Some(OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x31))),
    )
}

fn deletion_contribution_service(pool: PgPool) -> DeletionContribution {
    let audit: Arc<dyn OnboardingAudit> =
        Arc::new(SqlxOnboardingAuditRepository::new(pool.clone()));
    let audit_policy =
        OnboardingAuditPolicy::new(audit, "onboarding-audit-v1").expect("onboarding audit policy");
    DeletionContribution::new(
        Arc::new(SqlxOnboardingDeletionRepository::new(pool)),
        audit_policy,
    )
}

#[tokio::test]
async fn deletion_repository_postgres_clears_resolution_binding_and_unlinks_audits() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_deletion_repo")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let delete_granted: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            'lewo_onboarding',
            'onboarding.screen_document_resolutions',
            'DELETE')",
    )
    .fetch_one(&admin)
    .await?;
    anyhow::ensure!(
        delete_granted,
        "4008 must grant DELETE on screen_document_resolutions"
    );
    let owner = owner_id();
    let other = other_id();
    let owner_binding = binding(0x21);
    let other_binding = binding(0x31);
    seed_owner(&admin, owner, owner_binding, 0x41).await?;
    seed_owner(&admin, other, other_binding, 0x61).await?;

    let repository = SqlxOnboardingDeletionRepository::new(runtime_role_pool(&db).await?);

    let unknown = repository.cleanup_and_deidentify(unknown_id()).await?;
    assert_eq!(unknown, DeletionCleanupOutcome::NotApplicable);

    let cleaned = repository.cleanup_and_deidentify(owner).await?;
    assert_eq!(cleaned, DeletionCleanupOutcome::Cleaned);
    let cleaned_debug = format!("{cleaned:?}");
    assert!(
        !cleaned_debug
            .to_ascii_lowercase()
            .contains("account_binding")
    );
    assert!(!cleaned_debug.contains(&owner_binding.to_canonical_uuid_text()));

    assert_eq!(count_owner_sessions(&admin, owner).await?, 0);
    assert_eq!(count_owner_resolutions(&admin, owner).await?, 0);
    assert_eq!(count_owner_audit_links(&admin, owner).await?, 0);
    assert_eq!(count_binding_rows(&admin, owner_binding).await?, 0);
    let remaining_audit_facts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records
          WHERE audit_id = $1::uuid
            AND product_user_id IS NULL",
    )
    .bind(uuid_text(&uuid_bytes(0x41_u8.wrapping_add(8))))
    .fetch_one(&admin)
    .await?;
    assert_eq!(remaining_audit_facts, 1);
    let remaining_audit_details: (serde_json::Value,) = sqlx::query_as(
        "SELECT details FROM onboarding.onboarding_audit_records
          WHERE audit_id = $1::uuid",
    )
    .bind(uuid_text(&uuid_bytes(0x41_u8.wrapping_add(8))))
    .fetch_one(&admin)
    .await?;
    let details = remaining_audit_details.0.to_string();
    assert!(!details.contains(&owner_binding.to_canonical_uuid_text()));
    assert!(!details.contains("account_binding"));

    let retry = repository.cleanup_and_deidentify(owner).await?;
    assert_eq!(retry, DeletionCleanupOutcome::NotApplicable);

    assert_eq!(count_owner_sessions(&admin, other).await?, 1);
    assert_eq!(count_owner_resolutions(&admin, other).await?, 3);
    assert_eq!(count_owner_audit_links(&admin, other).await?, 1);
    assert_eq!(count_binding_rows(&admin, other_binding).await?, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deletion_repository_postgres_unknown_owner_is_indistinguishable_from_retry() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_deletion_unknown")
        .await?;
    migrate(&db).await?;
    let repository = SqlxOnboardingDeletionRepository::new(runtime_role_pool(&db).await?);

    let unknown = repository.cleanup_and_deidentify(unknown_id()).await?;
    let retry = repository.cleanup_and_deidentify(unknown_id()).await?;
    assert_eq!(unknown, DeletionCleanupOutcome::NotApplicable);
    assert_eq!(retry, unknown);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deletion_contribution_postgres_leaves_no_linked_audit_after_success_or_retry() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_deletion_contribution")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let other = other_id();
    let owner_binding = binding(0x21);
    let other_binding = binding(0x31);
    seed_owner(&admin, owner, owner_binding, 0x41).await?;
    seed_owner(&admin, other, other_binding, 0x61).await?;

    let service = deletion_contribution_service(runtime_role_pool(&db).await?);
    let first = service.contribute(contribution_command(owner)).await?;
    assert_eq!(first.cleanup(), DeletionCleanupOutcome::Cleaned);
    assert_eq!(first.outcome(), OnboardingDataActionOutcome::Completed);
    assert_eq!(count_owner_sessions(&admin, owner).await?, 0);
    assert_eq!(count_owner_resolutions(&admin, owner).await?, 0);
    assert_eq!(count_owner_audit_links(&admin, owner).await?, 0);
    assert_eq!(count_binding_rows(&admin, owner_binding).await?, 0);
    let unlinked_after_success = count_unlinked_deletion_facts(&admin).await?;
    anyhow::ensure!(
        unlinked_after_success >= 2,
        "seeded owner audit plus deletion-action fact must remain as unlinked security facts"
    );
    let linked_deletion_action: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records
          WHERE product_user_id = $1::uuid
            AND category = 'data_deletion'
            AND reason = 'owner_deletion'",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(&admin)
    .await?;
    assert_eq!(
        linked_deletion_action, 0,
        "deletion-action audit must not retain the deleted owner's product_user_id"
    );
    let remaining_deletion_details: Vec<(serde_json::Value,)> = sqlx::query_as(
        "SELECT details FROM onboarding.onboarding_audit_records
          WHERE product_user_id IS NULL
            AND category = 'data_deletion'
            AND reason = 'owner_deletion'",
    )
    .fetch_all(&admin)
    .await?;
    for (details,) in remaining_deletion_details {
        let rendered = details.to_string();
        assert!(!rendered.contains(&owner_binding.to_canonical_uuid_text()));
        assert!(!rendered.contains("account_binding"));
    }

    let retry = service.contribute(contribution_command(owner)).await?;
    assert_eq!(retry.cleanup(), DeletionCleanupOutcome::NotApplicable);
    assert_eq!(retry.outcome(), OnboardingDataActionOutcome::AlreadyApplied);
    assert_eq!(count_owner_audit_links(&admin, owner).await?, 0);
    let unlinked_after_retry = count_unlinked_deletion_facts(&admin).await?;
    anyhow::ensure!(
        unlinked_after_retry > unlinked_after_success,
        "retry must append another unlinked deletion-action fact without relinking the owner"
    );

    assert_eq!(count_owner_sessions(&admin, other).await?, 1);
    assert_eq!(count_owner_resolutions(&admin, other).await?, 3);
    assert_eq!(count_owner_audit_links(&admin, other).await?, 1);
    assert_eq!(count_binding_rows(&admin, other_binding).await?, 1);

    db.cleanup().await?;
    Ok(())
}
