//! SQLx append persistence for the feature-local profile outbox.
//!
//! Appends run only on a caller-owned connection so the first accepted `LanguageSet`,
//! its profile audit fact, and `FirstLanguageSetAcceptedV1` can commit atomically. Claim,
//! acknowledgement, release, bounded retry, and watermark SQL live in the public outbox
//! protocol adapter so this append helper stays usable from the mutation transaction.

use std::fmt;

use serde_json::Value;
use shared_kernel::ProductUserId;
use sqlx::PgConnection;
use thiserror::Error;

pub(crate) const EVENT_TYPE: &str = "FirstLanguageSetAcceptedV1";
pub(crate) const EVENT_VERSION: i32 = 1;
const FIRST_LANGUAGE_SET_VERSION: u32 = 1;
// Leave room for PostgreSQL jsonb's representation overhead under the 8 KiB column check.
const MAX_PAYLOAD_BYTES: usize = 8_000;

/// Identifiers carried by the first-accepted profile event.
///
/// No selected language value or account binding can be supplied to this type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct NewFirstLanguageSetAccepted {
    language_set_id: [u8; 16],
    product_user_id: ProductUserId,
    operation_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
}

impl NewFirstLanguageSetAccepted {
    #[must_use]
    pub(crate) const fn new(
        language_set_id: [u8; 16],
        product_user_id: ProductUserId,
        operation_id: [u8; 16],
        onboarding_session_id: [u8; 16],
        document_id: [u8; 16],
        correlation_id: [u8; 16],
    ) -> Self {
        Self {
            language_set_id,
            product_user_id,
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
        }
    }
}

impl fmt::Debug for NewFirstLanguageSetAccepted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewFirstLanguageSetAccepted")
            .field("identifiers", &"REDACTED")
            .field("language_set_version", &FIRST_LANGUAGE_SET_VERSION)
            .finish()
    }
}

/// Successful append result. The event identity has a redacted `Debug` representation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProfileOutboxEventAppended {
    event_id: [u8; 16],
}

impl ProfileOutboxEventAppended {
    #[must_use]
    pub(crate) const fn event_id(self) -> [u8; 16] {
        self.event_id
    }
}

impl fmt::Debug for ProfileOutboxEventAppended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProfileOutboxEventAppended(REDACTED)")
    }
}

/// Bounded persistence failures without event, owner, or payload details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum OutboxRepositoryError {
    #[error("profile outbox input is invalid")]
    InvalidInput,
    #[error("profile outbox repository unavailable")]
    Unavailable,
    #[error("stored profile outbox state is invalid")]
    CorruptStoredState,
}

/// Stateless SQLx adapter whose append always participates in the caller's transaction.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SqlxOutboxRepository;

impl SqlxOutboxRepository {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self
    }

    /// Append the sole versioned profile event on a caller-owned transaction.
    pub(crate) async fn append_first_language_set_accepted(
        &self,
        connection: &mut PgConnection,
        event: NewFirstLanguageSetAccepted,
    ) -> Result<ProfileOutboxEventAppended, OutboxRepositoryError> {
        let payload = event_payload(&event)?;
        let event_id: String = sqlx::query_scalar(
            "WITH server_values AS (
                SELECT pg_catalog.gen_random_uuid() AS event_id,
                       pg_catalog.clock_timestamp() AS occurred_at
             )
             INSERT INTO language_profile.profile_outbox(
                event_id, event_type, event_version, aggregate_id, product_user_id,
                occurred_at, payload, available_at, attempt_count,
                processed_at, last_error_code)
             SELECT event_id, $1, $2, $3::uuid, $4::uuid, occurred_at, $5,
                    occurred_at, 0, NULL, NULL
               FROM server_values
             RETURNING event_id::pg_catalog.text",
        )
        .bind(EVENT_TYPE)
        .bind(EVENT_VERSION)
        .bind(uuid_text(&event.language_set_id))
        .bind(uuid_text(event.product_user_id.as_bytes()))
        .bind(payload)
        .fetch_one(connection)
        .await
        .map_err(|_| OutboxRepositoryError::Unavailable)?;

        Ok(ProfileOutboxEventAppended {
            event_id: parse_uuid_text(&event_id)
                .ok_or(OutboxRepositoryError::CorruptStoredState)?,
        })
    }
}

fn event_payload(event: &NewFirstLanguageSetAccepted) -> Result<Value, OutboxRepositoryError> {
    let value = serde_json::json!({
        "language_set_id": uuid_text(&event.language_set_id),
        "operation_id": uuid_text(&event.operation_id),
        "onboarding_session_id": uuid_text(&event.onboarding_session_id),
        "document_id": uuid_text(&event.document_id),
        "correlation_id": uuid_text(&event.correlation_id),
        "language_set_version": FIRST_LANGUAGE_SET_VERSION,
    });
    if serde_json::to_vec(&value)
        .map_err(|_| OutboxRepositoryError::InvalidInput)?
        .len()
        > MAX_PAYLOAD_BYTES
    {
        return Err(OutboxRepositoryError::InvalidInput);
    }
    Ok(value)
}

pub(crate) fn uuid_text(bytes: &[u8; 16]) -> String {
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

pub(crate) fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
    if value.len() != 36
        || value.as_bytes().get(8) != Some(&b'-')
        || value.as_bytes().get(13) != Some(&b'-')
        || value.as_bytes().get(18) != Some(&b'-')
        || value.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    let mut bytes = [0_u8; 16];
    hex::decode_to_slice(compact, &mut bytes).ok()?;
    Some(bytes)
}
