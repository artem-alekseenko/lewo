//! T100 profile-audit and outbox repository PostgreSQL regressions.
//!
//! Production module registration is intentionally deferred to T101. These tests include
//! the exact adapter sources so T100 is compiled and exercised without changing the
//! module-export surface owned by the neighboring task.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditCorrelationId, ProfileAuditDetail,
    ProfileAuditDetailValue, ProfileAuditError, ProfileAuditLabel, ProfileAuditOperationId,
    ProfileAuditVersion,
};
use serde_json::Value;
use shared_kernel::ProductUserId;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) mod profile_audit {
            pub(crate) use language_profile::application::ports::profile_audit::*;
        }
    }
}

#[path = "../../language_profile/src/infrastructure/repositories/outbox_repository.rs"]
mod outbox_repository;
#[path = "../../language_profile/src/infrastructure/repositories/profile_audit_repository.rs"]
mod profile_audit_repository;

use outbox_repository::{NewFirstLanguageSetAccepted, SqlxOutboxRepository};
use profile_audit_repository::{SqlxProfileAuditRepository, append_audit_in_connection};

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

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

fn audit_record(owner: ProductUserId) -> AppendProfileAuditRecord {
    AppendProfileAuditRecord {
        category: ProfileAuditLabel::new("profile_change".to_owned()).expect("bounded category"),
        outcome: ProfileAuditLabel::new("accepted".to_owned()).expect("bounded outcome"),
        reason: ProfileAuditLabel::new("profile_mutated".to_owned()).expect("bounded reason"),
        product_user_id: Some(owner),
        operation_id: Some(ProfileAuditOperationId::from_bytes(uuid_bytes(0x21))),
        correlation_id: Some(ProfileAuditCorrelationId::from_bytes(uuid_bytes(0x22))),
        rule_version: ProfileAuditVersion::new("profile-audit-v1".to_owned())
            .expect("bounded version"),
        details: vec![ProfileAuditDetail::MutationResult(
            ProfileAuditDetailValue::new("changed".to_owned()).expect("bounded detail"),
        )],
    }
}

#[tokio::test]
async fn profile_audit_postgres_appends_bounded_allowlisted_details_and_rolls_back_atomically()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("profile_audit_t100").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let owner = ProductUserId::from_bytes(uuid_bytes(0x11));
    let repository = SqlxProfileAuditRepository::new(pool.clone());

    repository.append(audit_record(owner)).await?;
    let stored: (String, String, Value, i64) = sqlx::query_as(
        "SELECT category, outcome, details,
                (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint
           FROM language_profile.profile_audit_records",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored.0, "profile_change");
    assert_eq!(stored.1, "accepted");
    assert_eq!(stored.2, serde_json::json!({"mutation_result": "changed"}));
    assert!(stored.3 > 0);

    let mut transaction = pool.begin().await?;
    append_audit_in_connection(&mut transaction, audit_record(owner)).await?;
    transaction.rollback().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records")
            .fetch_one(&pool)
            .await?;
    assert_eq!(count, 1, "caller rollback must include the audit insert");

    let duplicate_detail = ProfileAuditDetailValue::new("duplicate".to_owned())?;
    let mut invalid = audit_record(owner);
    invalid.details = vec![
        ProfileAuditDetail::ErrorCode(duplicate_detail.clone()),
        ProfileAuditDetail::ErrorCode(duplicate_detail),
    ];
    assert_eq!(
        repository.append(invalid).await,
        Err(ProfileAuditError::InvalidRecord)
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_outbox_postgres_appends_atomically_without_language_values() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("profile_outbox_t100").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxOutboxRepository::new();
    let owner = ProductUserId::from_bytes(uuid_bytes(0x31));
    let language_set_id = uuid_bytes(0x32);
    let event = NewFirstLanguageSetAccepted::new(
        language_set_id,
        owner,
        uuid_bytes(0x33),
        uuid_bytes(0x34),
        uuid_bytes(0x35),
        uuid_bytes(0x36),
    );

    let event_id = {
        let mut transaction = pool.begin().await?;
        let appended = repository
            .append_first_language_set_accepted(&mut transaction, event)
            .await
            .context("append first-language-set outbox event")?;
        transaction.commit().await?;
        appended.event_id()
    };

    let stored: (
        String,
        i32,
        String,
        String,
        Value,
        i32,
        Option<String>,
        bool,
    ) = sqlx::query_as(
        "SELECT event_type, event_version, aggregate_id::pg_catalog.text,
                    product_user_id::pg_catalog.text, payload, attempt_count,
                    last_error_code, occurred_at = available_at
               FROM language_profile.profile_outbox
              WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id))
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored.0, "FirstLanguageSetAcceptedV1");
    assert_eq!(stored.1, 1);
    assert_eq!(stored.2, uuid_text(&language_set_id));
    assert_eq!(stored.3, uuid_text(owner.as_bytes()));
    assert_eq!(stored.5, 0);
    assert_eq!(stored.6, None);
    assert!(stored.7, "new event must be immediately available");
    let object = stored.4.as_object().expect("outbox payload object");
    assert_eq!(object.len(), 6);
    assert_eq!(object.get("language_set_version"), Some(&Value::from(1)));
    assert!(!object.contains_key("product_user_id"));
    assert!(!object.contains_key("account_binding_id"));
    assert!(!object.contains_key("native_option_id"));
    assert!(!object.contains_key("learning_option_id"));
    assert!(!object.contains_key("target_option_ids"));

    let mut transaction = pool.begin().await?;
    let rolled_back = repository
        .append_first_language_set_accepted(&mut transaction, event)
        .await?;
    transaction.rollback().await?;
    let rolled_back_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.profile_outbox
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&rolled_back.event_id()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        rolled_back_count, 0,
        "caller rollback must include outbox append"
    );

    db.cleanup().await?;
    Ok(())
}
