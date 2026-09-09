//! T184 outbox claim/deliver/ack protocol (`offline_sync_*`).
//!
//! Composes language_profile `ProfileOutbox` (T170), onboarding
//! `DeliverProfileEvent` (T173), and the api_runtime outbox worker (T178)
//! through public application ports. Duplicate delivery, crash after
//! projection before acknowledgement, acknowledgement retry, poison bounded
//! retry, backlog watermark, and delayed-delivery completion association (FR-EXP-017,
//! RISK-017, quickstart §7).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::workers::{
    OutboxWorker, OutboxWorkerSignal, OutboxWorkerSignals, OutboxWorkerStop, OutboxWorkerTick,
};
use language_profile::application::{
    DEFAULT_MAX_DELIVERY_ATTEMPTS, FIRST_LANGUAGE_SET_ACCEPTED_V1,
    FirstLanguageSetAcceptedV1Envelope, OutboxAcknowledgement, ProfileOutboxEventId,
};
use language_profile::interface::profile_runtime::ProfileRuntime;
use onboarding::application::ports::OUTCOME_WINDOW;
use onboarding::application::{
    CompletionProjectionFacts, CountedExposureFacts, CountedExposureOutcomeKind,
    DeliverProfileEventOutcome, FIRST_LANGUAGE_SET_ACCEPTED_V1 as ONBOARDING_EVENT_TYPE,
    FirstLanguageSetAcceptedV1, LanguageSetId as OnboardingLanguageSetId, OUTCOME_RULE_VERSION,
    ProfileCompletionSourceEventId, derive_experiment_outcomes,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, ScreenDocumentId,
};
use onboarding::interface::onboarding_runtime::OnboardingRuntime;
use serde_json::json;
use shared_kernel::{ProductUserId, ServerInstant};
use test_support::{FixedClock, IsolatedDatabase, PostgresTestEnv};

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HOUR_MICROS: i64 = 60 * 60 * 1_000_000;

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

fn outcome_window_micros() -> i64 {
    i64::try_from(OUTCOME_WINDOW.as_micros()).expect("reviewed 24h window fits i64")
}

fn wall_clock_micros() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("wall clock after epoch")
            .as_micros(),
    )
    .expect("epoch micros fit i64")
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

fn consume_event(
    envelope: &FirstLanguageSetAcceptedV1Envelope,
) -> Result<FirstLanguageSetAcceptedV1> {
    FirstLanguageSetAcceptedV1::try_from_versioned(
        envelope.event_type(),
        envelope.event_version(),
        envelope.language_set_version(),
        ProfileCompletionSourceEventId::from_bytes(envelope.event_id().as_bytes()),
        OnboardingLanguageSetId::from_bytes(envelope.language_set_id().as_bytes()),
        envelope.product_user_id(),
        envelope.occurred_at(),
        OperationId::from_bytes(envelope.operation_id().as_bytes()),
        OnboardingSessionId::from_bytes(envelope.onboarding_session_id().as_bytes()),
        ScreenDocumentId::from_bytes(envelope.document_id().as_bytes()),
        CorrelationId::from_bytes(envelope.correlation_id().as_bytes()),
    )
    .map_err(|error| anyhow::anyhow!("versioned envelope: {error}"))
}

#[derive(Clone)]
struct RecordingSignals {
    events: Arc<Mutex<Vec<OutboxWorkerSignal>>>,
}

impl RecordingSignals {
    fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn snapshot(&self) -> Vec<OutboxWorkerSignal> {
        self.events.lock().expect("signals").clone()
    }
}

impl OutboxWorkerSignals for RecordingSignals {
    fn emit(&self, signal: OutboxWorkerSignal) {
        self.events.lock().expect("signals").push(signal);
    }
}

struct ProtocolHarness {
    profile: ProfileRuntime,
    onboarding: OnboardingRuntime,
    signals: RecordingSignals,
    pool: sqlx::PgPool,
    language_set_id: [u8; 16],
    operation_id: [u8; 16],
    session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
    owner: ProductUserId,
    _db: IsolatedDatabase,
    _env: PostgresTestEnv,
}

impl ProtocolHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env.create_isolated_database(prefix).await?;
        migrate(&db).await?;
        let pool = db.connect_pool().await?;
        let profile = ProfileRuntime::new(
            pool.clone(),
            vec![0x5a; 32],
            Arc::new(FixedClock::from_unix_micros(NOW_MICROS)),
        )?;
        let onboarding = OnboardingRuntime::new(pool.clone())?;
        Ok(Self {
            profile,
            onboarding,
            signals: RecordingSignals::new(),
            pool,
            language_set_id: uuid_bytes(0x32),
            operation_id: uuid_bytes(0x33),
            session_id: uuid_bytes(0x34),
            document_id: uuid_bytes(0x35),
            correlation_id: uuid_bytes(0x36),
            owner: ProductUserId::from_bytes(uuid_bytes(0x31)),
            _db: db,
            _env: env,
        })
    }

    fn worker(&self) -> OutboxWorker {
        OutboxWorker::new(
            self.profile.profile_outbox(),
            self.onboarding.deliver_profile_event(),
            Arc::new(self.signals.clone()),
            Duration::ZERO,
        )
    }

    fn stop() -> OutboxWorkerStop {
        OutboxWorkerStop::new()
    }

    async fn insert_available_event(
        &self,
        event_seed: u8,
        language_set_id: [u8; 16],
        occurred_at_lag_micros: i64,
    ) -> Result<ProfileOutboxEventId> {
        let event_id = uuid_bytes(event_seed);
        let payload = json!({
            "language_set_id": uuid_text(&language_set_id),
            "operation_id": uuid_text(&self.operation_id),
            "onboarding_session_id": uuid_text(&self.session_id),
            "document_id": uuid_text(&self.document_id),
            "correlation_id": uuid_text(&self.correlation_id),
            "language_set_version": 1,
        });
        sqlx::query(
            "INSERT INTO language_profile.profile_outbox(
                event_id, event_type, event_version, aggregate_id, product_user_id,
                occurred_at, payload, available_at, attempt_count, processed_at, last_error_code)
             VALUES (
                $1::uuid, 'FirstLanguageSetAcceptedV1', 1, $2::uuid, $3::uuid,
                pg_catalog.clock_timestamp()
                    - ($5::bigint * interval '1 microsecond'),
                $4,
                pg_catalog.clock_timestamp(),
                0, NULL, NULL)",
        )
        .bind(uuid_text(&event_id))
        .bind(uuid_text(&language_set_id))
        .bind(uuid_text(self.owner.as_bytes()))
        .bind(payload)
        .bind(occurred_at_lag_micros)
        .execute(&self.pool)
        .await?;
        Ok(ProfileOutboxEventId::from_bytes(event_id))
    }

    async fn expire_lease(&self, event_id: ProfileOutboxEventId) -> Result<()> {
        sqlx::query(
            "UPDATE language_profile.profile_outbox
                SET available_at = pg_catalog.clock_timestamp() - interval '1 second'
              WHERE event_id = $1::uuid
                AND processed_at IS NULL",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn delay_until(&self, event_id: ProfileOutboxEventId, seconds: i32) -> Result<()> {
        sqlx::query(
            "UPDATE language_profile.profile_outbox
                SET available_at = pg_catalog.clock_timestamp() + ($2::bigint * interval '1 second')
              WHERE event_id = $1::uuid
                AND processed_at IS NULL",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .bind(i64::from(seconds))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mark_exhausted(&self, event_id: ProfileOutboxEventId) -> Result<()> {
        sqlx::query(
            "UPDATE language_profile.profile_outbox
                SET attempt_count = $2,
                    available_at = pg_catalog.clock_timestamp()
              WHERE event_id = $1::uuid
                AND processed_at IS NULL",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .bind(DEFAULT_MAX_DELIVERY_ATTEMPTS)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn processed_at(&self, event_id: ProfileOutboxEventId) -> Result<Option<String>> {
        let processed: Option<String> = sqlx::query_scalar(
            "SELECT processed_at::pg_catalog.text
               FROM language_profile.profile_outbox
              WHERE event_id = $1::uuid",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .fetch_one(&self.pool)
        .await?;
        Ok(processed)
    }

    async fn attempt_count(&self, event_id: ProfileOutboxEventId) -> Result<i32> {
        let attempts: i32 = sqlx::query_scalar(
            "SELECT attempt_count
               FROM language_profile.profile_outbox
              WHERE event_id = $1::uuid",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .fetch_one(&self.pool)
        .await?;
        Ok(attempts)
    }

    async fn last_error_code(&self, event_id: ProfileOutboxEventId) -> Result<Option<String>> {
        let code: Option<String> = sqlx::query_scalar(
            "SELECT last_error_code
               FROM language_profile.profile_outbox
              WHERE event_id = $1::uuid",
        )
        .bind(uuid_text(&event_id.as_bytes()))
        .fetch_one(&self.pool)
        .await?;
        Ok(code)
    }

    async fn projection_count(&self, language_set_id: [u8; 16]) -> Result<i64> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
               FROM onboarding.profile_completion_projections
              WHERE language_set_id = $1::uuid",
        )
        .bind(uuid_text(&language_set_id))
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    async fn projection_timestamps(
        &self,
        language_set_id: [u8; 16],
    ) -> Result<(i64, i64, [u8; 16])> {
        let row: (i64, i64, String) = sqlx::query_as(
            "SELECT
                (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint,
                (EXTRACT(EPOCH FROM consumed_at) * 1000000)::bigint,
                source_event_id::pg_catalog.text
               FROM onboarding.profile_completion_projections
              WHERE language_set_id = $1::uuid",
        )
        .bind(uuid_text(&language_set_id))
        .fetch_one(&self.pool)
        .await?;
        let source = parse_uuid_text(&row.2).context("source_event_id")?;
        Ok((row.0, row.1, source))
    }
}

fn parse_uuid_text(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|ch| *ch != '-').collect();
    let bytes = hex::decode(hex).ok()?;
    bytes.try_into().ok()
}

fn exposure_for(
    owner: ProductUserId,
    envelope: &FirstLanguageSetAcceptedV1Envelope,
) -> CountedExposureFacts {
    CountedExposureFacts::new(
        owner,
        OnboardingSessionId::from_bytes(envelope.onboarding_session_id().as_bytes()),
        OperationId::from_bytes(envelope.operation_id().as_bytes()),
        ScreenDocumentId::from_bytes(envelope.document_id().as_bytes()),
        envelope.occurred_at(),
    )
}

fn mature_cutoff(occurred_at: ServerInstant) -> ServerInstant {
    ServerInstant::from_unix_micros(occurred_at.as_unix_micros() + outcome_window_micros())
}

#[tokio::test]
async fn offline_sync_duplicate_delivery_is_idempotent_for_one_language_set() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_dup").await?;
    let first_id = harness
        .insert_available_event(0x41, harness.language_set_id, 0)
        .await?;
    let second_id = harness
        .insert_available_event(0x42, harness.language_set_id, 0)
        .await?;
    let worker = harness.worker();
    let stop = ProtocolHarness::stop();

    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Delivered);
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::AlreadyDelivered);
    ensure!(harness.projection_count(harness.language_set_id).await? == 1);
    ensure!(harness.processed_at(first_id).await?.is_some());
    ensure!(harness.processed_at(second_id).await?.is_some());
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Idle);

    let watermark = harness.profile.profile_outbox().eligible_backlog().await?;
    ensure!(watermark.eligible_count() == 0);
    ensure!(watermark.exhausted_count() == 0);
    Ok(())
}

#[tokio::test]
async fn offline_sync_crash_after_projection_before_ack_replays_without_second_row() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_crash").await?;
    let event_id = harness
        .insert_available_event(0x43, harness.language_set_id, 0)
        .await?;
    let claimed = harness
        .profile
        .profile_outbox()
        .claim_available()
        .await?
        .context("claim before simulated crash")?;
    ensure!(claimed.envelope().event_id() == event_id);
    ensure!(claimed.envelope().event_type() == FIRST_LANGUAGE_SET_ACCEPTED_V1);
    ensure!(claimed.envelope().event_type() == ONBOARDING_EVENT_TYPE);

    let created = harness
        .onboarding
        .deliver_profile_event()
        .deliver(consume_event(claimed.envelope())?)
        .await?;
    ensure!(created == DeliverProfileEventOutcome::Created);
    ensure!(harness.projection_count(harness.language_set_id).await? == 1);
    ensure!(
        harness.processed_at(event_id).await?.is_none(),
        "crash before acknowledgement must leave the outbox unprocessed"
    );

    harness.expire_lease(event_id).await?;
    let worker = harness.worker();
    let stop = ProtocolHarness::stop();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::AlreadyDelivered);
    ensure!(harness.processed_at(event_id).await?.is_some());
    ensure!(harness.projection_count(harness.language_set_id).await? == 1);
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Idle);
    Ok(())
}

#[tokio::test]
async fn offline_sync_acknowledgement_retry_is_a_noop() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_ack").await?;
    let event_id = harness
        .insert_available_event(0x44, harness.language_set_id, 0)
        .await?;
    let claimed = harness
        .profile
        .profile_outbox()
        .claim_available()
        .await?
        .context("claim before first ack")?;
    ensure!(claimed.envelope().event_id() == event_id);

    let created = harness
        .onboarding
        .deliver_profile_event()
        .deliver(consume_event(claimed.envelope())?)
        .await?;
    ensure!(created == DeliverProfileEventOutcome::Created);
    ensure!(
        harness
            .profile
            .profile_outbox()
            .acknowledge(claimed.claim())
            .await?
            == OutboxAcknowledgement::Acknowledged
    );
    ensure!(
        harness
            .profile
            .profile_outbox()
            .acknowledge(claimed.claim())
            .await?
            == OutboxAcknowledgement::AlreadyAcknowledged
    );

    let worker = harness.worker();
    let stop = ProtocolHarness::stop();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Idle);
    ensure!(harness.processed_at(event_id).await?.is_some());
    ensure!(harness.projection_count(harness.language_set_id).await? == 1);
    Ok(())
}

#[tokio::test]
async fn offline_sync_poison_event_exhausts_bounded_retry() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_poison").await?;
    let poison_event = uuid_bytes(0x45);
    let conflicting = FirstLanguageSetAcceptedV1::try_from_versioned(
        ONBOARDING_EVENT_TYPE,
        1,
        1,
        ProfileCompletionSourceEventId::from_bytes(poison_event),
        OnboardingLanguageSetId::from_bytes(uuid_bytes(0x91)),
        harness.owner,
        ServerInstant::from_unix_micros(wall_clock_micros() - 1_000_000),
        OperationId::from_bytes(harness.operation_id),
        OnboardingSessionId::from_bytes(harness.session_id),
        ScreenDocumentId::from_bytes(harness.document_id),
        CorrelationId::from_bytes(harness.correlation_id),
    )
    .expect("conflicting completion");
    ensure!(
        harness
            .onboarding
            .deliver_profile_event()
            .deliver(conflicting)
            .await?
            == DeliverProfileEventOutcome::Created
    );

    let event_id = harness
        .insert_available_event(0x45, harness.language_set_id, 0)
        .await?;
    let worker = harness.worker();
    let stop = ProtocolHarness::stop();

    let first_failure = worker.tick(&stop).await;
    ensure!(first_failure == OutboxWorkerTick::RetryScheduled { attempt_count: 1 });
    ensure!(harness.attempt_count(event_id).await? == 1);
    ensure!(harness.last_error_code(event_id).await?.as_deref() == Some("delivery_conflict"));
    ensure!(harness.processed_at(event_id).await?.is_none());
    ensure!(harness.projection_count(harness.language_set_id).await? == 0);

    sqlx::query(
        "UPDATE language_profile.profile_outbox
            SET attempt_count = $2,
                available_at = pg_catalog.clock_timestamp()
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id.as_bytes()))
    .bind(DEFAULT_MAX_DELIVERY_ATTEMPTS - 1)
    .execute(&harness.pool)
    .await?;

    let exhausted = worker.tick(&stop).await;
    ensure!(
        exhausted
            == OutboxWorkerTick::RetryExhausted {
                attempt_count: DEFAULT_MAX_DELIVERY_ATTEMPTS
            }
    );
    ensure!(harness.attempt_count(event_id).await? == DEFAULT_MAX_DELIVERY_ATTEMPTS);
    ensure!(harness.processed_at(event_id).await?.is_none());
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Idle);

    let watermark = harness.profile.profile_outbox().eligible_backlog().await?;
    ensure!(watermark.eligible_count() == 0);
    ensure!(watermark.exhausted_count() == 1);
    ensure!(harness.projection_count(harness.language_set_id).await? == 0);
    Ok(())
}

#[tokio::test]
async fn offline_sync_backlog_watermark_reports_eligible_delayed_and_exhausted() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_wm").await?;
    let eligible = harness
        .insert_available_event(0x46, uuid_bytes(0x61), 0)
        .await?;
    let delayed = harness
        .insert_available_event(0x47, uuid_bytes(0x62), 0)
        .await?;
    let exhausted = harness
        .insert_available_event(0x48, uuid_bytes(0x63), 0)
        .await?;
    harness.delay_until(delayed, 60).await?;
    harness.mark_exhausted(exhausted).await?;

    let watermark = harness.profile.profile_outbox().eligible_backlog().await?;
    ensure!(watermark.eligible_count() == 2);
    ensure!(watermark.delayed_count() == 1);
    ensure!(watermark.exhausted_count() == 1);
    ensure!(watermark.oldest_eligible_occurred_at().is_some());

    let worker = harness.worker();
    let stop = ProtocolHarness::stop();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Delivered);
    ensure!(harness.processed_at(eligible).await?.is_some());
    ensure!(harness.processed_at(delayed).await?.is_none());
    ensure!(harness.processed_at(exhausted).await?.is_none());

    let after = harness.profile.profile_outbox().eligible_backlog().await?;
    ensure!(after.eligible_count() == 1);
    ensure!(after.delayed_count() == 1);
    ensure!(after.exhausted_count() == 1);
    ensure!(
        harness
            .signals
            .snapshot()
            .contains(&OutboxWorkerSignal::Backlog {
                eligible_count: 1,
                delayed_count: 1,
                exhausted_count: 1,
            })
    );
    Ok(())
}

#[tokio::test]
async fn offline_sync_delayed_delivery_associates_completion_inside_outcome_window() -> Result<()> {
    let harness = ProtocolHarness::start("offline_sync_late").await?;
    let event_id = harness
        .insert_available_event(0x49, harness.language_set_id, HOUR_MICROS)
        .await?;
    let claimed = harness
        .profile
        .profile_outbox()
        .claim_available()
        .await?
        .context("claim delayed event")?;
    ensure!(claimed.envelope().event_id() == event_id);
    let envelope = claimed.envelope().clone();
    let exposure = exposure_for(harness.owner, &envelope);
    let cutoff = mature_cutoff(envelope.occurred_at());

    let before = derive_experiment_outcomes(OUTCOME_RULE_VERSION, cutoff, &[exposure], &[], &[])
        .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))?;
    ensure!(before.completed_count() == 0);
    ensure!(before.abandoned_count() == 1);
    ensure!(before.unassociated_completion_count() == 0);
    ensure!(
        before.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned { exit_reason: None }
    );

    harness
        .profile
        .profile_outbox()
        .release(claimed.claim())
        .await?;

    let worker = harness.worker();
    let stop = ProtocolHarness::stop();
    ensure!(worker.tick(&stop).await == OutboxWorkerTick::Delivered);
    ensure!(harness.processed_at(event_id).await?.is_some());

    let (accepted_at, consumed_at, source) = harness
        .projection_timestamps(harness.language_set_id)
        .await?;
    ensure!(source == event_id.as_bytes());
    ensure!(accepted_at == envelope.occurred_at().as_unix_micros());
    ensure!(
        consumed_at >= accepted_at,
        "delayed consume must not rewrite accepted_at"
    );
    ensure!(
        consumed_at - accepted_at >= HOUR_MICROS - 5_000_000,
        "consume time must stay later than the original accepted-first occurrence"
    );

    let completion = CompletionProjectionFacts::from_accepted_event(&consume_event(&envelope)?);
    ensure!(completion.accepted_at() == envelope.occurred_at());
    let after = derive_experiment_outcomes(
        OUTCOME_RULE_VERSION,
        cutoff,
        &[exposure],
        &[completion],
        &[],
    )
    .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))?;
    ensure!(after.completed_count() == 1);
    ensure!(after.abandoned_count() == 0);
    ensure!(after.unassociated_completion_count() == 0);
    ensure!(after.counted_outcomes()[0].kind() == CountedExposureOutcomeKind::Completed);

    let rendered = format!("{envelope:?}");
    ensure!(rendered.contains("FirstLanguageSetAcceptedV1"));
    ensure!(rendered.contains("REDACTED"));
    ensure!(!rendered.contains("49494949"));
    Ok(())
}
