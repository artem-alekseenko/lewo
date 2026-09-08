//! T159 SQLx product-fact repository regressions.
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

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::*;
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/product_fact_repository.rs"]
mod product_fact_repository;

use domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};
use product_fact_repository::{
    PersistProductFact, PersistProductFactOutcome, ProductFactRepositoryError, ProductFactType,
    SqlxProductFactRepository, product_fact_natural_key_digest,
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

async fn seed_session_and_draft(
    pool: &PgPool,
    session: [u8; 16],
    owner: ProductUserId,
    correlation: [u8; 16],
    document: [u8; 16],
    operation: [u8; 16],
) -> Result<()> {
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
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            capabilities_digest, capability_rule_version, resolution_state, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid,
                 decode(repeat('11', 32), 'hex'), 'v1', 'draft', clock_timestamp())",
    )
    .bind(uuid_text(&document))
    .bind(uuid_text(&session))
    .bind(uuid_text(owner.as_bytes()))
    .bind(uuid_text(&operation))
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed draft document")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn seed_recorded_event(
    pool: &PgPool,
    event_id: [u8; 16],
    owner: ProductUserId,
    session: [u8; 16],
    document: [u8; 16],
    operation: [u8; 16],
    correlation: [u8; 16],
    event_type: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO onboarding.onboarding_event_ingestions(
            event_id, product_user_id, onboarding_session_id, document_id, operation_id,
            event_type, schema_version, correlation_id, platform, application_version,
            canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
            occurred_at, received_at, ingestion_result, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6, 1, $7::uuid,
                 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                 clock_timestamp(), clock_timestamp(), 'recorded', clock_timestamp())",
    )
    .bind(uuid_text(&event_id))
    .bind(uuid_text(owner.as_bytes()))
    .bind(uuid_text(&session))
    .bind(uuid_text(&document))
    .bind(uuid_text(&operation))
    .bind(event_type)
    .bind(uuid_text(&correlation))
    .execute(pool)
    .await
    .context("seed recorded event")?;
    Ok(())
}

fn assert_redacted_error(error: ProductFactRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/product_fact_repository.rs"),
    )?)
}

#[test]
fn product_fact_repository_source_uses_owning_table_and_unkeyed_digest() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.onboarding_product_facts"),
        "product-fact adapter must query the owning product-facts table"
    );
    assert!(
        source.contains("sha256"),
        "product-fact adapter must compute the unkeyed natural-key digest"
    );
    assert!(
        source.contains("on conflict (fact_type, natural_key_digest)"),
        "product-fact adapter must replay on the typed natural key"
    );
    assert!(
        source.contains("from onboarding.onboarding_event_ingestions"),
        "product-fact insert must select a matching source event row"
    );
    assert!(
        source.contains("source.product_user_id = $3::uuid"),
        "product-fact insert must require the source event owner"
    );
    assert!(
        !source.contains("update onboarding.onboarding_product_facts"),
        "product-fact adapter must not UPDATE stored facts"
    );
    assert!(
        !source.contains("language_profile."),
        "onboarding product-fact adapter must not read private language_profile tables"
    );
    Ok(())
}

#[test]
fn product_fact_natural_key_is_versioned_length_prefixed_and_typed() -> Result<()> {
    let session = OnboardingSessionId::from_bytes(uuid_bytes(0x11));
    let other_session = OnboardingSessionId::from_bytes(uuid_bytes(0x12));
    let document = ScreenDocumentId::from_bytes(uuid_bytes(0x21));
    let operation = OperationId::from_bytes(uuid_bytes(0x31));
    let event = uuid_bytes(0x41);
    let other_event = uuid_bytes(0x42);

    let start = product_fact_natural_key_digest(
        ProductFactType::Start,
        event,
        Some(session),
        None,
        None,
        None,
    )?;
    let start_again = product_fact_natural_key_digest(
        ProductFactType::Start,
        other_event,
        Some(session),
        None,
        None,
        None,
    )?;
    assert_eq!(
        start, start_again,
        "start uniqueness is session/type, not event"
    );
    assert_eq!(start.len(), 32);

    let exit = product_fact_natural_key_digest(
        ProductFactType::Exit,
        event,
        Some(session),
        None,
        None,
        None,
    )?;
    assert_ne!(start, exit, "start and exit of one session remain distinct");

    let other_start = product_fact_natural_key_digest(
        ProductFactType::Start,
        event,
        Some(other_session),
        None,
        None,
        None,
    )?;
    assert_ne!(start, other_start);

    let validation = product_fact_natural_key_digest(
        ProductFactType::Validation,
        event,
        Some(session),
        None,
        None,
        None,
    )?;
    let other_validation = product_fact_natural_key_digest(
        ProductFactType::Validation,
        other_event,
        Some(session),
        None,
        None,
        None,
    )?;
    assert_ne!(
        validation, other_validation,
        "validation attempts remain distinct by event ID"
    );

    let fallback = product_fact_natural_key_digest(
        ProductFactType::Fallback,
        event,
        Some(session),
        Some(document),
        None,
        None,
    )?;
    let fallback_again = product_fact_natural_key_digest(
        ProductFactType::Fallback,
        other_event,
        Some(session),
        Some(document),
        None,
        None,
    )?;
    assert_eq!(fallback, fallback_again);

    let sync_ab = product_fact_natural_key_digest(
        ProductFactType::SyncFailure,
        event,
        None,
        None,
        Some(operation),
        Some("ab"),
    )?;
    let sync_a = product_fact_natural_key_digest(
        ProductFactType::SyncFailure,
        event,
        None,
        None,
        Some(operation),
        Some("a"),
    )?;
    assert_ne!(
        sync_ab, sync_a,
        "u32 big-endian length prefixes keep sync result identity"
    );
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_inserts_and_loads_session_start() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_start").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x11);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x12));
    let correlation = uuid_bytes(0x13);
    let document = uuid_bytes(0x14);
    let operation = uuid_bytes(0x15);
    let event_id = uuid_bytes(0x16);
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    seed_recorded_event(
        &pool,
        event_id,
        owner,
        session,
        document,
        operation,
        correlation,
        "onboarding_started",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool);
    let outcome = repository
        .persist(PersistProductFact::start(
            event_id,
            owner,
            OnboardingSessionId::from_bytes(session),
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert!(matches!(outcome, PersistProductFactOutcome::Inserted(_)));
    let stored = outcome.stored_fact();
    assert_eq!(stored.fact_type(), ProductFactType::Start);
    assert_eq!(stored.product_user_id(), owner);
    assert_eq!(stored.event_id(), event_id);
    assert_eq!(stored.natural_key_digest().len(), 32);

    let loaded = repository
        .load_start(OnboardingSessionId::from_bytes(session), owner)
        .await?
        .expect("stored start");
    assert_eq!(loaded.fact_id(), stored.fact_id());
    assert_eq!(loaded.natural_key_digest(), stored.natural_key_digest());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_start_retry_returns_existing_without_overwrite() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_retry").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x21);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x22));
    let correlation = uuid_bytes(0x23);
    let document = uuid_bytes(0x24);
    let operation = uuid_bytes(0x25);
    let first_event = uuid_bytes(0x26);
    let retry_event = uuid_bytes(0x27);
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    seed_recorded_event(
        &pool,
        first_event,
        owner,
        session,
        document,
        operation,
        correlation,
        "onboarding_started",
    )
    .await?;
    seed_recorded_event(
        &pool,
        retry_event,
        owner,
        session,
        document,
        operation,
        correlation,
        "onboarding_started",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool.clone());
    let first = repository
        .persist(PersistProductFact::start(
            first_event,
            owner,
            OnboardingSessionId::from_bytes(session),
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert!(matches!(first, PersistProductFactOutcome::Inserted(_)));
    let original_id = first.stored_fact().fact_id();
    let original_received = first.stored_fact().received_at();

    let retry = repository
        .persist(PersistProductFact::start(
            retry_event,
            owner,
            OnboardingSessionId::from_bytes(session),
            ServerInstant::from_unix_micros(now + 1_000),
        )?)
        .await?;
    assert!(matches!(
        retry,
        PersistProductFactOutcome::AlreadyPresent(_)
    ));
    assert_eq!(retry.stored_fact().fact_id(), original_id);
    assert_eq!(retry.stored_fact().event_id(), first_event);
    assert_eq!(retry.stored_fact().received_at(), original_received);

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts
          WHERE onboarding_session_id = $1::uuid
            AND fact_type = 'start'",
    )
    .bind(uuid_text(&session))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_validation_attempts_remain_distinct() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_valid").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x31);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x32));
    let correlation = uuid_bytes(0x33);
    let document = uuid_bytes(0x34);
    let operation = uuid_bytes(0x35);
    let first_event = uuid_bytes(0x36);
    let second_event = uuid_bytes(0x37);
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    seed_recorded_event(
        &pool,
        first_event,
        owner,
        session,
        document,
        operation,
        correlation,
        "validation_error",
    )
    .await?;
    seed_recorded_event(
        &pool,
        second_event,
        owner,
        session,
        document,
        operation,
        correlation,
        "validation_error",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool.clone());
    let first = repository
        .persist(PersistProductFact::validation(
            first_event,
            owner,
            Some(OnboardingSessionId::from_bytes(session)),
            ServerInstant::from_unix_micros(now),
            Some("required_field".to_owned()),
        )?)
        .await?;
    let second = repository
        .persist(PersistProductFact::validation(
            second_event,
            owner,
            Some(OnboardingSessionId::from_bytes(session)),
            ServerInstant::from_unix_micros(now),
            Some("required_field".to_owned()),
        )?)
        .await?;
    assert!(matches!(first, PersistProductFactOutcome::Inserted(_)));
    assert!(matches!(second, PersistProductFactOutcome::Inserted(_)));
    assert_ne!(
        first.stored_fact().fact_id(),
        second.stored_fact().fact_id()
    );

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts
          WHERE product_user_id = $1::uuid
            AND fact_type = 'validation'",
    )
    .bind(uuid_text(owner.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 2);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_fallback_and_sync_natural_keys() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_keys").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x41);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x42));
    let correlation = uuid_bytes(0x43);
    let document = uuid_bytes(0x44);
    let operation = uuid_bytes(0x45);
    let fallback_event = uuid_bytes(0x46);
    let fallback_retry = uuid_bytes(0x47);
    let sync_event = uuid_bytes(0x48);
    let sync_other = uuid_bytes(0x49);
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    for (event, event_type) in [
        (fallback_event, "safe_fallback_rendered"),
        (fallback_retry, "safe_fallback_rendered"),
        (sync_event, "synchronization_failed"),
        (sync_other, "synchronization_failed"),
    ] {
        seed_recorded_event(
            &pool,
            event,
            owner,
            session,
            document,
            operation,
            correlation,
            event_type,
        )
        .await?;
    }
    let repository = SqlxProductFactRepository::new(pool.clone());
    let first_fallback = repository
        .persist(PersistProductFact::fallback(
            fallback_event,
            owner,
            OnboardingSessionId::from_bytes(session),
            ScreenDocumentId::from_bytes(document),
            ServerInstant::from_unix_micros(now),
            Some("capability_unavailable".to_owned()),
        )?)
        .await?;
    assert!(matches!(
        first_fallback,
        PersistProductFactOutcome::Inserted(_)
    ));
    let retry_fallback = repository
        .persist(PersistProductFact::fallback(
            fallback_retry,
            owner,
            OnboardingSessionId::from_bytes(session),
            ScreenDocumentId::from_bytes(document),
            ServerInstant::from_unix_micros(now),
            Some("capability_unavailable".to_owned()),
        )?)
        .await?;
    assert!(matches!(
        retry_fallback,
        PersistProductFactOutcome::AlreadyPresent(_)
    ));
    assert_eq!(
        retry_fallback.stored_fact().fact_id(),
        first_fallback.stored_fact().fact_id()
    );

    let first_sync = repository
        .persist(PersistProductFact::sync_failure(
            sync_event,
            owner,
            OperationId::from_bytes(operation),
            ServerInstant::from_unix_micros(now),
            "account_access_unavailable".to_owned(),
        )?)
        .await?;
    assert!(matches!(first_sync, PersistProductFactOutcome::Inserted(_)));
    let other_sync = repository
        .persist(PersistProductFact::sync_failure(
            sync_other,
            owner,
            OperationId::from_bytes(operation),
            ServerInstant::from_unix_micros(now),
            "version_conflict".to_owned(),
        )?)
        .await?;
    assert!(matches!(other_sync, PersistProductFactOutcome::Inserted(_)));
    assert_ne!(
        first_sync.stored_fact().fact_id(),
        other_sync.stored_fact().fact_id()
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_hides_other_owner_session_start() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_owner").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x51);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x52));
    let other = ProductUserId::from_bytes(uuid_bytes(0x53));
    let correlation = uuid_bytes(0x54);
    let document = uuid_bytes(0x55);
    let operation = uuid_bytes(0x56);
    let event_id = uuid_bytes(0x57);
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    seed_recorded_event(
        &pool,
        event_id,
        owner,
        session,
        document,
        operation,
        correlation,
        "onboarding_started",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool);
    repository
        .persist(PersistProductFact::start(
            event_id,
            owner,
            OnboardingSessionId::from_bytes(session),
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert_eq!(
        repository
            .load_start(OnboardingSessionId::from_bytes(session), other)
            .await?,
        None
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_persists_through_onboarding_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_role").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x61);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x62));
    let correlation = uuid_bytes(0x63);
    let document = uuid_bytes(0x64);
    let operation = uuid_bytes(0x65);
    let event_id = uuid_bytes(0x66);
    seed_session_and_draft(&admin, session, owner, correlation, document, operation).await?;
    seed_recorded_event(
        &admin,
        event_id,
        owner,
        session,
        document,
        operation,
        correlation,
        "onboarding_exited",
    )
    .await?;
    let runtime = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_product_facts',
            'INSERT')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_product_facts',
            'UPDATE')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(!can_update, "lewo_onboarding must not UPDATE product facts");

    let repository = SqlxProductFactRepository::new(runtime);
    let outcome = repository
        .persist(PersistProductFact::exit(
            event_id,
            owner,
            OnboardingSessionId::from_bytes(session),
            ServerInstant::from_unix_micros(now),
            Some("user_dismissed".to_owned()),
        )?)
        .await?;
    assert!(matches!(outcome, PersistProductFactOutcome::Inserted(_)));
    assert_eq!(
        outcome.stored_fact().bounded_reason(),
        Some("user_dismissed")
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_rejects_cross_owner_source_event() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("product_fact_cross_owner")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let owner_session = uuid_bytes(0x81);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x82));
    let owner_correlation = uuid_bytes(0x83);
    let owner_document = uuid_bytes(0x84);
    let owner_operation = uuid_bytes(0x85);
    let owner_event = uuid_bytes(0x86);
    let other_session = uuid_bytes(0x87);
    let other = ProductUserId::from_bytes(uuid_bytes(0x88));
    let other_correlation = uuid_bytes(0x89);
    let other_document = uuid_bytes(0x8a);
    let other_operation = uuid_bytes(0x8b);
    seed_session_and_draft(
        &pool,
        owner_session,
        owner,
        owner_correlation,
        owner_document,
        owner_operation,
    )
    .await?;
    seed_session_and_draft(
        &pool,
        other_session,
        other,
        other_correlation,
        other_document,
        other_operation,
    )
    .await?;
    seed_recorded_event(
        &pool,
        owner_event,
        owner,
        owner_session,
        owner_document,
        owner_operation,
        owner_correlation,
        "onboarding_started",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool.clone());
    let outcome = repository
        .persist(PersistProductFact::start(
            owner_event,
            other,
            OnboardingSessionId::from_bytes(other_session),
            ServerInstant::from_unix_micros(now),
        )?)
        .await;
    assert_eq!(outcome, Err(ProductFactRepositoryError::Conflict));
    assert_redacted_error(ProductFactRepositoryError::Conflict);

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts")
            .fetch_one(&pool)
            .await?;
    assert_eq!(count, 0, "cross-owner source event must not create a fact");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_rejects_mismatched_source_event_session() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("product_fact_event_session")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let owner = ProductUserId::from_bytes(uuid_bytes(0x91));
    let event_session = uuid_bytes(0x92);
    let event_correlation = uuid_bytes(0x93);
    let event_document = uuid_bytes(0x94);
    let event_operation = uuid_bytes(0x95);
    let event_id = uuid_bytes(0x96);
    let other_session = uuid_bytes(0x97);
    let other_correlation = uuid_bytes(0x98);
    let other_document = uuid_bytes(0x99);
    let other_operation = uuid_bytes(0x9a);
    seed_session_and_draft(
        &pool,
        event_session,
        owner,
        event_correlation,
        event_document,
        event_operation,
    )
    .await?;
    seed_session_and_draft(
        &pool,
        other_session,
        owner,
        other_correlation,
        other_document,
        other_operation,
    )
    .await?;
    seed_recorded_event(
        &pool,
        event_id,
        owner,
        event_session,
        event_document,
        event_operation,
        event_correlation,
        "onboarding_started",
    )
    .await?;
    let repository = SqlxProductFactRepository::new(pool.clone());
    let outcome = repository
        .persist(PersistProductFact::start(
            event_id,
            owner,
            OnboardingSessionId::from_bytes(other_session),
            ServerInstant::from_unix_micros(now),
        )?)
        .await;
    assert_eq!(outcome, Err(ProductFactRepositoryError::Conflict));

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts")
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        count, 0,
        "mismatched source event session must not create a fact"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn product_fact_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("product_fact_errors").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.onboarding_product_facts CASCADE")
        .execute(&pool)
        .await
        .context("drop product-fact table to force unavailable")?;
    let repository = SqlxProductFactRepository::new(pool);
    let loaded = repository
        .load_start(
            OnboardingSessionId::from_bytes(uuid_bytes(0x71)),
            ProductUserId::from_bytes(uuid_bytes(0x72)),
        )
        .await;
    assert_eq!(loaded, Err(ProductFactRepositoryError::Unavailable));
    assert_redacted_error(ProductFactRepositoryError::Unavailable);
    assert_redacted_error(ProductFactRepositoryError::CorruptStoredState);
    assert_redacted_error(ProductFactRepositoryError::Conflict);
    assert_redacted_error(ProductFactRepositoryError::InvalidInput);

    db.cleanup().await?;
    Ok(())
}
