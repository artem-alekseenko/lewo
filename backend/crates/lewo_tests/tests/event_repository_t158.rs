//! T158 SQLx event ingestion/replay repository regressions.
//!
//! Production composition registration remains T160. Including the exact source
//! files here compiles and exercises T158 without wiring neighboring event-ingestion
//! application services.

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use shared_kernel::{ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) use onboarding::application::ClientPlatform;
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::{
            ExperimentAssignmentId, ExperimentAssignmentVariant,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
        };
    }
}

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::*;
    }
}

mod timing_anchor {
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    pub struct TimingAnchorId([u8; 16]);

    impl TimingAnchorId {
        #[must_use]
        pub const fn from_bytes(bytes: [u8; 16]) -> Self {
            Self(bytes)
        }

        #[must_use]
        pub const fn as_bytes(self) -> [u8; 16] {
            self.0
        }
    }

    impl std::fmt::Debug for TimingAnchorId {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("TimingAnchorId([REDACTED])")
        }
    }
}

#[path = "../../onboarding/src/infrastructure/crypto/event_digest.rs"]
#[allow(dead_code)]
pub(crate) mod event_digest;

mod infrastructure {
    pub(crate) mod crypto {
        pub(crate) use crate::event_digest;
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/event_repository.rs"]
mod event_repository;

use application::ClientPlatform;
use domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId,
};
use event_repository::{
    EventIngestionResult, EventRepositoryError, IngestOnboardingEventOutcome, OnboardingEventId,
    PersistOnboardingEvent, SqlxEventRepository,
};
use infrastructure::crypto::event_digest::{
    ActiveEventDigestKey, CanonicalEventBody, CanonicalEventEnvelope, CanonicalEventPayload,
    EVENT_DIGEST_ENCODING_VERSION, EventDigest, EventDigestKeyMaterial, EventDigestKeyPurpose,
    EventDigestKeyRing,
};

const DAY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;

#[derive(Clone)]
struct FixedClock(ServerInstant);

impl ServerClock for FixedClock {
    fn now(&self) -> ServerInstant {
        self.0
    }
}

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

fn event_digest(now: i64) -> EventDigest {
    let material = EventDigestKeyMaterial::new(
        EventDigestKeyPurpose::event_digest(),
        EVENT_DIGEST_ENCODING_VERSION,
        vec![0x5a; 32],
    )
    .expect("test digest material");
    let active = ActiveEventDigestKey::new(
        material,
        ServerInstant::from_unix_micros(now - DAY_MICROS),
        ServerInstant::from_unix_micros(now + 30 * DAY_MICROS),
        ServerInstant::from_unix_micros(now + 130 * DAY_MICROS),
    )
    .expect("active digest key");
    EventDigest::new(
        EventDigestKeyRing::new(active, Vec::new()).expect("test key ring"),
        Arc::new(FixedClock(ServerInstant::from_unix_micros(now))),
    )
}

fn schema() -> SchemaVersion {
    SchemaVersion::new("1").expect("schema")
}

fn started_payload(
    session: [u8; 16],
    document: [u8; 16],
    correlation: [u8; 16],
    operation: [u8; 16],
    occurred_at: i64,
    application_version: &str,
) -> CanonicalEventPayload {
    let envelope = CanonicalEventEnvelope::new(
        schema(),
        ServerInstant::from_unix_micros(occurred_at),
        OnboardingSessionId::from_bytes(session),
        ClientPlatform::Web,
        application_version,
        ScreenDocumentId::from_bytes(document),
        CorrelationId::from_bytes(correlation),
    )
    .expect("envelope");
    CanonicalEventPayload::new(
        envelope,
        Some(OperationId::from_bytes(operation)),
        None,
        CanonicalEventBody::OnboardingStarted,
    )
    .expect("started payload")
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

fn assert_redacted_error(error: EventRepositoryError) {
    let rendered = format!("{error:?} {error}");
    let lower = rendered.to_ascii_lowercase();
    assert!(!lower.contains("postgres"));
    assert!(!lower.contains("password"));
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/event_repository.rs"),
    )?)
}

#[test]
fn event_repository_source_uses_event_digest_and_owning_table() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("onboarding.onboarding_event_ingestions"),
        "event adapter must query the owning event-ingestion table"
    );
    assert!(
        source.contains("eventdigest"),
        "event adapter must use the event digest"
    );
    assert!(
        source.contains("detect_retry"),
        "event adapter must classify exact retry versus changed payload"
    );
    assert!(
        !source.contains("update onboarding.onboarding_event_ingestions"),
        "event adapter must not UPDATE ingested events"
    );
    assert!(
        !source.contains("language_profile."),
        "onboarding event adapter must not read private language_profile tables"
    );
    Ok(())
}

#[tokio::test]
async fn event_repository_inserts_recorded_started_event_with_digest() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_insert").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x11);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x12));
    let correlation = uuid_bytes(0x13);
    let document = uuid_bytes(0x14);
    let operation = uuid_bytes(0x15);
    let event_id = OnboardingEventId::from_bytes(uuid_bytes(0x16));
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    let repository = SqlxEventRepository::new(pool.clone(), event_digest(now));
    let payload = started_payload(session, document, correlation, operation, now, "1.0.0");

    let outcome = repository
        .ingest(PersistOnboardingEvent::recorded(
            event_id,
            owner,
            payload,
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert!(matches!(outcome, IngestOnboardingEventOutcome::Inserted(_)));
    let stored = outcome.stored_event();
    assert_eq!(stored.event_id(), event_id);
    assert_eq!(stored.product_user_id(), owner);
    assert_eq!(stored.ingestion_result(), EventIngestionResult::Recorded);
    assert_eq!(stored.diagnostic_reason(), None);
    assert_eq!(stored.canonical_exposure_at(), None);
    assert_eq!(stored.received_at(), ServerInstant::from_unix_micros(now));
    assert_eq!(stored.digest().digest_bytes().len(), 32);

    let loaded = repository
        .load(event_id, owner)
        .await?
        .expect("stored event");
    assert_eq!(loaded.ingestion_result(), EventIngestionResult::Recorded);
    assert_eq!(loaded.digest(), stored.digest());

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_repository_exact_retry_replays_original_result() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_retry").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x21);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x22));
    let correlation = uuid_bytes(0x23);
    let document = uuid_bytes(0x24);
    let operation = uuid_bytes(0x25);
    let event_id = OnboardingEventId::from_bytes(uuid_bytes(0x26));
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    let repository = SqlxEventRepository::new(pool.clone(), event_digest(now));
    let payload = started_payload(session, document, correlation, operation, now, "1.0.0");
    let command = PersistOnboardingEvent::recorded(
        event_id,
        owner,
        payload,
        ServerInstant::from_unix_micros(now),
    )?;
    let first = repository.ingest(command.clone()).await?;
    assert!(matches!(first, IngestOnboardingEventOutcome::Inserted(_)));
    let first_received = first.stored_event().received_at();
    let first_digest = first.stored_event().digest().clone();

    let retry = repository.ingest(command).await?;
    assert!(matches!(retry, IngestOnboardingEventOutcome::ExactRetry(_)));
    assert_eq!(
        retry.stored_event().ingestion_result(),
        EventIngestionResult::Recorded
    );
    assert_eq!(retry.stored_event().received_at(), first_received);
    assert_eq!(retry.stored_event().digest(), &first_digest);

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_repository_changed_payload_preserves_first_row() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_reuse").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x31);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x32));
    let correlation = uuid_bytes(0x33);
    let document = uuid_bytes(0x34);
    let operation = uuid_bytes(0x35);
    let event_id = OnboardingEventId::from_bytes(uuid_bytes(0x36));
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    let repository = SqlxEventRepository::new(pool.clone(), event_digest(now));
    let original = started_payload(session, document, correlation, operation, now, "1.0.0");
    let first = repository
        .ingest(PersistOnboardingEvent::recorded(
            event_id,
            owner,
            original,
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    let first_hmac = first.stored_event().digest().digest_bytes().to_vec();
    let first_received = first.stored_event().received_at();

    let changed = started_payload(session, document, correlation, operation, now, "1.0.1");
    let reused = repository
        .ingest(PersistOnboardingEvent::recorded(
            event_id,
            owner,
            changed,
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert!(matches!(
        reused,
        IngestOnboardingEventOutcome::IdentifierReused { .. }
    ));
    assert_eq!(
        reused.stored_event().ingestion_result(),
        EventIngestionResult::Recorded
    );
    assert_eq!(reused.stored_event().received_at(), first_received);
    assert_eq!(
        reused.stored_event().digest().digest_bytes().as_slice(),
        first_hmac.as_slice()
    );

    let stored_version: String = sqlx::query_scalar(
        "SELECT application_version FROM onboarding.onboarding_event_ingestions
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id.as_bytes()))
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored_version, "1.0.0");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_repository_hides_other_owner_event() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_owner").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x41);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x42));
    let other = ProductUserId::from_bytes(uuid_bytes(0x43));
    let correlation = uuid_bytes(0x44);
    let document = uuid_bytes(0x45);
    let operation = uuid_bytes(0x46);
    let event_id = OnboardingEventId::from_bytes(uuid_bytes(0x47));
    seed_session_and_draft(&pool, session, owner, correlation, document, operation).await?;
    let repository = SqlxEventRepository::new(pool.clone(), event_digest(now));
    let payload = started_payload(session, document, correlation, operation, now, "1.0.0");
    repository
        .ingest(PersistOnboardingEvent::recorded(
            event_id,
            owner,
            payload.clone(),
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;

    assert_eq!(
        repository
            .ingest(PersistOnboardingEvent::recorded(
                event_id,
                other,
                payload,
                ServerInstant::from_unix_micros(now),
            )?)
            .await,
        Err(EventRepositoryError::NotFound)
    );
    assert_eq!(repository.load(event_id, other).await?, None);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_repository_persists_diagnostic_only_and_runtime_role() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_role").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let now = now_micros();
    let session = uuid_bytes(0x51);
    let owner = ProductUserId::from_bytes(uuid_bytes(0x52));
    let correlation = uuid_bytes(0x53);
    let document = uuid_bytes(0x54);
    let operation = uuid_bytes(0x55);
    let event_id = OnboardingEventId::from_bytes(uuid_bytes(0x56));
    seed_session_and_draft(&admin, session, owner, correlation, document, operation).await?;
    let runtime = onboarding_runtime_role_pool(&db).await?;
    let current_user: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await?;
    assert_eq!(current_user, "lewo_onboarding");
    let can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_event_ingestions',
            'INSERT')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(can_insert);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(
            current_user,
            'onboarding.onboarding_event_ingestions',
            'UPDATE')",
    )
    .fetch_one(&runtime)
    .await?;
    assert!(
        !can_update,
        "lewo_onboarding must not UPDATE ingested events"
    );

    let repository = SqlxEventRepository::new(runtime, event_digest(now));
    let payload = started_payload(session, document, correlation, operation, now, "1.0.0");
    let outcome = repository
        .ingest(PersistOnboardingEvent::diagnostic_only(
            event_id,
            owner,
            payload,
            "anchor_invalid".to_owned(),
            None,
            ServerInstant::from_unix_micros(now),
        )?)
        .await?;
    assert!(matches!(outcome, IngestOnboardingEventOutcome::Inserted(_)));
    assert_eq!(
        outcome.stored_event().ingestion_result(),
        EventIngestionResult::DiagnosticOnly
    );
    assert_eq!(
        outcome.stored_event().diagnostic_reason(),
        Some("anchor_invalid")
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_repository_errors_are_credential_safe() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("event_repo_errors").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    sqlx::query("DROP TABLE onboarding.onboarding_event_ingestions CASCADE")
        .execute(&pool)
        .await
        .context("drop event table to force unavailable")?;
    let now = now_micros();
    let repository = SqlxEventRepository::new(pool, event_digest(now));
    let loaded = repository
        .load(
            OnboardingEventId::from_bytes(uuid_bytes(0x61)),
            ProductUserId::from_bytes(uuid_bytes(0x62)),
        )
        .await;
    assert_eq!(loaded, Err(EventRepositoryError::Unavailable));
    assert_redacted_error(EventRepositoryError::Unavailable);
    assert_redacted_error(EventRepositoryError::CorruptStoredState);
    assert_redacted_error(EventRepositoryError::Conflict);
    assert_redacted_error(EventRepositoryError::NotFound);
    assert_redacted_error(EventRepositoryError::DigestUnavailable);

    db.cleanup().await?;
    Ok(())
}
