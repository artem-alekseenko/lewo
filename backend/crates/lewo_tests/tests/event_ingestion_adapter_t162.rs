//! T162 SQLx event-ingestion adapter regressions for counted timing-mode replay.
//!
//! Exact retries must reconstruct `offline_anchored` from the counted-exposure row
//! (FR-EXP-011, FM-EXP-002). Production composition remains T160/T163.

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use onboarding::application::ingest_onboarding_event::{
    ClassifiedOnboardingEventPersist, CountedExposureTimingMode, IngestOnboardingEventCommand,
    IngestOnboardingEventPersistOutcome, IngestedEventEnvelope, IngestedExperimentContext,
    IngestedOnboardingEventBody, IngestedOnboardingEventId, IngestedTimingEvidence,
    IssuedDocumentTimingContext, OnboardingEventIngestionRepository,
    PersistedOnboardingEventResult,
};
use onboarding::application::negotiate_screen_document::ClientPlatform;
use onboarding::application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId,
};
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::{IsolatedDatabase, PostgresTestEnv};

mod application {
    pub(crate) use onboarding::application::ClientPlatform;
    pub(crate) mod audit_policy {
        pub(crate) use onboarding::application::audit_policy::*;
    }
    pub(crate) mod ingest_onboarding_event {
        pub(crate) use onboarding::application::ingest_onboarding_event::*;
    }
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::*;
        pub(crate) mod onboarding_audit {
            pub(crate) use onboarding::application::ports::onboarding_audit::*;
        }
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
mod event_digest;

#[path = "../../onboarding/src/infrastructure/repositories/event_repository.rs"]
mod event_repository;

#[path = "../../onboarding/src/infrastructure/repositories/exposure_repository.rs"]
mod exposure_repository;

#[path = "../../onboarding/src/infrastructure/repositories/product_fact_repository.rs"]
mod product_fact_repository;

mod infrastructure {
    pub(crate) mod crypto {
        pub(crate) use crate::event_digest;
        pub(crate) mod timing_anchor {
            pub(crate) use crate::timing_anchor::*;
        }
    }
    pub(crate) mod repositories {
        pub(crate) use crate::event_repository;
        pub(crate) use crate::exposure_repository;
        pub(crate) use crate::product_fact_repository;
    }
}

#[path = "../../onboarding/src/infrastructure/repositories/event_ingestion_adapter.rs"]
mod event_ingestion_adapter;

use event_digest::{
    ActiveEventDigestKey, EVENT_DIGEST_ENCODING_VERSION, EventDigest, EventDigestKeyMaterial,
    EventDigestKeyPurpose, EventDigestKeyRing,
};
use event_ingestion_adapter::SqlxOnboardingEventIngestion;
use event_repository::SqlxEventRepository;
use exposure_repository::SqlxCountedExposureRepository;
use product_fact_repository::SqlxProductFactRepository;

const DAY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const HOUR_MICROS: i64 = 60 * 60 * 1_000_000;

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

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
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

struct RenderFixture {
    owner: ProductUserId,
    session: [u8; 16],
    document: [u8; 16],
    assignment: [u8; 16],
    correlation: [u8; 16],
    operation: [u8; 16],
    binding: [u8; 16],
}

async fn seed_render_fixture(pool: &PgPool, seed: u8) -> Result<RenderFixture> {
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
    Ok(RenderFixture {
        owner,
        session,
        document,
        assignment,
        correlation,
        operation,
        binding,
    })
}

fn rendered_command(
    fixture: &RenderFixture,
    event_id: [u8; 16],
    occurred_at: ServerInstant,
) -> IngestOnboardingEventCommand {
    let envelope = IngestedEventEnvelope::new(
        IngestedOnboardingEventId::from_bytes(event_id),
        SchemaVersion::new("1").expect("schema"),
        occurred_at,
        OnboardingSessionId::from_bytes(fixture.session),
        ClientPlatform::Web,
        "1.0.0",
        ScreenDocumentId::from_bytes(fixture.document),
        CorrelationId::from_bytes(fixture.correlation),
    )
    .expect("envelope");
    let body = IngestedOnboardingEventBody::ExperimentVariantRendered {
        operation_id: OperationId::from_bytes(fixture.operation),
        experiment: IngestedExperimentContext::new(
            ExperimentAssignmentId::from_bytes(fixture.assignment),
            ExperimentAssignmentVariant::Guided,
        ),
        timing: IngestedTimingEvidence::Elapsed {
            milliseconds: 60_000,
        },
        anchor_id: uuid_bytes(0x71),
        timing_token: "header.payload.offline-anchor-signature".into(),
        issued_document: IssuedDocumentTimingContext::new(
            AccountBindingId::try_from_persisted_uuid_bytes(fixture.binding).expect("binding"),
            ServerInstant::from_unix_micros(occurred_at.as_unix_micros() + HOUR_MICROS),
            1,
        ),
    };
    IngestOnboardingEventCommand::new(fixture.owner, envelope, body).expect("command")
}

fn adapter(pool: PgPool, now: i64) -> SqlxOnboardingEventIngestion {
    SqlxOnboardingEventIngestion::new(
        SqlxEventRepository::new(pool.clone(), event_digest(now)),
        SqlxProductFactRepository::new(pool.clone()),
        SqlxCountedExposureRepository::new(pool.clone()),
        pool,
    )
}

fn adapter_source() -> Result<String> {
    Ok(std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../onboarding/src/infrastructure/repositories/event_ingestion_adapter.rs"),
    )?)
}

#[test]
fn event_ingestion_adapter_source_reloads_counted_timing_mode() -> Result<()> {
    let source = adapter_source()?.to_ascii_lowercase();
    assert!(
        source.contains("load_by_event_id_on"),
        "adapter must reload counted timing mode from the exposure row"
    );
    assert!(
        !source.contains("timing_mode: countedexposuretimingmode::onlinereceived"),
        "adapter must not hardcode online_received for every counted replay"
    );
    Ok(())
}

#[tokio::test]
async fn event_ingestion_adapter_offline_exact_retry_preserves_offline_anchored() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("ingest_adapter_offline_retry")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let fixture = seed_render_fixture(&pool, 0x21).await?;
    let event_id = uuid_bytes(0x2a);
    let received_at = ServerInstant::from_unix_micros(now);
    let canonical_exposure_at = ServerInstant::from_unix_micros(now - HOUR_MICROS);
    let command = rendered_command(&fixture, event_id, received_at);
    let ingestion = adapter(pool.clone(), now);

    let first = ingestion
        .ingest(ClassifiedOnboardingEventPersist::new(
            command.clone(),
            PersistedOnboardingEventResult::Counted {
                canonical_exposure_at,
                timing_mode: CountedExposureTimingMode::OfflineAnchored,
            },
            received_at,
        ))
        .await?;
    let IngestOnboardingEventPersistOutcome::Inserted(first_stored) = first else {
        panic!("expected first counted insert, got {first:?}");
    };
    assert_eq!(
        first_stored.result(),
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            timing_mode: CountedExposureTimingMode::OfflineAnchored,
        }
    );

    let retry = ingestion
        .ingest(ClassifiedOnboardingEventPersist::new(
            command,
            PersistedOnboardingEventResult::Recorded,
            ServerInstant::from_unix_micros(now + 1_000),
        ))
        .await?;
    let IngestOnboardingEventPersistOutcome::ExactRetry(retry_stored) = retry else {
        panic!("expected exact retry of counted offline exposure, got {retry:?}");
    };
    assert_eq!(
        retry_stored.result(),
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            timing_mode: CountedExposureTimingMode::OfflineAnchored,
        }
    );
    assert_eq!(retry_stored.received_at(), first_stored.received_at());

    let stored_mode: String = sqlx::query_scalar(
        "SELECT timing_mode FROM onboarding.counted_exposures WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id))
    .fetch_one(&pool)
    .await?;
    assert_eq!(stored_mode, "offline_anchored");

    let event_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id))
    .fetch_one(&pool)
    .await?;
    assert_eq!(event_count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn event_ingestion_adapter_online_exact_retry_preserves_online_received() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("ingest_adapter_online_retry")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let now = now_micros();
    let fixture = seed_render_fixture(&pool, 0x31).await?;
    let event_id = uuid_bytes(0x3a);
    let received_at = ServerInstant::from_unix_micros(now);
    let command = rendered_command(&fixture, event_id, received_at);
    let ingestion = adapter(pool.clone(), now);

    let first = ingestion
        .ingest(ClassifiedOnboardingEventPersist::new(
            command.clone(),
            PersistedOnboardingEventResult::Counted {
                canonical_exposure_at: received_at,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            },
            received_at,
        ))
        .await?;
    assert!(matches!(
        first,
        IngestOnboardingEventPersistOutcome::Inserted(_)
    ));

    let retry = ingestion
        .ingest(ClassifiedOnboardingEventPersist::new(
            command,
            PersistedOnboardingEventResult::Recorded,
            ServerInstant::from_unix_micros(now + 1_000),
        ))
        .await?;
    let IngestOnboardingEventPersistOutcome::ExactRetry(retry_stored) = retry else {
        panic!("expected exact retry of counted online exposure, got {retry:?}");
    };
    assert_eq!(
        retry_stored.result(),
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at: received_at,
            timing_mode: CountedExposureTimingMode::OnlineReceived,
        }
    );

    db.cleanup().await?;
    Ok(())
}
