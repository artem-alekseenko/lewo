//! SQLx adapter for profile completion projections (DM-012, data-model).
//!
//! Inserts immutable `onboarding.profile_completion_projections` rows keyed by
//! `language_set_id`, which deduplicates `FirstLanguageSetAcceptedV1`.
//! `source_event_id` is unique. Duplicate delivery is harmless: the first insert
//! wins and exact retries return that row without UPDATE. Completion remains
//! authoritative even when analytics delivery is delayed. Derived experiment
//! outcomes (completion versus abandonment exclusivity, exit not independent)
//! remain T174; this adapter stores the projection only.
//!
//! Identifiers are copied from the versioned profile-outbox event. This adapter
//! does not invent `language_set_id` or `source_event_id` and does not read
//! private `language_profile` tables. Production module registration remains T172.

#![allow(
    dead_code,
    reason = "T172 composition and T173 delivery consume persist/load; lewo_tests path-includes this module"
)]

use std::fmt;

use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};

/// Bounded repository failures. Variants never carry owner, event, or digest bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum CompletionProjectionRepositoryError {
    #[error("onboarding completion-projection repository unavailable")]
    Unavailable,
    #[error("stored completion projection is invalid")]
    CorruptStoredState,
    #[error("onboarding completion-projection persistence conflict")]
    Conflict,
    #[error("onboarding completion-projection input is invalid")]
    InvalidInput,
}

/// Accepted-first LanguageSet identity copied from the profile-outbox event.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LanguageSetId([u8; 16]);

impl LanguageSetId {
    #[must_use]
    pub(crate) const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub(crate) const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for LanguageSetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LanguageSetId([REDACTED])")
    }
}

/// Consumed profile-outbox event identity (`source_event_id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ProfileCompletionSourceEventId([u8; 16]);

impl ProfileCompletionSourceEventId {
    #[must_use]
    pub(crate) const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub(crate) const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ProfileCompletionSourceEventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProfileCompletionSourceEventId([REDACTED])")
    }
}

/// First insert versus `language_set_id` retry (ADR-0002, DM-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PersistCompletionProjectionOutcome {
    Inserted(ProfileCompletionProjection),
    AlreadyPresent(ProfileCompletionProjection),
}

impl PersistCompletionProjectionOutcome {
    #[must_use]
    pub(crate) fn stored_projection(&self) -> &ProfileCompletionProjection {
        match self {
            Self::Inserted(projection) | Self::AlreadyPresent(projection) => projection,
        }
    }
}

/// Immutable completion projection restored for replay and late association.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProfileCompletionProjection {
    language_set_id: LanguageSetId,
    source_event_id: ProfileCompletionSourceEventId,
    product_user_id: ProductUserId,
    operation_id: OperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    accepted_at: ServerInstant,
    consumed_at: ServerInstant,
}

impl ProfileCompletionProjection {
    #[must_use]
    pub(crate) const fn language_set_id(&self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub(crate) const fn source_event_id(&self) -> ProfileCompletionSourceEventId {
        self.source_event_id
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    #[must_use]
    pub(crate) const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub(crate) const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub(crate) const fn accepted_at(&self) -> ServerInstant {
        self.accepted_at
    }

    #[must_use]
    pub(crate) const fn consumed_at(&self) -> ServerInstant {
        self.consumed_at
    }
}

impl fmt::Debug for ProfileCompletionProjection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileCompletionProjection")
            .field("language_set_id", &"REDACTED")
            .field("source_event_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("operation_id", &self.operation_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("accepted_at", &self.accepted_at)
            .field("consumed_at", &self.consumed_at)
            .finish()
    }
}

/// First-use completion-projection command. Worker time is assigned by PostgreSQL.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistCompletionProjection {
    language_set_id: LanguageSetId,
    source_event_id: ProfileCompletionSourceEventId,
    product_user_id: ProductUserId,
    operation_id: OperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    accepted_at: ServerInstant,
}

impl PersistCompletionProjection {
    #[allow(
        clippy::too_many_arguments,
        reason = "command carries the closed FirstLanguageSetAcceptedV1 identifier set"
    )]
    pub(crate) fn new(
        language_set_id: LanguageSetId,
        source_event_id: ProfileCompletionSourceEventId,
        product_user_id: ProductUserId,
        operation_id: OperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        accepted_at: ServerInstant,
    ) -> Self {
        Self {
            language_set_id,
            source_event_id,
            product_user_id,
            operation_id,
            onboarding_session_id,
            document_id,
            accepted_at,
        }
    }
}

impl fmt::Debug for PersistCompletionProjection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistCompletionProjection")
            .field("language_set_id", &"REDACTED")
            .field("source_event_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("operation_id", &self.operation_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("accepted_at", &self.accepted_at)
            .finish()
    }
}

/// PostgreSQL implementation of completion-projection persist and LanguageSet replay.
#[derive(Clone)]
pub(crate) struct SqlxCompletionProjectionRepository {
    pool: PgPool,
}

impl SqlxCompletionProjectionRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Persist or replay inside a caller-owned connection/transaction.
    ///
    /// Profile-outbox delivery (T173) must share this transaction with consumer
    /// handling so the projection and onboarding-side handling commit together.
    pub(crate) async fn persist_on(
        &self,
        connection: &mut PgConnection,
        command: PersistCompletionProjection,
    ) -> Result<PersistCompletionProjectionOutcome, CompletionProjectionRepositoryError> {
        match insert_completion_projection(connection, &command).await {
            Ok(Some(stored)) => Ok(PersistCompletionProjectionOutcome::Inserted(stored)),
            Ok(None) => {
                let existing = load_by_language_set_id(connection, command.language_set_id)
                    .await?
                    .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?;
                Ok(PersistCompletionProjectionOutcome::AlreadyPresent(existing))
            }
            // Unique/check failures abort the current PostgreSQL transaction.
            // Do not query again on this connection; `source_event_id` reuse is Conflict.
            Err(error) => Err(error),
        }
    }

    /// Persist or replay in a repository-owned transaction.
    pub(crate) async fn persist(
        &self,
        command: PersistCompletionProjection,
    ) -> Result<PersistCompletionProjectionOutcome, CompletionProjectionRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
        let outcome = self.persist_on(&mut transaction, command).await?;
        transaction
            .commit()
            .await
            .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
        Ok(outcome)
    }

    /// Load the projection that deduplicates one accepted first LanguageSet.
    pub(crate) async fn load_by_language_set_id(
        &self,
        language_set_id: LanguageSetId,
    ) -> Result<Option<ProfileCompletionProjection>, CompletionProjectionRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
        load_by_language_set_id(connection.as_mut(), language_set_id).await
    }

    /// Load the projection created from one consumed profile-outbox event.
    pub(crate) async fn load_by_source_event_id(
        &self,
        source_event_id: ProfileCompletionSourceEventId,
    ) -> Result<Option<ProfileCompletionProjection>, CompletionProjectionRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
        load_by_source_event_id(connection.as_mut(), source_event_id).await
    }
}

async fn insert_completion_projection(
    connection: &mut PgConnection,
    command: &PersistCompletionProjection,
) -> Result<Option<ProfileCompletionProjection>, CompletionProjectionRepositoryError> {
    let result = sqlx::query(
        "INSERT INTO onboarding.profile_completion_projections(
                language_set_id, source_event_id, product_user_id, operation_id,
                onboarding_session_id, document_id, accepted_at, consumed_at)
             VALUES (
                $1::uuid, $2::uuid, $3::uuid, $4::uuid,
                $5::uuid, $6::uuid,
                TIMESTAMPTZ 'epoch' + $7 * INTERVAL '1 microsecond',
                pg_catalog.clock_timestamp())
             ON CONFLICT (language_set_id) DO NOTHING
             RETURNING language_set_id::pg_catalog.text AS language_set_id,
                       source_event_id::pg_catalog.text AS source_event_id,
                       product_user_id::pg_catalog.text AS product_user_id,
                       operation_id::pg_catalog.text AS operation_id,
                       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                       document_id::pg_catalog.text AS document_id,
                       (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint AS accepted_at_micros,
                       (EXTRACT(EPOCH FROM consumed_at) * 1000000)::bigint AS consumed_at_micros",
    )
    .bind(uuid_text(&command.language_set_id.as_bytes()))
    .bind(uuid_text(&command.source_event_id.as_bytes()))
    .bind(uuid_text(command.product_user_id.as_bytes()))
    .bind(uuid_text(&command.operation_id.as_bytes()))
    .bind(uuid_text(&command.onboarding_session_id.as_bytes()))
    .bind(uuid_text(&command.document_id.as_bytes()))
    .bind(command.accepted_at.as_unix_micros())
    .fetch_optional(&mut *connection)
    .await;

    match result {
        Ok(Some(row)) => Ok(Some(parse_completion_projection(&row)?)),
        Ok(None) => Ok(None),
        Err(error) => Err(classify_write(error)),
    }
}

async fn load_by_language_set_id(
    connection: &mut PgConnection,
    language_set_id: LanguageSetId,
) -> Result<Option<ProfileCompletionProjection>, CompletionProjectionRepositoryError> {
    let rows = sqlx::query(
        "SELECT language_set_id::pg_catalog.text AS language_set_id,
                source_event_id::pg_catalog.text AS source_event_id,
                product_user_id::pg_catalog.text AS product_user_id,
                operation_id::pg_catalog.text AS operation_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint AS accepted_at_micros,
                (EXTRACT(EPOCH FROM consumed_at) * 1000000)::bigint AS consumed_at_micros
           FROM onboarding.profile_completion_projections
          WHERE language_set_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&language_set_id.as_bytes()))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_completion_projection(row)?)),
        _ => Err(CompletionProjectionRepositoryError::CorruptStoredState),
    }
}

async fn load_by_source_event_id(
    connection: &mut PgConnection,
    source_event_id: ProfileCompletionSourceEventId,
) -> Result<Option<ProfileCompletionProjection>, CompletionProjectionRepositoryError> {
    let rows = sqlx::query(
        "SELECT language_set_id::pg_catalog.text AS language_set_id,
                source_event_id::pg_catalog.text AS source_event_id,
                product_user_id::pg_catalog.text AS product_user_id,
                operation_id::pg_catalog.text AS operation_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint AS accepted_at_micros,
                (EXTRACT(EPOCH FROM consumed_at) * 1000000)::bigint AS consumed_at_micros
           FROM onboarding.profile_completion_projections
          WHERE source_event_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&source_event_id.as_bytes()))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CompletionProjectionRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_completion_projection(row)?)),
        _ => Err(CompletionProjectionRepositoryError::CorruptStoredState),
    }
}

fn parse_completion_projection(
    row: &PgRow,
) -> Result<ProfileCompletionProjection, CompletionProjectionRepositoryError> {
    let language_set_text: String = row
        .try_get("language_set_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let language_set_id = LanguageSetId::from_bytes(
        parse_uuid_text(&language_set_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let source_event_text: String = row
        .try_get("source_event_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let source_event_id = ProfileCompletionSourceEventId::from_bytes(
        parse_uuid_text(&source_event_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let product_user_text: String = row
        .try_get("product_user_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let product_user_id = ProductUserId::from_bytes(
        parse_uuid_text(&product_user_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let operation_text: String = row
        .try_get("operation_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let operation_id = OperationId::from_bytes(
        parse_uuid_text(&operation_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let session_text: String = row
        .try_get("onboarding_session_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let onboarding_session_id = OnboardingSessionId::from_bytes(
        parse_uuid_text(&session_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let document_text: String = row
        .try_get("document_id")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let document_id = ScreenDocumentId::from_bytes(
        parse_uuid_text(&document_text)
            .ok_or(CompletionProjectionRepositoryError::CorruptStoredState)?,
    );
    let accepted_at_micros: i64 = row
        .try_get("accepted_at_micros")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    let consumed_at_micros: i64 = row
        .try_get("consumed_at_micros")
        .map_err(|_| CompletionProjectionRepositoryError::CorruptStoredState)?;
    if consumed_at_micros < accepted_at_micros {
        return Err(CompletionProjectionRepositoryError::CorruptStoredState);
    }
    Ok(ProfileCompletionProjection {
        language_set_id,
        source_event_id,
        product_user_id,
        operation_id,
        onboarding_session_id,
        document_id,
        accepted_at: ServerInstant::from_unix_micros(accepted_at_micros),
        consumed_at: ServerInstant::from_unix_micros(consumed_at_micros),
    })
}

fn classify_write(error: sqlx::Error) -> CompletionProjectionRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            CompletionProjectionRepositoryError::Conflict
        }
        _ => CompletionProjectionRepositoryError::Unavailable,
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
