//! SQLx adapter for the public profile-outbox application port.
//!
//! Claim uses `FOR UPDATE SKIP LOCKED` inside a short transaction so concurrent workers
//! skip a held row. The claim writes a lease generation onto `available_at` and returns it
//! as an opaque receipt. Acknowledgement, release, and bounded failure match that receipt
//! atomically so a stale or unclaimed caller cannot mutate delivery state. Watermark queries
//! stay in this infrastructure file; the application surface remains driver-free.

use async_trait::async_trait;
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};

use crate::application::authorize_profile_operation::{
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use crate::application::profile_outbox::{
    ClaimedFirstLanguageSetAcceptedV1, FIRST_LANGUAGE_SET_ACCEPTED_V1,
    FirstLanguageSetAcceptedV1Envelope, OutboxAcknowledgement, OutboxFailure, OutboxRelease,
    ProfileOutboxClaim, ProfileOutboxClaimBounds, ProfileOutboxErrorCode, ProfileOutboxEventId,
    ProfileOutboxStore, ProfileOutboxStoreError, ProfileOutboxWatermark,
};
use crate::application::read_language_profile::LanguageSetId;
use shared_kernel::{ProductUserId, ServerInstant};

use super::outbox_repository::{EVENT_TYPE, EVENT_VERSION, parse_uuid_text, uuid_text};

/// PostgreSQL implementation of [`ProfileOutboxStore`].
#[derive(Clone)]
pub(crate) struct SqlxProfileOutboxStore {
    pool: PgPool,
}

impl SqlxProfileOutboxStore {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProfileOutboxStore for SqlxProfileOutboxStore {
    async fn claim_available(
        &self,
        bounds: ProfileOutboxClaimBounds,
    ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        let claimed = claim_available_on_connection(&mut transaction, bounds).await?;
        transaction
            .commit()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        Ok(claimed)
    }

    async fn acknowledge(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        let result = acknowledge_on_connection(&mut transaction, claim).await?;
        transaction
            .commit()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        Ok(result)
    }

    async fn release(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxRelease, ProfileOutboxStoreError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        let result = release_on_connection(&mut transaction, claim).await?;
        transaction
            .commit()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        Ok(result)
    }

    async fn record_failure(
        &self,
        claim: &ProfileOutboxClaim,
        error_code: &ProfileOutboxErrorCode,
        max_delivery_attempts: i32,
    ) -> Result<OutboxFailure, ProfileOutboxStoreError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        let result = record_failure_on_connection(
            &mut transaction,
            claim,
            error_code,
            max_delivery_attempts,
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        Ok(result)
    }

    async fn watermark(
        &self,
        max_delivery_attempts: i32,
    ) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
        watermark_on_connection(connection.as_mut(), max_delivery_attempts).await
    }
}

async fn claim_available_on_connection(
    connection: &mut PgConnection,
    bounds: ProfileOutboxClaimBounds,
) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError> {
    let row = sqlx::query(
        "WITH candidate AS (
            SELECT event_id
              FROM language_profile.profile_outbox
             WHERE processed_at IS NULL
               AND available_at <= pg_catalog.clock_timestamp()
               AND attempt_count < $1
               AND event_type = $2
               AND event_version = $3
             ORDER BY available_at ASC, event_id ASC
             LIMIT 1
             FOR UPDATE SKIP LOCKED
         )
         UPDATE language_profile.profile_outbox AS outbox
            SET available_at = pg_catalog.clock_timestamp()
                             + ($4::bigint * interval '1 microsecond')
           FROM candidate
          WHERE outbox.event_id = candidate.event_id
         RETURNING outbox.event_id::pg_catalog.text AS event_id,
                   outbox.event_type,
                   outbox.event_version,
                   outbox.aggregate_id::pg_catalog.text AS aggregate_id,
                   outbox.product_user_id::pg_catalog.text AS product_user_id,
                   (EXTRACT(EPOCH FROM outbox.occurred_at) * 1000000)::bigint
                       AS occurred_at_micros,
                   outbox.payload,
                   outbox.attempt_count,
                   outbox.available_at::pg_catalog.text AS lease_until",
    )
    .bind(bounds.max_delivery_attempts())
    .bind(EVENT_TYPE)
    .bind(EVENT_VERSION)
    .bind(bounds.claim_lease_micros())
    .fetch_optional(connection)
    .await
    .map_err(|_| ProfileOutboxStoreError::Unavailable)?;

    row.map(claimed_from_row).transpose()
}

struct ClaimMutationOutcome {
    found: bool,
    lease_matched: bool,
    updated: bool,
}

fn map_ack(
    outcome: ClaimMutationOutcome,
) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
    match (outcome.found, outcome.lease_matched, outcome.updated) {
        (false, _, _) => Err(ProfileOutboxStoreError::NotFound),
        (true, false, _) => Ok(OutboxAcknowledgement::StaleClaim),
        (true, true, true) => Ok(OutboxAcknowledgement::Acknowledged),
        (true, true, false) => Ok(OutboxAcknowledgement::AlreadyAcknowledged),
    }
}

fn map_release(outcome: ClaimMutationOutcome) -> Result<OutboxRelease, ProfileOutboxStoreError> {
    match (outcome.found, outcome.lease_matched, outcome.updated) {
        (false, _, _) => Err(ProfileOutboxStoreError::NotFound),
        (true, false, _) => Ok(OutboxRelease::StaleClaim),
        (true, true, true) => Ok(OutboxRelease::Released),
        (true, true, false) => Ok(OutboxRelease::AlreadyAcknowledged),
    }
}

async fn acknowledge_on_connection(
    connection: &mut PgConnection,
    claim: &ProfileOutboxClaim,
) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
    map_ack(mutate_claimed(connection, claim, AckMutation).await?)
}

async fn release_on_connection(
    connection: &mut PgConnection,
    claim: &ProfileOutboxClaim,
) -> Result<OutboxRelease, ProfileOutboxStoreError> {
    map_release(mutate_claimed(connection, claim, ReleaseMutation).await?)
}

struct AckMutation;
struct ReleaseMutation;

trait ClaimedMutation {
    fn sql() -> &'static str;
}

impl ClaimedMutation for AckMutation {
    fn sql() -> &'static str {
        "WITH target AS (
            SELECT event_id, processed_at, available_at
              FROM language_profile.profile_outbox
             WHERE event_id = $1::uuid
             FOR UPDATE
         ),
         updated AS (
            UPDATE language_profile.profile_outbox AS outbox
               SET processed_at = GREATEST(
                       pg_catalog.clock_timestamp(),
                       outbox.available_at
                   )
              FROM target
             WHERE outbox.event_id = target.event_id
               AND target.processed_at IS NULL
               AND target.available_at = $2::timestamptz
            RETURNING outbox.event_id
         )
         SELECT EXISTS (SELECT 1 FROM target) AS found,
                EXISTS (
                    SELECT 1 FROM target
                     WHERE available_at = $2::timestamptz
                ) AS lease_matched,
                EXISTS (SELECT 1 FROM updated) AS updated"
    }
}

impl ClaimedMutation for ReleaseMutation {
    fn sql() -> &'static str {
        "WITH target AS (
            SELECT event_id, processed_at, available_at
              FROM language_profile.profile_outbox
             WHERE event_id = $1::uuid
             FOR UPDATE
         ),
         updated AS (
            UPDATE language_profile.profile_outbox AS outbox
               SET available_at = pg_catalog.clock_timestamp()
              FROM target
             WHERE outbox.event_id = target.event_id
               AND target.processed_at IS NULL
               AND target.available_at = $2::timestamptz
            RETURNING outbox.event_id
         )
         SELECT EXISTS (SELECT 1 FROM target) AS found,
                EXISTS (
                    SELECT 1 FROM target
                     WHERE available_at = $2::timestamptz
                ) AS lease_matched,
                EXISTS (SELECT 1 FROM updated) AS updated"
    }
}

async fn mutate_claimed<M: ClaimedMutation>(
    connection: &mut PgConnection,
    claim: &ProfileOutboxClaim,
    _mutation: M,
) -> Result<ClaimMutationOutcome, ProfileOutboxStoreError> {
    let row = sqlx::query(M::sql())
        .bind(uuid_text(&claim.event_id().as_bytes()))
        .bind(claim.lease_until())
        .fetch_one(connection)
        .await
        .map_err(|_| ProfileOutboxStoreError::Unavailable)?;
    Ok(ClaimMutationOutcome {
        found: required_bool(&row, "found")?,
        lease_matched: required_bool(&row, "lease_matched")?,
        updated: required_bool(&row, "updated")?,
    })
}

async fn record_failure_on_connection(
    connection: &mut PgConnection,
    claim: &ProfileOutboxClaim,
    error_code: &ProfileOutboxErrorCode,
    max_delivery_attempts: i32,
) -> Result<OutboxFailure, ProfileOutboxStoreError> {
    let row = sqlx::query(
        "WITH target AS (
            SELECT event_id, processed_at, available_at
              FROM language_profile.profile_outbox
             WHERE event_id = $1::uuid
             FOR UPDATE
         ),
         updated AS (
            UPDATE language_profile.profile_outbox AS outbox
               SET attempt_count = outbox.attempt_count + 1,
                   last_error_code = $3,
                   available_at = pg_catalog.clock_timestamp()
                     + make_interval(
                           secs => LEAST(
                               64,
                               POWER(2, LEAST(outbox.attempt_count + 1, 6))::integer
                           )
                       )
              FROM target
             WHERE outbox.event_id = target.event_id
               AND target.processed_at IS NULL
               AND target.available_at = $2::timestamptz
            RETURNING outbox.attempt_count
         )
         SELECT EXISTS (SELECT 1 FROM target) AS found,
                EXISTS (
                    SELECT 1 FROM target
                     WHERE available_at = $2::timestamptz
                ) AS lease_matched,
                (SELECT attempt_count FROM updated) AS attempt_count",
    )
    .bind(uuid_text(&claim.event_id().as_bytes()))
    .bind(claim.lease_until())
    .bind(error_code.as_str())
    .fetch_one(connection)
    .await
    .map_err(|_| ProfileOutboxStoreError::Unavailable)?;

    let found = required_bool(&row, "found")?;
    let lease_matched = required_bool(&row, "lease_matched")?;
    let attempt_count: Option<i32> = row
        .try_get("attempt_count")
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?;
    match (found, lease_matched, attempt_count) {
        (false, _, _) => Err(ProfileOutboxStoreError::NotFound),
        (true, false, _) => Ok(OutboxFailure::StaleClaim),
        (true, true, None) => Ok(OutboxFailure::AlreadyAcknowledged),
        (true, true, Some(attempts)) if attempts >= max_delivery_attempts => {
            Ok(OutboxFailure::Exhausted {
                attempt_count: attempts,
            })
        }
        (true, true, Some(attempts)) => Ok(OutboxFailure::Scheduled {
            attempt_count: attempts,
        }),
    }
}

async fn watermark_on_connection(
    connection: &mut PgConnection,
    max_delivery_attempts: i32,
) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
    let row = sqlx::query(
        "SELECT COUNT(*) FILTER (
                    WHERE processed_at IS NULL AND attempt_count < $1
                )::bigint AS eligible_count,
                COUNT(*) FILTER (
                    WHERE processed_at IS NULL
                      AND attempt_count < $1
                      AND available_at > pg_catalog.clock_timestamp()
                )::bigint AS delayed_count,
                COUNT(*) FILTER (
                    WHERE processed_at IS NULL AND attempt_count >= $1
                )::bigint AS exhausted_count,
                (EXTRACT(EPOCH FROM MIN(occurred_at) FILTER (
                    WHERE processed_at IS NULL AND attempt_count < $1
                )) * 1000000)::bigint AS oldest_eligible_occurred_at_micros
           FROM language_profile.profile_outbox
          WHERE event_type = $2
            AND event_version = $3",
    )
    .bind(max_delivery_attempts)
    .bind(EVENT_TYPE)
    .bind(EVENT_VERSION)
    .fetch_one(connection)
    .await
    .map_err(|_| ProfileOutboxStoreError::Unavailable)?;

    let oldest: Option<i64> = row
        .try_get("oldest_eligible_occurred_at_micros")
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?;
    Ok(ProfileOutboxWatermark::new(
        required_i64(&row, "eligible_count")?
            .try_into()
            .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?,
        required_i64(&row, "delayed_count")?
            .try_into()
            .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?,
        required_i64(&row, "exhausted_count")?
            .try_into()
            .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?,
        oldest.map(ServerInstant::from_unix_micros),
    ))
}

fn claimed_from_row(
    row: PgRow,
) -> Result<ClaimedFirstLanguageSetAcceptedV1, ProfileOutboxStoreError> {
    let envelope = envelope_from_row(&row)?;
    let lease_until = required_text(&row, "lease_until")?;
    let claim = ProfileOutboxClaim::from_stored(envelope.event_id(), lease_until)?;
    ClaimedFirstLanguageSetAcceptedV1::from_claimed(envelope, claim)
}

fn envelope_from_row(
    row: &PgRow,
) -> Result<FirstLanguageSetAcceptedV1Envelope, ProfileOutboxStoreError> {
    let event_type: String = required_text(row, "event_type")?;
    if event_type != FIRST_LANGUAGE_SET_ACCEPTED_V1 && event_type != EVENT_TYPE {
        return Err(ProfileOutboxStoreError::CorruptStoredState);
    }
    let event_version: i32 = required_i32(row, "event_version")?;
    if event_version != EVENT_VERSION {
        return Err(ProfileOutboxStoreError::CorruptStoredState);
    }
    let event_id = parse_required_uuid(row, "event_id")?;
    let aggregate_id = parse_required_uuid(row, "aggregate_id")?;
    let product_user_id = ProductUserId::from_bytes(parse_required_uuid(row, "product_user_id")?);
    let occurred_at = ServerInstant::from_unix_micros(required_i64(row, "occurred_at_micros")?);
    let attempt_count = required_i32(row, "attempt_count")?;
    let payload: Value = row
        .try_get("payload")
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)?;
    let parsed = parse_payload(&payload)?;
    if parsed.language_set_id != aggregate_id {
        return Err(ProfileOutboxStoreError::CorruptStoredState);
    }
    Ok(FirstLanguageSetAcceptedV1Envelope::new(
        ProfileOutboxEventId::from_bytes(event_id),
        LanguageSetId::from_bytes(parsed.language_set_id),
        product_user_id,
        occurred_at,
        ProfileOperationId::from_bytes(parsed.operation_id),
        OnboardingSessionId::from_bytes(parsed.onboarding_session_id),
        ScreenDocumentId::from_bytes(parsed.document_id),
        ProfileCorrelationId::from_bytes(parsed.correlation_id),
        attempt_count,
    ))
}

struct ParsedPayload {
    language_set_id: [u8; 16],
    operation_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
}

fn parse_payload(payload: &Value) -> Result<ParsedPayload, ProfileOutboxStoreError> {
    let object = payload
        .as_object()
        .ok_or(ProfileOutboxStoreError::CorruptStoredState)?;
    for forbidden in [
        "native_option_id",
        "learning_option_id",
        "target_option_ids",
        "account_binding_id",
        "product_user_id",
    ] {
        if object.contains_key(forbidden) {
            return Err(ProfileOutboxStoreError::CorruptStoredState);
        }
    }
    let language_set_version = object
        .get("language_set_version")
        .and_then(Value::as_u64)
        .ok_or(ProfileOutboxStoreError::CorruptStoredState)?;
    if language_set_version != 1 {
        return Err(ProfileOutboxStoreError::CorruptStoredState);
    }
    Ok(ParsedPayload {
        language_set_id: required_payload_uuid(object, "language_set_id")?,
        operation_id: required_payload_uuid(object, "operation_id")?,
        onboarding_session_id: required_payload_uuid(object, "onboarding_session_id")?,
        document_id: required_payload_uuid(object, "document_id")?,
        correlation_id: required_payload_uuid(object, "correlation_id")?,
    })
}

fn required_payload_uuid(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<[u8; 16], ProfileOutboxStoreError> {
    let text = object
        .get(key)
        .and_then(Value::as_str)
        .ok_or(ProfileOutboxStoreError::CorruptStoredState)?;
    parse_uuid_text(text).ok_or(ProfileOutboxStoreError::CorruptStoredState)
}

fn parse_required_uuid(row: &PgRow, column: &str) -> Result<[u8; 16], ProfileOutboxStoreError> {
    parse_uuid_text(&required_text(row, column)?).ok_or(ProfileOutboxStoreError::CorruptStoredState)
}

fn required_text(row: &PgRow, column: &str) -> Result<String, ProfileOutboxStoreError> {
    row.try_get(column)
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)
}

fn required_i32(row: &PgRow, column: &str) -> Result<i32, ProfileOutboxStoreError> {
    row.try_get(column)
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)
}

fn required_i64(row: &PgRow, column: &str) -> Result<i64, ProfileOutboxStoreError> {
    row.try_get(column)
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)
}

fn required_bool(row: &PgRow, column: &str) -> Result<bool, ProfileOutboxStoreError> {
    row.try_get(column)
        .map_err(|_| ProfileOutboxStoreError::CorruptStoredState)
}
