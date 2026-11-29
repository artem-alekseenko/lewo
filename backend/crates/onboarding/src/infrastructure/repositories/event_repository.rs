//! SQLx event ingestion and replay adapter (FR-EXP-010/011, ADR-0002).
//!
//! First insert stores one immutable `onboarding.onboarding_event_ingestions` row
//! keyed by client `event_id`, with the versioned event-digest HMAC, key ID, and
//! original ingestion result. Exact retries replay that row. Changed-payload reuse
//! returns `event_identifier_reused` without UPDATE. Product-fact uniqueness and
//! counted-exposure pairing remain T159; HTTP mapping remains T161/T163.
//!
//! Production composition registration remains T160.

#![allow(
    dead_code,
    reason = "T160 composition and T161 ingestion consume ingest/replay; lewo_tests path-includes this module"
)]

use std::fmt;

use serde_json::{Map, Value};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use crate::infrastructure::crypto::event_digest::{
    CanonicalEventBody, CanonicalEventPayload, CanonicalTimingEvidence,
    EVENT_DIGEST_ENCODING_VERSION, EVENT_DIGEST_HASH_RULE_VERSION, EventDigest, EventDigestError,
    EventRetryDetection, EventType, StoredEventDigest,
};

const MAXIMUM_DIAGNOSTIC_REASON_CHARS: usize = 64;
const MAXIMUM_PAYLOAD_PROJECTION_BYTES: usize = 8_000;
const DIGEST_VERSION_PREFIX: &str = "v";

/// Bounded repository failures. Variants never carry owner, event, or digest bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum EventRepositoryError {
    #[error("onboarding event repository unavailable")]
    Unavailable,
    #[error("stored onboarding event is invalid")]
    CorruptStoredState,
    #[error("onboarding event persistence conflict")]
    Conflict,
    #[error("onboarding event input is invalid")]
    InvalidInput,
    #[error("onboarding event was not found")]
    NotFound,
    #[error("onboarding event digest is unavailable")]
    DigestUnavailable,
}

/// Client-stable event identity. Not payload identity (FR-EXP-010).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct OnboardingEventId([u8; 16]);

impl OnboardingEventId {
    #[must_use]
    pub(crate) const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub(crate) const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for OnboardingEventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OnboardingEventId([REDACTED])")
    }
}

/// First immutable ingestion result (ADR-0002).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventIngestionResult {
    Recorded,
    Counted,
    DiagnosticOnly,
}

impl EventIngestionResult {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::Counted => "counted",
            Self::DiagnosticOnly => "diagnostic_only",
        }
    }

    fn parse(value: &str) -> Result<Self, EventRepositoryError> {
        match value {
            "recorded" => Ok(Self::Recorded),
            "counted" => Ok(Self::Counted),
            "diagnostic_only" => Ok(Self::DiagnosticOnly),
            _ => Err(EventRepositoryError::CorruptStoredState),
        }
    }
}

/// First-use ingest versus exact-retry versus changed-payload reuse (FR-EXP-011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IngestOnboardingEventOutcome {
    Inserted(StoredOnboardingEvent),
    ExactRetry(StoredOnboardingEvent),
    IdentifierReused { stored: StoredOnboardingEvent },
}

impl IngestOnboardingEventOutcome {
    #[must_use]
    pub(crate) fn stored_event(&self) -> &StoredOnboardingEvent {
        match self {
            Self::Inserted(event) | Self::ExactRetry(event) => event,
            Self::IdentifierReused { stored } => stored,
        }
    }
}

/// Immutable ingested event restored for replay.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StoredOnboardingEvent {
    event_id: OnboardingEventId,
    product_user_id: ProductUserId,
    ingestion_result: EventIngestionResult,
    diagnostic_reason: Option<Box<str>>,
    canonical_exposure_at: Option<ServerInstant>,
    received_at: ServerInstant,
    digest: StoredEventDigest,
}

impl StoredOnboardingEvent {
    #[must_use]
    pub(crate) const fn event_id(&self) -> OnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn ingestion_result(&self) -> EventIngestionResult {
        self.ingestion_result
    }

    #[must_use]
    pub(crate) fn diagnostic_reason(&self) -> Option<&str> {
        self.diagnostic_reason.as_deref()
    }

    #[must_use]
    pub(crate) const fn canonical_exposure_at(&self) -> Option<ServerInstant> {
        self.canonical_exposure_at
    }

    #[must_use]
    pub(crate) const fn received_at(&self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub(crate) fn digest(&self) -> &StoredEventDigest {
        &self.digest
    }
}

impl fmt::Debug for StoredOnboardingEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredOnboardingEvent")
            .field("event_id", &self.event_id)
            .field("product_user_id", &"REDACTED")
            .field("ingestion_result", &self.ingestion_result)
            .field("diagnostic_reason", &self.diagnostic_reason)
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .field("received_at", &self.received_at)
            .field("digest", &self.digest)
            .finish()
    }
}

/// Caller-classified first-use ingest command. Digest bytes are created here.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistOnboardingEvent {
    event_id: OnboardingEventId,
    product_user_id: ProductUserId,
    payload: CanonicalEventPayload,
    ingestion_result: EventIngestionResult,
    diagnostic_reason: Option<Box<str>>,
    canonical_exposure_at: Option<ServerInstant>,
    timing_evidence_digest: Option<[u8; 32]>,
    received_at: ServerInstant,
}

impl PersistOnboardingEvent {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        event_id: OnboardingEventId,
        product_user_id: ProductUserId,
        payload: CanonicalEventPayload,
        ingestion_result: EventIngestionResult,
        diagnostic_reason: Option<String>,
        canonical_exposure_at: Option<ServerInstant>,
        timing_evidence_digest: Option<[u8; 32]>,
        received_at: ServerInstant,
    ) -> Result<Self, EventRepositoryError> {
        let diagnostic_reason = diagnostic_reason
            .map(|reason| validate_diagnostic_reason(&reason))
            .transpose()?;
        match ingestion_result {
            EventIngestionResult::DiagnosticOnly => {
                if diagnostic_reason.is_none() || canonical_exposure_at.is_some() {
                    return Err(EventRepositoryError::InvalidInput);
                }
            }
            EventIngestionResult::Recorded => {
                if diagnostic_reason.is_some() || canonical_exposure_at.is_some() {
                    return Err(EventRepositoryError::InvalidInput);
                }
            }
            EventIngestionResult::Counted => {
                if diagnostic_reason.is_some()
                    || canonical_exposure_at.is_none()
                    || payload.event_type() != EventType::ExperimentVariantRendered
                    || payload.experiment().is_none()
                {
                    return Err(EventRepositoryError::InvalidInput);
                }
            }
        }
        Ok(Self {
            event_id,
            product_user_id,
            payload,
            ingestion_result,
            diagnostic_reason,
            canonical_exposure_at,
            timing_evidence_digest,
            received_at,
        })
    }

    pub(crate) fn recorded(
        event_id: OnboardingEventId,
        product_user_id: ProductUserId,
        payload: CanonicalEventPayload,
        received_at: ServerInstant,
    ) -> Result<Self, EventRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            payload,
            EventIngestionResult::Recorded,
            None,
            None,
            None,
            received_at,
        )
    }

    pub(crate) fn diagnostic_only(
        event_id: OnboardingEventId,
        product_user_id: ProductUserId,
        payload: CanonicalEventPayload,
        diagnostic_reason: String,
        timing_evidence_digest: Option<[u8; 32]>,
        received_at: ServerInstant,
    ) -> Result<Self, EventRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            payload,
            EventIngestionResult::DiagnosticOnly,
            Some(diagnostic_reason),
            None,
            timing_evidence_digest,
            received_at,
        )
    }

    pub(crate) fn counted(
        event_id: OnboardingEventId,
        product_user_id: ProductUserId,
        payload: CanonicalEventPayload,
        canonical_exposure_at: ServerInstant,
        timing_evidence_digest: [u8; 32],
        received_at: ServerInstant,
    ) -> Result<Self, EventRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            payload,
            EventIngestionResult::Counted,
            None,
            Some(canonical_exposure_at),
            Some(timing_evidence_digest),
            received_at,
        )
    }
}

impl fmt::Debug for PersistOnboardingEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistOnboardingEvent")
            .field("event_id", &self.event_id)
            .field("product_user_id", &"REDACTED")
            .field("payload", &self.payload)
            .field("ingestion_result", &self.ingestion_result)
            .field("diagnostic_reason", &self.diagnostic_reason)
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .field("received_at", &self.received_at)
            .field(
                "timing_evidence_digest",
                &self.timing_evidence_digest.map(|_| "REDACTED"),
            )
            .finish()
    }
}

/// PostgreSQL implementation of event ingest and exact-retry replay.
#[derive(Clone)]
pub(crate) struct SqlxEventRepository {
    pool: PgPool,
    digest: EventDigest,
}

impl SqlxEventRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool, digest: EventDigest) -> Self {
        Self { pool, digest }
    }

    /// Ingest or replay inside a caller-owned connection/transaction.
    ///
    /// Counted first-use rows must commit with their matching `counted_exposures`
    /// row in the same transaction (T159). Exact retry never writes.
    pub(crate) async fn ingest_on(
        &self,
        connection: &mut PgConnection,
        command: PersistOnboardingEvent,
    ) -> Result<IngestOnboardingEventOutcome, EventRepositoryError> {
        if let Some(existing) = load_event_any(connection, command.event_id.as_bytes()).await? {
            return classify_retry(&self.digest, existing, &command);
        }

        let received_at = command.received_at;
        let required_until =
            EventDigest::deduplication_until(received_at).map_err(map_digest_create)?;
        let stored_digest = self
            .digest
            .create(&command.payload, required_until)
            .map_err(map_digest_create)?;
        let inserted = insert_event(connection, &command, &stored_digest, received_at).await?;
        if inserted {
            let stored = load_event_any(connection, command.event_id.as_bytes())
                .await?
                .ok_or(EventRepositoryError::CorruptStoredState)?;
            if stored.product_user_id != command.product_user_id {
                return Err(EventRepositoryError::CorruptStoredState);
            }
            return Ok(IngestOnboardingEventOutcome::Inserted(stored));
        }

        let existing = load_event_any(connection, command.event_id.as_bytes())
            .await?
            .ok_or(EventRepositoryError::Conflict)?;
        classify_retry(&self.digest, existing, &command)
    }

    /// Ingest or replay in a repository-owned transaction.
    pub(crate) async fn ingest(
        &self,
        command: PersistOnboardingEvent,
    ) -> Result<IngestOnboardingEventOutcome, EventRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| EventRepositoryError::Unavailable)?;
        let outcome = self.ingest_on(&mut transaction, command).await?;
        transaction
            .commit()
            .await
            .map_err(|_| EventRepositoryError::Unavailable)?;
        Ok(outcome)
    }

    /// Owner-scoped load. Another owner's event ID is `Ok(None)`.
    pub(crate) async fn load(
        &self,
        event_id: OnboardingEventId,
        product_user_id: ProductUserId,
    ) -> Result<Option<StoredOnboardingEvent>, EventRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| EventRepositoryError::Unavailable)?;
        match load_event_any(connection.as_mut(), event_id.as_bytes()).await? {
            Some(stored) if stored.product_user_id == product_user_id => Ok(Some(stored)),
            Some(_) | None => Ok(None),
        }
    }

    /// Authoritative PostgreSQL receipt instant for first insertion classification.
    pub(crate) async fn receipt_instant(&self) -> Result<ServerInstant, EventRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| EventRepositoryError::Unavailable)?;
        database_now(connection.as_mut()).await
    }
}

async fn insert_event(
    connection: &mut PgConnection,
    command: &PersistOnboardingEvent,
    digest: &StoredEventDigest,
    received_at: ServerInstant,
) -> Result<bool, EventRepositoryError> {
    let envelope = command.payload.envelope();
    let schema_version = parse_schema_version(envelope.schema_version().as_str())?;
    let projection = payload_projection(command.payload.body())?;
    let (assignment_id, experiment_id, experiment_version) = match command.payload.experiment() {
        None => (None, None, None),
        Some(context) => (
            Some(uuid_text(&context.assignment_id().as_bytes())),
            Some(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID),
            Some(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION),
        ),
    };
    let elapsed_milliseconds = match command.payload.body() {
        CanonicalEventBody::ExperimentVariantRendered {
            timing: CanonicalTimingEvidence::Elapsed { milliseconds },
            ..
        } => Some(i64::from(*milliseconds)),
        CanonicalEventBody::ExperimentVariantRendered {
            timing: CanonicalTimingEvidence::ClockDiscontinuity,
            ..
        } => None,
        _ => None,
    };
    let inserted = sqlx::query(
        "INSERT INTO onboarding.onboarding_event_ingestions(
                event_id, product_user_id, onboarding_session_id, document_id,
                event_type, schema_version, correlation_id, platform, application_version,
                canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                occurred_at, received_at, operation_id, assignment_id, experiment_id,
                experiment_version, payload_projection, timing_evidence_digest,
                elapsed_milliseconds, ingestion_result, diagnostic_reason,
                canonical_exposure_at, created_at)
             VALUES (
                $1::uuid, $2::uuid, $3::uuid, $4::uuid,
                $5, $6, $7::uuid, $8, $9,
                $10, $11, $12,
                TIMESTAMPTZ 'epoch' + $13 * INTERVAL '1 microsecond',
                TIMESTAMPTZ 'epoch' + $14 * INTERVAL '1 microsecond',
                $15::uuid, $16::uuid, $17, $18, $19::jsonb, $20,
                $21, $22, $23,
                CASE WHEN $24::bigint IS NULL THEN NULL
                     ELSE TIMESTAMPTZ 'epoch' + $24 * INTERVAL '1 microsecond' END,
                clock_timestamp())
             ON CONFLICT (event_id) DO NOTHING",
    )
    .bind(uuid_text(&command.event_id.as_bytes()))
    .bind(uuid_text(command.product_user_id.as_bytes()))
    .bind(uuid_text(&envelope.session_id().as_bytes()))
    .bind(uuid_text(&envelope.document_id().as_bytes()))
    .bind(command.payload.event_type().as_str())
    .bind(schema_version)
    .bind(uuid_text(&envelope.correlation_id().as_bytes()))
    .bind(envelope.platform().as_str())
    .bind(envelope.application_version())
    .bind(digest.digest_bytes().as_slice())
    .bind(digest.key_id().as_str())
    .bind(digest.hash_rule_version())
    .bind(envelope.occurred_at().as_unix_micros())
    .bind(received_at.as_unix_micros())
    .bind(
        command
            .payload
            .operation_id()
            .map(|id| uuid_text(&id.as_bytes())),
    )
    .bind(assignment_id)
    .bind(experiment_id)
    .bind(experiment_version)
    .bind(projection)
    .bind(
        command
            .timing_evidence_digest
            .as_ref()
            .map(|bytes| bytes.as_slice()),
    )
    .bind(elapsed_milliseconds)
    .bind(command.ingestion_result.as_str())
    .bind(command.diagnostic_reason.as_deref())
    .bind(
        command
            .canonical_exposure_at
            .map(|instant| instant.as_unix_micros()),
    )
    .execute(&mut *connection)
    .await
    .map_err(classify_write)?
    .rows_affected();

    match inserted {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(EventRepositoryError::CorruptStoredState),
    }
}

async fn load_event_any(
    connection: &mut PgConnection,
    event_id: [u8; 16],
) -> Result<Option<StoredOnboardingEvent>, EventRepositoryError> {
    let rows = sqlx::query(
        "SELECT event_id::pg_catalog.text AS event_id,
                product_user_id::pg_catalog.text AS product_user_id,
                canonical_payload_hmac,
                payload_hmac_key_id,
                hash_rule_version,
                ingestion_result,
                diagnostic_reason,
                (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint
                    AS canonical_exposure_at_micros
           FROM onboarding.onboarding_event_ingestions
          WHERE event_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&event_id))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| EventRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_stored_event(row)?)),
        _ => Err(EventRepositoryError::CorruptStoredState),
    }
}

fn classify_retry(
    digest: &EventDigest,
    stored: StoredOnboardingEvent,
    command: &PersistOnboardingEvent,
) -> Result<IngestOnboardingEventOutcome, EventRepositoryError> {
    if stored.product_user_id != command.product_user_id {
        return Err(EventRepositoryError::NotFound);
    }
    let required_until =
        EventDigest::deduplication_until(stored.received_at).map_err(map_digest_create)?;
    match digest.detect_retry(&stored.digest, &command.payload, required_until) {
        Ok(EventRetryDetection::ExactRetry) => Ok(IngestOnboardingEventOutcome::ExactRetry(stored)),
        Ok(EventRetryDetection::ChangedPayload) => {
            Ok(IngestOnboardingEventOutcome::IdentifierReused { stored })
        }
        Err(error) => Err(map_persisted_digest(error)),
    }
}

fn parse_stored_event(row: &PgRow) -> Result<StoredOnboardingEvent, EventRepositoryError> {
    let event_id_text: String = row
        .try_get("event_id")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let event_id = OnboardingEventId::from_bytes(
        parse_uuid_text(&event_id_text).ok_or(EventRepositoryError::CorruptStoredState)?,
    );
    let product_user_text: String = row
        .try_get("product_user_id")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let product_user_id = ProductUserId::from_bytes(
        parse_uuid_text(&product_user_text).ok_or(EventRepositoryError::CorruptStoredState)?,
    );
    let hmac: Vec<u8> = row
        .try_get("canonical_payload_hmac")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let key_id: String = row
        .try_get("payload_hmac_key_id")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let hash_rule_version: String = row
        .try_get("hash_rule_version")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let digest =
        StoredEventDigest::from_persisted(&hmac, key_id, parse_digest_version(&hash_rule_version)?)
            .map_err(map_persisted_digest)?;
    let ingestion_result_text: String = row
        .try_get("ingestion_result")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let ingestion_result = EventIngestionResult::parse(&ingestion_result_text)?;
    let diagnostic_reason: Option<String> = row
        .try_get("diagnostic_reason")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let received_at_micros: i64 = row
        .try_get("received_at_micros")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    let canonical_exposure_at_micros: Option<i64> = row
        .try_get("canonical_exposure_at_micros")
        .map_err(|_| EventRepositoryError::CorruptStoredState)?;
    Ok(StoredOnboardingEvent {
        event_id,
        product_user_id,
        ingestion_result,
        diagnostic_reason: diagnostic_reason.map(Into::into),
        canonical_exposure_at: canonical_exposure_at_micros.map(ServerInstant::from_unix_micros),
        received_at: ServerInstant::from_unix_micros(received_at_micros),
        digest,
    })
}

async fn database_now(
    connection: &mut PgConnection,
) -> Result<ServerInstant, EventRepositoryError> {
    let micros: i64 =
        sqlx::query_scalar("SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000000)::bigint")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| EventRepositoryError::Unavailable)?;
    Ok(ServerInstant::from_unix_micros(micros))
}

fn payload_projection(body: &CanonicalEventBody) -> Result<Option<String>, EventRepositoryError> {
    let value = match body {
        CanonicalEventBody::OnboardingStarted => return Ok(None),
        CanonicalEventBody::ExperimentVariantRendered { timing, .. } => match timing {
            CanonicalTimingEvidence::Elapsed { milliseconds } => {
                json_object(&[("elapsed_milliseconds", Value::from(*milliseconds))])?
            }
            CanonicalTimingEvidence::ClockDiscontinuity => {
                json_object(&[("clock_discontinuity", Value::Bool(true))])?
            }
        },
        CanonicalEventBody::ValidationError {
            prevented_action,
            issue_codes,
        } => {
            let mut codes: Vec<Value> = issue_codes
                .iter()
                .map(|code| Value::from(code.as_str()))
                .collect();
            codes.sort_by(|left, right| left.as_str().cmp(&right.as_str()));
            json_object(&[
                ("prevented_action", Value::from(prevented_action.as_str())),
                ("issue_codes", Value::Array(codes)),
            ])?
        }
        CanonicalEventBody::OnboardingCompleted {
            language_set_version,
            ..
        } => json_object(&[("language_set_version", Value::from(*language_set_version))])?,
        CanonicalEventBody::OnboardingExited { reason } => {
            json_object(&[("reason", Value::from(reason.as_str()))])?
        }
        CanonicalEventBody::SafeFallbackRendered {
            reason,
            failed_section_id,
        } => {
            let section = failed_section_id
                .as_ref()
                .map(|id| Value::from(id.as_str()))
                .unwrap_or(Value::Null);
            json_object(&[
                ("reason", Value::from(reason.as_str())),
                ("failed_section_id", section),
            ])?
        }
        CanonicalEventBody::SynchronizationFailed {
            result_code,
            retryable,
            attempt_number,
        } => json_object(&[
            ("result_code", Value::from(result_code.as_str())),
            ("retryable", Value::from(*retryable)),
            ("attempt_number", Value::from(*attempt_number)),
        ])?,
    };
    let encoded = serde_json::to_string(&value).map_err(|_| EventRepositoryError::InvalidInput)?;
    if encoded.len() > MAXIMUM_PAYLOAD_PROJECTION_BYTES {
        return Err(EventRepositoryError::InvalidInput);
    }
    Ok(Some(encoded))
}

fn json_object(fields: &[(&str, Value)]) -> Result<Value, EventRepositoryError> {
    let mut map = Map::new();
    for (key, value) in fields {
        map.insert((*key).to_owned(), value.clone());
    }
    Ok(Value::Object(map))
}

fn validate_diagnostic_reason(reason: &str) -> Result<Box<str>, EventRepositoryError> {
    let chars = reason.chars().count();
    if chars == 0 || chars > MAXIMUM_DIAGNOSTIC_REASON_CHARS {
        return Err(EventRepositoryError::InvalidInput);
    }
    if !reason
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return Err(EventRepositoryError::InvalidInput);
    }
    Ok(reason.into())
}

fn parse_schema_version(value: &str) -> Result<i32, EventRepositoryError> {
    let parsed: i32 = value
        .parse()
        .map_err(|_| EventRepositoryError::InvalidInput)?;
    if parsed <= 0 {
        return Err(EventRepositoryError::InvalidInput);
    }
    Ok(parsed)
}

fn parse_digest_version(value: &str) -> Result<u8, EventRepositoryError> {
    if value == EVENT_DIGEST_HASH_RULE_VERSION {
        return Ok(EVENT_DIGEST_ENCODING_VERSION);
    }
    value
        .strip_prefix(DIGEST_VERSION_PREFIX)
        .and_then(|version| version.parse().ok())
        .filter(|version| *version == EVENT_DIGEST_ENCODING_VERSION)
        .ok_or(EventRepositoryError::CorruptStoredState)
}

fn map_digest_create(error: EventDigestError) -> EventRepositoryError {
    match error {
        EventDigestError::InvalidConfiguration => EventRepositoryError::InvalidInput,
        EventDigestError::UnknownKey
        | EventDigestError::ExpiredKey
        | EventDigestError::InsufficientVerificationCoverage
        | EventDigestError::WrongPurpose => EventRepositoryError::DigestUnavailable,
        EventDigestError::MalformedDigest
        | EventDigestError::MalformedKeyId
        | EventDigestError::UnsupportedVersion
        | EventDigestError::PayloadMismatch => EventRepositoryError::CorruptStoredState,
    }
}

fn map_persisted_digest(error: EventDigestError) -> EventRepositoryError {
    match error {
        EventDigestError::MalformedDigest
        | EventDigestError::MalformedKeyId
        | EventDigestError::UnsupportedVersion => EventRepositoryError::CorruptStoredState,
        EventDigestError::PayloadMismatch => EventRepositoryError::CorruptStoredState,
        EventDigestError::InvalidConfiguration
        | EventDigestError::UnknownKey
        | EventDigestError::ExpiredKey
        | EventDigestError::InsufficientVerificationCoverage
        | EventDigestError::WrongPurpose => EventRepositoryError::DigestUnavailable,
    }
}

fn classify_write(error: sqlx::Error) -> EventRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            EventRepositoryError::Conflict
        }
        _ => EventRepositoryError::Unavailable,
    }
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

fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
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
    if compact.len() != 32 {
        return None;
    }
    let mut bytes = [0_u8; 16];
    for (index, chunk) in compact.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let high = hex_nibble(chunk[0])?;
        let low = hex_nibble(chunk[1])?;
        bytes[index] = (high << 4) | low;
    }
    Some(bytes)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
