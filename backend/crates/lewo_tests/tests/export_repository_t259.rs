//! T259 onboarding export-repository PostgreSQL regressions.
//!
//! Production public composition registration remains T262. This test compiles the
//! exact T259 source without exposing neighboring export/deletion adapters.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::create_or_resume_screen_resolution::ScreenResolutionState;
use onboarding::application::export_contribution::{
    OnboardingExportRepository, OnboardingExportRepositoryError,
};
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod audit_policy {
        pub(crate) use onboarding::application::audit_policy::OnboardingEventResultKind;
    }
    pub(crate) mod create_or_resume_screen_resolution {
        pub(crate) use onboarding::application::create_or_resume_screen_resolution::{
            CapabilityRuleVersion, OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId,
            ScreenOperationId, ScreenResolutionState,
        };
    }
    pub(crate) mod deliver_profile_event {
        pub(crate) use onboarding::application::deliver_profile_event::{
            LanguageSetId, ProfileCompletionSourceEventId,
        };
    }
    pub(crate) mod export_contribution {
        pub(crate) use onboarding::application::export_contribution::{
            ExportedCompletionProjection, ExportedCountedExposure, ExportedCountedExposureId,
            ExportedOnboardingAuditRecord, ExportedOnboardingEvent, ExportedOnboardingSession,
            ExportedOnboardingSessionStatus, ExportedProductFact, ExportedProductFactId,
            ExportedProductFactKind, ExportedScreenResolution, OnboardingExportContribution,
            OnboardingExportRepository, OnboardingExportRepositoryError,
        };
    }
    pub(crate) mod ingest_onboarding_event {
        pub(crate) use onboarding::application::ingest_onboarding_event::{
            CountedExposureTimingMode, IngestedOnboardingEventId,
        };
    }
    pub(crate) mod ports {
        pub(crate) mod assignment_repository {
            pub(crate) use onboarding::application::ports::assignment_repository::{
                EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
                ExperimentAssignmentId, ExperimentAssignmentVariant,
            };
        }
        pub(crate) mod experiment_configuration_repository {
            pub(crate) use onboarding::application::ports::experiment_configuration_repository::{
                AssignmentRuleVersion, LanguageProfileOnboardingExperimentId,
                LanguageProfileOnboardingExperimentVersion,
            };
        }
        pub(crate) mod onboarding_audit {
            pub(crate) use onboarding::application::ports::onboarding_audit::{
                OnboardingAuditCorrelationId, OnboardingAuditDetail, OnboardingAuditDetailValue,
                OnboardingAuditDocumentId, OnboardingAuditLabel, OnboardingAuditVersion,
            };
        }
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/export_repository.rs"]
#[allow(dead_code)] // SQL constants and parsers are exercised through load_for_owner.
mod export_repository;

use export_repository::SqlxOnboardingExportRepository;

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
            $1::uuid, clock_timestamp(), 'data_export', 'completed', 'owner_export',
            $2::uuid, $3::uuid, $4::uuid, 'onboarding-audit-v1', $5::jsonb)",
    )
    .bind(uuid_text(&audit_id))
    .bind(&owner_text)
    .bind(uuid_text(&issued_document))
    .bind(uuid_text(&correlation))
    .bind(serde_json::json!({"retention_action": "export"}))
    .execute(pool)
    .await
    .context("seed owner audit")?;
    Ok(())
}

#[tokio::test]
async fn export_repository_postgres_load_for_owner_reads_copied_binding_without_using_it_as_lookup()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_export_repo")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let other = other_id();
    let owner_binding = binding(0x21);
    let other_binding = binding(0x31);
    seed_owner(&admin, owner, owner_binding, 0x41).await?;
    seed_owner(&admin, other, other_binding, 0x61).await?;

    let repository = SqlxOnboardingExportRepository::new(runtime_role_pool(&db).await?);

    let unknown = repository.load_for_owner(unknown_id()).await?;
    assert_eq!(unknown.product_user_id(), unknown_id());
    assert!(unknown.sessions().is_empty());
    assert!(unknown.resolutions().is_empty());
    assert!(unknown.assignment().is_none());
    assert!(unknown.events().is_empty());
    assert!(unknown.product_facts().is_empty());
    assert!(unknown.counted_exposure().is_none());
    assert!(unknown.completions().is_empty());
    assert!(unknown.audit_records().is_empty());

    let contribution = repository.load_for_owner(owner).await?;
    assert_eq!(contribution.product_user_id(), owner);
    assert_eq!(contribution.sessions().len(), 1);
    assert_eq!(contribution.sessions()[0].product_user_id(), owner);
    assert_eq!(contribution.resolutions().len(), 3);

    let issued = contribution
        .resolutions()
        .iter()
        .find(|resolution| resolution.resolution_state() == ScreenResolutionState::Issued)
        .expect("issued resolution");
    assert_eq!(issued.product_user_id(), owner);
    assert_eq!(issued.account_binding_id(), Some(owner_binding));
    assert_ne!(issued.account_binding_id(), Some(other_binding));

    let draft = contribution
        .resolutions()
        .iter()
        .find(|resolution| resolution.resolution_state() == ScreenResolutionState::Draft)
        .expect("draft resolution");
    assert_eq!(draft.account_binding_id(), None);

    let compatibility = contribution
        .resolutions()
        .iter()
        .find(|resolution| {
            resolution.resolution_state() == ScreenResolutionState::CompatibilityUnavailable
        })
        .expect("compatibility resolution");
    assert_eq!(compatibility.account_binding_id(), None);

    assert_eq!(contribution.audit_records().len(), 1);
    assert_eq!(contribution.audit_records()[0].product_user_id(), owner);
    assert_eq!(
        contribution.audit_records()[0].details()[0].key(),
        "retention_action"
    );
    assert_eq!(
        contribution.audit_records()[0].details()[0]
            .value()
            .as_str(),
        "export"
    );
    assert!(
        contribution.audit_records()[0]
            .details()
            .iter()
            .all(|detail| {
                detail.value().as_str() != owner_binding.to_canonical_uuid_text()
                    && detail.value().as_str() != other_binding.to_canonical_uuid_text()
                    && detail.key() != "account_binding_id"
            })
    );

    let other_contribution = repository.load_for_owner(other).await?;
    assert_eq!(other_contribution.product_user_id(), other);
    let other_issued = other_contribution
        .resolutions()
        .iter()
        .find(|resolution| resolution.resolution_state() == ScreenResolutionState::Issued)
        .expect("other issued resolution");
    assert_eq!(other_issued.account_binding_id(), Some(other_binding));
    assert_ne!(other_issued.account_binding_id(), Some(owner_binding));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn export_repository_postgres_rejects_allowlisted_audit_value_that_is_stored_binding()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("onboarding_export_binding_value")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let owner = owner_id();
    let owner_binding = binding(0x21);
    seed_owner(&admin, owner, owner_binding, 0x41).await?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'data_export', 'completed', 'owner_export',
            $2::uuid, 'onboarding-audit-v1', $3::jsonb)",
    )
    .bind(uuid_text(&uuid_bytes(0x91)))
    .bind(uuid_text(owner.as_bytes()))
    .bind(serde_json::json!({
        "retention_action": owner_binding.to_canonical_uuid_text()
    }))
    .execute(&admin)
    .await?;

    let repository = SqlxOnboardingExportRepository::new(runtime_role_pool(&db).await?);
    let result = repository.load_for_owner(owner).await;
    assert_eq!(
        result,
        Err(OnboardingExportRepositoryError::CorruptStoredState)
    );

    db.cleanup().await?;
    Ok(())
}
