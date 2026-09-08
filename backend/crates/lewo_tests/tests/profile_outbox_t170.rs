//! T170 public profile-outbox application surface PostgreSQL regressions.
//!
//! Exercises claim, acknowledgement, release, bounded failure/retry, backlog watermark,
//! and `FOR UPDATE SKIP LOCKED` through the public `ProfileRuntime` construction boundary
//! so composition never queries `language_profile.profile_outbox` from another module.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::{
    DEFAULT_MAX_DELIVERY_ATTEMPTS, FIRST_LANGUAGE_SET_ACCEPTED_V1, OutboxAcknowledgement,
    OutboxFailure, OutboxRelease, ProfileOutboxError, ProfileOutboxErrorCode, ProfileOutboxEventId,
};
use language_profile::interface::profile_runtime::ProfileRuntime;
use serde_json::{Value, json};
use shared_kernel::ProductUserId;
use test_support::{FixedClock, IsolatedDatabase, PostgresTestEnv};

const NOW_MICROS: i64 = 1_800_000_000_000_000;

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

struct OutboxHarness {
    runtime: ProfileRuntime,
    pool: sqlx::PgPool,
    language_set_id: [u8; 16],
    owner: ProductUserId,
    _db: IsolatedDatabase,
    _env: PostgresTestEnv,
}

impl OutboxHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env.create_isolated_database(prefix).await?;
        migrate(&db).await?;
        let pool = db.connect_pool().await?;
        let runtime = ProfileRuntime::new(
            pool.clone(),
            vec![0x5a; 32],
            Arc::new(FixedClock::from_unix_micros(NOW_MICROS)),
        )?;
        Ok(Self {
            runtime,
            pool,
            language_set_id: uuid_bytes(0x32),
            owner: ProductUserId::from_bytes(uuid_bytes(0x31)),
            _db: db,
            _env: env,
        })
    }

    fn outbox(&self) -> language_profile::application::ProfileOutbox {
        self.runtime.profile_outbox()
    }

    async fn insert_available_event(&self, seed: u8) -> Result<ProfileOutboxEventId> {
        let event_id = uuid_bytes(seed);
        let payload = json!({
            "language_set_id": uuid_text(&self.language_set_id),
            "operation_id": uuid_text(&uuid_bytes(0x33)),
            "onboarding_session_id": uuid_text(&uuid_bytes(0x34)),
            "document_id": uuid_text(&uuid_bytes(0x35)),
            "correlation_id": uuid_text(&uuid_bytes(0x36)),
            "language_set_version": 1,
        });
        sqlx::query(
            "INSERT INTO language_profile.profile_outbox(
                event_id, event_type, event_version, aggregate_id, product_user_id,
                occurred_at, payload, available_at, attempt_count, processed_at, last_error_code)
             VALUES (
                $1::uuid, 'FirstLanguageSetAcceptedV1', 1, $2::uuid, $3::uuid,
                pg_catalog.clock_timestamp(), $4, pg_catalog.clock_timestamp(),
                0, NULL, NULL)",
        )
        .bind(uuid_text(&event_id))
        .bind(uuid_text(&self.language_set_id))
        .bind(uuid_text(self.owner.as_bytes()))
        .bind(payload)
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
}

#[tokio::test]
async fn profile_outbox_claim_returns_versioned_envelope_without_language_values() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_claim").await?;
    let inserted = harness.insert_available_event(0x41).await?;

    let claimed = harness
        .outbox()
        .claim_available()
        .await?
        .context("expected one available FirstLanguageSetAcceptedV1 event")?;
    let envelope = claimed.envelope();
    ensure!(envelope.event_id() == inserted);
    ensure!(claimed.claim().event_id() == inserted);
    ensure!(envelope.event_type() == FIRST_LANGUAGE_SET_ACCEPTED_V1);
    ensure!(envelope.event_version() == 1);
    ensure!(envelope.language_set_version() == 1);
    ensure!(envelope.language_set_id().as_bytes() == harness.language_set_id);
    ensure!(envelope.product_user_id() == harness.owner);
    ensure!(envelope.attempt_count() == 0);
    let debug = format!("{claimed:?}");
    ensure!(debug.contains("FirstLanguageSetAcceptedV1"));
    ensure!(debug.contains("REDACTED"));
    ensure!(!debug.contains("41414141"));

    let empty = harness.outbox().claim_available().await?;
    ensure!(empty.is_none(), "leased event must not be claimed twice");

    Ok(())
}

#[tokio::test]
async fn profile_outbox_skip_locked_does_not_wait_on_a_held_row() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_skip_locked").await?;
    let event_id = harness.insert_available_event(0x42).await?;

    let mut held = harness.pool.begin().await?;
    sqlx::query(
        "SELECT event_id
           FROM language_profile.profile_outbox
          WHERE event_id = $1::uuid
          FOR UPDATE",
    )
    .bind(uuid_text(&event_id.as_bytes()))
    .fetch_one(&mut *held)
    .await?;

    let skipped = tokio::time::timeout(Duration::from_secs(2), harness.outbox().claim_available())
        .await
        .context("SKIP LOCKED must not block on a locked outbox row")?
        .context("claim during SKIP LOCKED")?;
    ensure!(skipped.is_none(), "held row must be skipped");

    held.rollback().await?;
    let claimed = harness
        .outbox()
        .claim_available()
        .await?
        .context("row must be claimable after the lock is released")?;
    ensure!(claimed.envelope().event_id() == event_id);
    Ok(())
}

#[tokio::test]
async fn profile_outbox_acknowledge_is_idempotent_and_clears_eligible_backlog() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_ack").await?;
    let event_id = harness.insert_available_event(0x43).await?;
    let claimed = harness
        .outbox()
        .claim_available()
        .await?
        .context("claim before ack")?;
    ensure!(claimed.envelope().event_id() == event_id);

    ensure!(
        harness.outbox().acknowledge(claimed.claim()).await? == OutboxAcknowledgement::Acknowledged
    );
    ensure!(
        harness.outbox().acknowledge(claimed.claim()).await?
            == OutboxAcknowledgement::AlreadyAcknowledged
    );
    ensure!(harness.outbox().claim_available().await?.is_none());
    let watermark = harness.outbox().eligible_backlog().await?;
    ensure!(watermark.eligible_count() == 0);
    ensure!(watermark.exhausted_count() == 0);
    ensure!(watermark.oldest_eligible_occurred_at().is_none());

    sqlx::query("DELETE FROM language_profile.profile_outbox WHERE event_id = $1::uuid")
        .bind(uuid_text(&event_id.as_bytes()))
        .execute(&harness.pool)
        .await?;
    let missing = harness.outbox().acknowledge(claimed.claim()).await;
    ensure!(missing == Err(ProfileOutboxError::NotFound));
    Ok(())
}

#[tokio::test]
async fn profile_outbox_release_makes_event_immediately_claimable() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_release").await?;
    let event_id = harness.insert_available_event(0x44).await?;
    let first = harness
        .outbox()
        .claim_available()
        .await?
        .context("first claim")?;
    ensure!(first.envelope().event_id() == event_id);
    ensure!(harness.outbox().release(first.claim()).await? == OutboxRelease::Released);
    let claimed_again = harness
        .outbox()
        .claim_available()
        .await?
        .context("claim after release")?;
    ensure!(claimed_again.envelope().event_id() == event_id);
    ensure!(
        harness.outbox().release(first.claim()).await? == OutboxRelease::StaleClaim,
        "released claim must not mutate a later lease"
    );
    Ok(())
}

#[tokio::test]
async fn profile_outbox_failure_schedules_retry_then_exhausts_and_watermarks() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_fail").await?;
    let event_id = harness.insert_available_event(0x45).await?;
    let first = harness
        .outbox()
        .claim_available()
        .await?
        .context("claim before first failure")?;

    let code = ProfileOutboxErrorCode::new("delivery_unavailable".to_owned())?;
    let first_failure = harness
        .outbox()
        .record_failure(first.claim(), code.clone())
        .await?;
    ensure!(first_failure == OutboxFailure::Scheduled { attempt_count: 1 });

    let watermark = harness.outbox().eligible_backlog().await?;
    ensure!(watermark.eligible_count() == 1);
    ensure!(watermark.delayed_count() == 1);
    ensure!(watermark.exhausted_count() == 0);
    ensure!(watermark.oldest_eligible_occurred_at().is_some());
    ensure!(harness.outbox().claim_available().await?.is_none());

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

    let exhausted_claim = harness
        .outbox()
        .claim_available()
        .await?
        .context("claim before exhaustion")?;
    let exhausted = harness
        .outbox()
        .record_failure(exhausted_claim.claim(), code)
        .await?;
    ensure!(
        exhausted
            == OutboxFailure::Exhausted {
                attempt_count: DEFAULT_MAX_DELIVERY_ATTEMPTS
            }
    );
    ensure!(
        harness
            .outbox()
            .record_failure(
                first.claim(),
                ProfileOutboxErrorCode::new("stale".to_owned())?
            )
            .await?
            == OutboxFailure::StaleClaim
    );
    ensure!(harness.outbox().claim_available().await?.is_none());
    let after = harness.outbox().eligible_backlog().await?;
    ensure!(after.eligible_count() == 0);
    ensure!(after.exhausted_count() == 1);

    let stored: (i32, Option<String>, Value) = sqlx::query_as(
        "SELECT attempt_count, last_error_code, payload
           FROM language_profile.profile_outbox
          WHERE event_id = $1::uuid",
    )
    .bind(uuid_text(&event_id.as_bytes()))
    .fetch_one(&harness.pool)
    .await?;
    ensure!(stored.0 == DEFAULT_MAX_DELIVERY_ATTEMPTS);
    ensure!(stored.1.as_deref() == Some("delivery_unavailable"));
    let object = stored.2.as_object().context("payload object")?;
    ensure!(!object.contains_key("native_option_id"));
    ensure!(!object.contains_key("learning_option_id"));
    ensure!(!object.contains_key("target_option_ids"));
    ensure!(!object.contains_key("account_binding_id"));
    Ok(())
}

#[tokio::test]
async fn profile_outbox_stale_acknowledgement_after_reclaim_is_non_mutating() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_stale_ack").await?;
    let event_id = harness.insert_available_event(0x46).await?;
    let stale = harness
        .outbox()
        .claim_available()
        .await?
        .context("first claim")?;
    harness.expire_lease(event_id).await?;
    let held = harness
        .outbox()
        .claim_available()
        .await?
        .context("reclaim after lease expiry")?;
    ensure!(held.envelope().event_id() == event_id);

    ensure!(
        harness.outbox().acknowledge(stale.claim()).await? == OutboxAcknowledgement::StaleClaim
    );
    ensure!(
        harness.processed_at(event_id).await?.is_none(),
        "stale acknowledgement must not mark the reclaimed event processed"
    );
    ensure!(
        harness.outbox().acknowledge(held.claim()).await? == OutboxAcknowledgement::Acknowledged
    );
    ensure!(harness.processed_at(event_id).await?.is_some());
    ensure!(
        harness.outbox().acknowledge(stale.claim()).await? == OutboxAcknowledgement::StaleClaim
    );
    Ok(())
}

#[tokio::test]
async fn profile_outbox_stale_failure_after_reclaim_is_non_mutating() -> Result<()> {
    let harness = OutboxHarness::start("profile_outbox_t170_stale_fail").await?;
    let event_id = harness.insert_available_event(0x47).await?;
    let stale = harness
        .outbox()
        .claim_available()
        .await?
        .context("first claim")?;
    harness.expire_lease(event_id).await?;
    let held = harness
        .outbox()
        .claim_available()
        .await?
        .context("reclaim after lease expiry")?;

    let stale_code = ProfileOutboxErrorCode::new("stale_worker".to_owned())?;
    ensure!(
        harness
            .outbox()
            .record_failure(stale.claim(), stale_code)
            .await?
            == OutboxFailure::StaleClaim
    );
    ensure!(harness.attempt_count(event_id).await? == 0);
    ensure!(harness.processed_at(event_id).await?.is_none());

    let held_code = ProfileOutboxErrorCode::new("delivery_unavailable".to_owned())?;
    ensure!(
        harness
            .outbox()
            .record_failure(held.claim(), held_code)
            .await?
            == OutboxFailure::Scheduled { attempt_count: 1 }
    );
    ensure!(harness.attempt_count(event_id).await? == 1);
    Ok(())
}
