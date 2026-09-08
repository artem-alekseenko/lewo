//! T159 SQLx counted-exposure repository regressions.
//!
//! Production composition registration remains T160. Including the exact source
//! file here compiles and exercises T159 without wiring neighboring event-ingestion
//! application services.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::{
            ExperimentAssignmentId, ExperimentAssignmentVariant,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
        };
    }
}

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::*;
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/exposure_repository.rs"]
mod exposure_repository;

use application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use domain::screen_document::{OnboardingSessionId, ScreenDocumentId};
use exposure_repository::{
    CountedExposureRepositoryError, ExposureTimingMode, PersistCountedExposure,
    PersistCountedExposureOutcome, SqlxCountedExposureRepository,
};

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

fn now_micros() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_micros(),
    )
    .expect("current epoch micros fit i64")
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

struct ExposureFixture {
    owner: ProductUserId,
    session: [u8; 16],
    document: [u8; 16],
    assignment: [u8; 16],
    correlation: [u8; 16],
}

async fn seed_exposure_fixture(pool: &PgPool, seed: u8) -> Result<ExposureFixture> {
    let owner = ProductUserId::from_bytes(uuid_bytes(seed));
    let session = uuid_bytes(seed.wrapping_add(1));
    let correlation = uuid_bytes(seed.wrapping_add(2));
    let document = uuid_bytes(seed.wrapping_add(3));
    let operation = uuid_bytes(seed.wrapping_add(4));
    let assignment = uuid_bytes(seed.wrapping_add(5));
    let timing_anchor = uuid_bytes(seed.wrapping_add(6));
    let binding = uuid_bytes(seed.wrapping_add(7));

    activate_layout_experiment(pool).await?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status,
            created_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'open', clock_timestamp(),
                 clock_timestamp() + INTERVAL '1 day')",
    )
    .bind(uuid_text(&session))
    .bind(uuid_text(owner.as_bytes()))
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed onboarding session")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_assignments(
            assignment_id, product_user_id, experiment_id, experiment_version, variant,
            bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
         VALUES ($1::uuid, $2::uuid, $3, $4, 'guided', 1, 'v1', 'v1', clock_timestamp())",
    )
    .bind(uuid_text(&assignment))
    .bind(uuid_text(owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .execute(pool)
    .await
    .context("seed sticky assignment")?;
    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
            schema_version, document_version, catalogue_version, presentation_locale, direction,
            required_component_manifest, document_digest, assignment_id, experiment_version,
            variant, created_at, issued_at, expires_at,
            timing_anchor_id, timing_anchor_key_id, timing_anchor_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid,
                 $6::uuid, decode(repeat('11', 32), 'hex'), 'v1', 'issued',
                 '1', 1, 1, 'en', 'ltr',
                 '{}'::jsonb, decode(repeat('22', 32), 'hex'), $7::uuid, $8, 'guided',
                 clock_timestamp(), clock_timestamp(), clock_timestamp() + INTERVAL '1 hour',
                 $9::uuid, 'k1', clock_timestamp())",
    )
    .bind(uuid_text(&document))
    .bind(uuid_text(&session))
    .bind(uuid_text(owner.as_bytes()))
    .bind(uuid_text(&operation))
    .bind(uuid_text(&correlation))
    .bind(uuid_text(&binding))
    .bind(uuid_text(&assignment))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(uuid_text(&timing_anchor))
    .execute(pool)
    .await
    .context("seed issued document")?;
    Ok(ExposureFixture {
        owner,
        session,
        document,
        assignment,
        correlation,
    })
}

async fn insert_counted_event(
    connection: &mut sqlx::PgConnection,
    event_id: [u8; 16],
    fixture: &ExposureFixture,
    canonical_exposure_at: ServerInstant,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO onboarding.onboarding_event_ingestions(
            event_id, product_user_id, onboarding_session_id, document_id, event_type,
            schema_version, correlation_id, platform, application_version,
            canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
            occurred_at, received_at, assignment_id, experiment_id, experiment_version,
            ingestion_result, canonical_exposure_at, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'experiment_variant_rendered',
                 1, $5::uuid, 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                 clock_timestamp(), clock_timestamp(), $6::uuid, $7, $8,
                 'counted',
                 TIMESTAMPTZ 'epoch' + $9 * INTERVAL '1 microsecond',
                 clock_timestamp())",
    )
    .bind(uuid_text(&event_id))
    .bind(uuid_text(fixture.owner.as_bytes()))
    .bind(uuid_text(&fixture.session))
    .bind(uuid_text(&fixture.document))
    .bind(uuid_text(&fixture.correlation))
    .bind(uuid_text(&fixture.assignment))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(canonical_exposure_at.as_unix_micros())
    .execute(connection)
    .await
    .context("seed counted event")?;
    Ok(())
}

fn persist_command(
    fixture: &ExposureFixture,
    event_id: [u8; 16],
    canonical_exposure_at: ServerInstant,
    variant: ExperimentAssignmentVariant,
) -> Result<PersistCountedExposure, CountedExposureRepositoryError> {
    PersistCountedExposure::new(
        fixture.owner,
        ExperimentAssignmentId::from_bytes(fixture.assignment),
        event_id,
        OnboardingSessionId::from_bytes(fixture.session),
        ScreenDocumentId::from_bytes(fixture.document),
        variant,
        canonical_exposure_at,
        canonical_exposure_at,
        ExposureTimingMode::OnlineReceived,
        "timing-anchor-v1",
    )
}

fn assert_redacted_error(error: CountedExposureRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/exposure_repository.rs"),
    )?)
}

#[test]
fn exposure_repository_source_stays_sticky_and_append_only() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.counted_exposures"),
        "exposure adapter must query the owning counted-exposures table"
    );
    assert!(
        source.contains("on conflict (product_user_id, experiment_id, experiment_version)"),
        "exposure adapter must be sticky by user and experiment version"
    );
    assert!(
        !source.contains("update onboarding.counted_exposures"),
        "exposure adapter must not UPDATE stored counted exposures"
    );
    assert!(
        !source.contains("language_profile."),
        "onboarding exposure adapter must not read private language_profile tables"
    );
    assert!(
        !source.contains("onboarding.onboarding_feature_configurations"),
        "exposure adapter must not interpret feature enablement"
    );
    Ok(())
}

#[tokio::test]
async fn exposure_repository_returns_none_when_row_missing() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("exposure_missing").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let repository = SqlxCountedExposureRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_exposure(ProductUserId::from_bytes(uuid_bytes(0x11)))
        .await?;
    assert_eq!(loaded, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn exposure_repository_inserts_and_loads_counted_exposure() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("exposure_insert").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let fixture = seed_exposure_fixture(&pool, 0x21).await?;
    let event_id = uuid_bytes(0x2a);
    let canonical = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxCountedExposureRepository::new(pool.clone());
    let mut transaction = pool.begin().await?;
    insert_counted_event(&mut transaction, event_id, &fixture, canonical).await?;
    let outcome = repository
        .persist_on(
            &mut transaction,
            persist_command(
                &fixture,
                event_id,
                canonical,
                ExperimentAssignmentVariant::Guided,
            )?,
        )
        .await?;
    transaction.commit().await?;
    assert!(matches!(
        outcome,
        PersistCountedExposureOutcome::Inserted(_)
    ));
    let stored = outcome.stored_exposure();
    assert_eq!(stored.product_user_id(), fixture.owner);
    assert_eq!(stored.event_id(), event_id);
    assert_eq!(stored.variant(), ExperimentAssignmentVariant::Guided);
    assert_eq!(stored.timing_mode(), ExposureTimingMode::OnlineReceived);
    assert_eq!(stored.canonical_exposure_at(), canonical);

    let loaded = repository
        .load_language_profile_onboarding_exposure(fixture.owner)
        .await?
        .expect("stored exposure");
    assert_eq!(loaded.counted_exposure_id(), stored.counted_exposure_id());
    assert_eq!(loaded.assignment_id(), stored.assignment_id());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn exposure_repository_sticky_retry_returns_existing_without_overwrite() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("exposure_sticky").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let fixture = seed_exposure_fixture(&pool, 0x31).await?;
    let first_event = uuid_bytes(0x3a);
    let canonical = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxCountedExposureRepository::new(pool.clone());
    let mut first_tx = pool.begin().await?;
    insert_counted_event(&mut first_tx, first_event, &fixture, canonical).await?;
    let first = repository
        .persist_on(
            &mut first_tx,
            persist_command(
                &fixture,
                first_event,
                canonical,
                ExperimentAssignmentVariant::Guided,
            )?,
        )
        .await?;
    first_tx.commit().await?;
    assert!(matches!(first, PersistCountedExposureOutcome::Inserted(_)));
    let original_id = first.stored_exposure().counted_exposure_id();
    let original_received = first.stored_exposure().received_at();

    let mut retry_tx = pool.begin().await?;
    let retry = repository
        .persist_on(
            &mut retry_tx,
            persist_command(
                &fixture,
                uuid_bytes(0x3b),
                ServerInstant::from_unix_micros(canonical.as_unix_micros() + 1_000),
                ExperimentAssignmentVariant::Compact,
            )?,
        )
        .await?;
    retry_tx.commit().await?;
    assert!(matches!(
        retry,
        PersistCountedExposureOutcome::AlreadyPresent(_)
    ));
    assert_eq!(retry.stored_exposure().counted_exposure_id(), original_id);
    assert_eq!(retry.stored_exposure().event_id(), first_event);
    assert_eq!(
        retry.stored_exposure().variant(),
        ExperimentAssignmentVariant::Guided
    );
    assert_eq!(retry.stored_exposure().received_at(), original_received);

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.counted_exposures
          WHERE product_user_id = $1::uuid
            AND experiment_id = $2
            AND experiment_version = $3",
    )
    .bind(uuid_text(fixture.owner.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn exposure_repository_persists_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("exposure_role").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let fixture = seed_exposure_fixture(&admin, 0x41).await?;
    let runtime = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.counted_exposures',
            'INSERT')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.counted_exposures',
            'UPDATE')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE counted exposures"
    );

    let event_id = uuid_bytes(0x4a);
    let canonical = ServerInstant::from_unix_micros(now_micros());
    let repository = SqlxCountedExposureRepository::new(runtime.clone());
    let mut transaction = runtime.begin().await?;
    insert_counted_event(&mut transaction, event_id, &fixture, canonical).await?;
    let outcome = repository
        .persist_on(
            &mut transaction,
            persist_command(
                &fixture,
                event_id,
                canonical,
                ExperimentAssignmentVariant::Guided,
            )?,
        )
        .await?;
    transaction.commit().await?;
    assert!(matches!(
        outcome,
        PersistCountedExposureOutcome::Inserted(_)
    ));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn exposure_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("exposure_errors").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.counted_exposures CASCADE")
        .execute(&pool)
        .await
        .context("drop counted-exposures table to force unavailable")?;
    let repository = SqlxCountedExposureRepository::new(pool);
    let loaded = repository
        .load_language_profile_onboarding_exposure(ProductUserId::from_bytes(uuid_bytes(0x51)))
        .await;
    assert_eq!(loaded, Err(CountedExposureRepositoryError::Unavailable));
    assert_redacted_error(CountedExposureRepositoryError::Unavailable);
    assert_redacted_error(CountedExposureRepositoryError::CorruptStoredState);
    assert_redacted_error(CountedExposureRepositoryError::Conflict);
    assert_redacted_error(CountedExposureRepositoryError::InvalidInput);

    db.cleanup().await?;
    Ok(())
}
