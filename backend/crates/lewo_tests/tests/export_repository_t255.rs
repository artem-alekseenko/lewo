//! T255 language-profile export-repository PostgreSQL regressions.
//!
//! Production public composition registration remains T262. This test compiles the
//! exact T255 source without exposing neighboring export/deletion adapters.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::export_contribution::{
    LanguageProfileExportRepository, LanguageProfileExportRepositoryError,
};
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod authorize_profile_operation {
        pub(crate) use language_profile::application::authorize_profile_operation::{
            OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
        };
    }
    pub(crate) mod compact_operations {
        pub(crate) use language_profile::application::compact_operations::OperationTombstoneContribution;
    }
    pub(crate) mod export_contribution {
        pub(crate) use language_profile::application::export_contribution::{
            ExportedFullProfileOperation, ExportedLanguageSet, ExportedProfileAuditRecord,
            ExportedProfileHead, LanguageProfileExportContribution,
            LanguageProfileExportRepository, LanguageProfileExportRepositoryError,
        };
    }
    pub(crate) mod ports {
        pub(crate) mod profile_audit {
            pub(crate) use language_profile::application::ports::profile_audit::{
                ProfileAuditCorrelationId, ProfileAuditDetail, ProfileAuditDetailValue,
                ProfileAuditLabel, ProfileAuditOperationId, ProfileAuditVersion,
            };
        }
    }
    pub(crate) mod read_language_profile {
        pub(crate) use language_profile::application::read_language_profile::LanguageSetId;
    }
}

mod domain {
    pub(crate) mod catalogue {
        pub(crate) use language_profile::domain::catalogue::{CatalogueVersion, LanguageOptionId};
    }
    pub(crate) mod language_set {
        pub(crate) use language_profile::domain::language_set::{
            LanguageSetVersion, MAX_TARGET_LANGUAGES,
        };
    }
}

#[path = "../../language_profile/src/infrastructure/repositories/export_repository.rs"]
#[allow(dead_code)] // SQL constants and parsers are exercised through load_for_owner.
mod export_repository;

use export_repository::SqlxLanguageProfileExportRepository;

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
        .max_connections(5)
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

#[tokio::test]
async fn export_repository_postgres_load_for_owner_uses_repeatable_read_and_owner_bindings()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("profile_export_repo").await?;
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

    let repository = SqlxLanguageProfileExportRepository::new(runtime_role_pool(&db).await?);

    let unknown = repository.load_for_owner(unknown_id()).await?;
    assert_eq!(unknown.product_user_id(), unknown_id());
    assert!(unknown.profile_head().is_none());
    assert!(unknown.language_sets().is_empty());
    assert!(unknown.full_operations().is_empty());
    assert!(unknown.tombstones().is_empty());
    assert!(unknown.audit_records().is_empty());

    let contribution = repository.load_for_owner(owner).await?;
    assert_eq!(contribution.product_user_id(), owner);
    let head = contribution.profile_head().expect("owner profile head");
    assert_eq!(head.product_user_id(), owner);
    assert_eq!(head.account_binding_id(), owner_head_binding);
    assert_ne!(head.account_binding_id(), other_head_binding);
    assert_eq!(contribution.language_sets().len(), 0);
    assert_eq!(contribution.full_operations().len(), 1);
    assert_eq!(contribution.full_operations()[0].product_user_id(), owner);
    assert_eq!(
        contribution.full_operations()[0].account_binding_id(),
        owner_operation_binding
    );
    assert_ne!(
        contribution.full_operations()[0].account_binding_id(),
        owner_head_binding
    );
    assert_ne!(
        contribution.full_operations()[0].account_binding_id(),
        other_operation_binding
    );
    assert_eq!(contribution.tombstones().len(), 1);
    assert_eq!(contribution.tombstones()[0].product_user_id(), owner);
    let tombstone_debug = format!("{:?}", contribution.tombstones()[0]);
    assert!(
        !tombstone_debug
            .to_ascii_lowercase()
            .contains("account_binding")
    );
    assert_eq!(contribution.audit_records().len(), 1);
    assert_eq!(contribution.audit_records()[0].product_user_id(), owner);
    assert_eq!(
        contribution.audit_records()[0].details()[0].key(),
        "mutation_result"
    );
    assert!(
        contribution.audit_records()[0]
            .details()
            .iter()
            .all(|detail| {
                detail.value().as_str() != owner_head_binding.to_canonical_uuid_text()
                    && detail.value().as_str() != owner_operation_binding.to_canonical_uuid_text()
            })
    );

    let other_contribution = repository.load_for_owner(other).await?;
    assert_eq!(other_contribution.product_user_id(), other);
    assert_eq!(
        other_contribution
            .profile_head()
            .expect("other profile head")
            .account_binding_id(),
        other_head_binding
    );
    assert_eq!(other_contribution.full_operations().len(), 1);
    assert_eq!(
        other_contribution.full_operations()[0].account_binding_id(),
        other_operation_binding
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn export_repository_postgres_rejects_allowlisted_audit_value_that_is_stored_binding()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("profile_export_binding_value")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let owner_head_binding = binding(0x21);
    let owner_operation_binding = binding(0x22);
    seed_owner(
        &admin,
        owner,
        owner_head_binding,
        owner_operation_binding,
        0x41,
    )
    .await?;
    sqlx::query(
        "UPDATE language_profile.profile_audit_records
            SET details = $1::jsonb
          WHERE product_user_id = $2::uuid",
    )
    .bind(serde_json::json!({
        "mutation_result": owner_head_binding.to_canonical_uuid_text()
    }))
    .bind(uuid_text(owner.as_bytes()))
    .execute(&admin)
    .await?;

    let repository = SqlxLanguageProfileExportRepository::new(runtime_role_pool(&db).await?);
    let result = repository.load_for_owner(owner).await;
    assert_eq!(
        result,
        Err(LanguageProfileExportRepositoryError::CorruptStoredState)
    );

    db.cleanup().await?;
    Ok(())
}
