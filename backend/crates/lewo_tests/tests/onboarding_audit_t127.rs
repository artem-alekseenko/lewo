//! T127 SQLx onboarding-audit repository PostgreSQL regressions.
//!
//! Production module registration is intentionally deferred to T151. These tests include
//! the exact adapter source so T127 is compiled and exercised without changing the
//! module-export surface owned by the neighboring task.

use std::path::Path;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAssignmentId,
    OnboardingAuditCorrelationId, OnboardingAuditDetail, OnboardingAuditDetailValue,
    OnboardingAuditDocumentId, OnboardingAuditError, OnboardingAuditLabel, OnboardingAuditVersion,
};
use serde_json::Value;
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) mod onboarding_audit {
            pub(crate) use onboarding::application::ports::onboarding_audit::*;
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/onboarding_audit_repository.rs"]
mod onboarding_audit_repository;

use onboarding_audit_repository::{SqlxOnboardingAuditRepository, append_audit_in_connection};

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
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

fn audit_record(owner: ProductUserId) -> AppendOnboardingAuditRecord {
    AppendOnboardingAuditRecord {
        category: OnboardingAuditLabel::new("unsafe_screen_fallback".to_owned())
            .expect("bounded category"),
        outcome: OnboardingAuditLabel::new("rejected".to_owned()).expect("bounded outcome"),
        reason: OnboardingAuditLabel::new("compatibility_unavailable".to_owned())
            .expect("bounded reason"),
        product_user_id: Some(owner),
        document_id: Some(OnboardingAuditDocumentId::from_bytes(uuid_bytes(0x21))),
        assignment_id: Some(OnboardingAuditAssignmentId::from_bytes(uuid_bytes(0x22))),
        correlation_id: Some(OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x23))),
        rule_version: OnboardingAuditVersion::new("onboarding-audit-v1".to_owned())
            .expect("bounded version"),
        details: vec![
            OnboardingAuditDetail::ErrorCode(
                OnboardingAuditDetailValue::new("capability_mismatch".to_owned())
                    .expect("bounded detail"),
            ),
            OnboardingAuditDetail::FallbackKind(
                OnboardingAuditDetailValue::new("guided".to_owned()).expect("bounded detail"),
            ),
        ],
    }
}

#[test]
fn onboarding_audit_t127_source_excludes_sensitive_fields() -> Result<()> {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/onboarding_audit_repository.rs"),
    )?;
    let lowered = source.to_ascii_lowercase();
    for forbidden in [
        "account_binding_id",
        "language_profile.",
        "identity_access.",
        "native_option",
        "learning_option",
        "target_option",
    ] {
        assert!(
            !lowered.contains(forbidden),
            "onboarding audit adapter must not encode {forbidden}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn onboarding_audit_t127_postgres_appends_bounded_allowlisted_details_and_stays_append_only()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_audit_t127")
        .await?;
    migrate(&db).await?;
    let pool = onboarding_runtime_role_pool(&db).await?;
    let owner = ProductUserId::from_bytes(uuid_bytes(0x11));
    let repository = SqlxOnboardingAuditRepository::new(pool.clone());

    repository.append(audit_record(owner)).await?;
    let stored: (String, String, String, Value, i64, String) = sqlx::query_as(
        "SELECT category, outcome, reason, details,
                (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint,
                audit_id::pg_catalog.text
           FROM onboarding.onboarding_audit_records",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored.0, "unsafe_screen_fallback");
    assert_eq!(stored.1, "rejected");
    assert_eq!(stored.2, "compatibility_unavailable");
    assert_eq!(
        stored.3,
        serde_json::json!({
            "error_code": "capability_mismatch",
            "fallback_kind": "guided"
        })
    );
    assert!(stored.4 > 0, "occurred_at must be server-generated");
    assert_eq!(stored.5.len(), 36, "audit_id must be server-generated uuid");
    let details = stored.3.as_object().expect("details object");
    assert!(!details.contains_key("account_binding_id"));
    assert!(!details.contains_key("selected_language"));
    assert!(!details.contains_key("bearer_token"));
    assert!(!details.contains_key("external_subject"));

    let mut transaction = pool.begin().await?;
    append_audit_in_connection(&mut transaction, audit_record(owner)).await?;
    transaction.rollback().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records")
            .fetch_one(&pool)
            .await?;
    assert_eq!(count, 1, "caller rollback must include the audit insert");

    let duplicate_detail = OnboardingAuditDetailValue::new("duplicate".to_owned())?;
    let mut invalid = audit_record(owner);
    invalid.details = vec![
        OnboardingAuditDetail::ErrorCode(duplicate_detail.clone()),
        OnboardingAuditDetail::ErrorCode(duplicate_detail),
    ];
    assert_eq!(
        repository.append(invalid).await,
        Err(OnboardingAuditError::InvalidRecord)
    );

    let update = sqlx::query("UPDATE onboarding.onboarding_audit_records SET outcome = 'changed'")
        .execute(&pool)
        .await;
    assert!(
        update.is_err(),
        "runtime onboarding role and adapter are append-only"
    );

    let rendered = format!(
        "{:?} {}",
        OnboardingAuditError::Unavailable,
        OnboardingAuditError::Unavailable
    );
    for forbidden in ["postgres://", "INSERT INTO", "lewo_onboarding"] {
        assert!(
            !rendered.contains(forbidden),
            "audit errors must not leak storage details: {rendered}"
        );
    }

    db.cleanup().await?;
    Ok(())
}
