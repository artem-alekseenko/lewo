//! SQLx adapter for non-exposure onboarding product facts (FR-EXP-008, DM-010).
//!
//! Inserts immutable `onboarding.onboarding_product_facts` rows. Uniqueness is
//! `(fact_type, natural_key_digest)` plus session unique indexes for start/exit.
//! The digest is unkeyed SHA-256 over a versioned, length-prefixed layout of
//! high-entropy typed UUID inputs (data-model): session/type for start and exit,
//! session/document for fallback, operation/result for synchronization failure,
//! and source event ID for validation attempts. Insert selects the source event
//! row: that event must belong to `product_user_id`, and any supplied session,
//! document, or operation must match it. A mismatched source returns Conflict
//! and inserts no row. Exact retries return the stored row unchanged. This
//! projection cannot alter profile state.
//!
//! Production module registration remains T160. Counted-exposure pairing lives in
//! `exposure_repository`. Event ingest remains T158/T161.

#![allow(
    dead_code,
    reason = "T160 composition and T161 ingestion consume persist/load; lewo_tests path-includes this module"
)]

use std::fmt;

use sha2::{Digest as _, Sha256};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};

/// Domain separator for the unkeyed product-fact natural-key digest.
pub(crate) const PRODUCT_FACT_NATURAL_KEY_DOMAIN: &[u8] = b"lewo.onboarding.product-fact\0";

/// Digest-format version included in every natural-key hash.
pub(crate) const PRODUCT_FACT_NATURAL_KEY_ENCODING_VERSION: u8 = 1;

const MAXIMUM_BOUNDED_REASON_CHARS: usize = 64;

/// Bounded repository failures. Variants never carry owner, event, or digest bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum ProductFactRepositoryError {
    #[error("onboarding product-fact repository unavailable")]
    Unavailable,
    #[error("stored onboarding product fact is invalid")]
    CorruptStoredState,
    #[error("onboarding product-fact persistence conflict")]
    Conflict,
    #[error("onboarding product-fact input is invalid")]
    InvalidInput,
}

/// Closed product-fact kinds stored in `fact_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProductFactType {
    Start,
    Exit,
    Validation,
    Fallback,
    SyncFailure,
}

impl ProductFactType {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Exit => "exit",
            Self::Validation => "validation",
            Self::Fallback => "fallback",
            Self::SyncFailure => "sync_failure",
        }
    }

    fn parse(value: &str) -> Result<Self, ProductFactRepositoryError> {
        match value {
            "start" => Ok(Self::Start),
            "exit" => Ok(Self::Exit),
            "validation" => Ok(Self::Validation),
            "fallback" => Ok(Self::Fallback),
            "sync_failure" => Ok(Self::SyncFailure),
            _ => Err(ProductFactRepositoryError::CorruptStoredState),
        }
    }
}

/// First insert versus natural-key retry (start/exit/fallback/sync once; validation
/// attempts remain distinct by event ID).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PersistProductFactOutcome {
    Inserted(StoredProductFact),
    AlreadyPresent(StoredProductFact),
}

impl PersistProductFactOutcome {
    #[must_use]
    pub(crate) fn stored_fact(&self) -> &StoredProductFact {
        match self {
            Self::Inserted(fact) | Self::AlreadyPresent(fact) => fact,
        }
    }
}

/// Immutable stored product fact restored for replay.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StoredProductFact {
    fact_id: [u8; 16],
    fact_type: ProductFactType,
    natural_key_digest: [u8; 32],
    product_user_id: ProductUserId,
    event_id: [u8; 16],
    onboarding_session_id: Option<OnboardingSessionId>,
    document_id: Option<ScreenDocumentId>,
    operation_id: Option<OperationId>,
    occurred_at: ServerInstant,
    received_at: ServerInstant,
    bounded_reason: Option<Box<str>>,
}

impl StoredProductFact {
    #[must_use]
    pub(crate) const fn fact_id(&self) -> [u8; 16] {
        self.fact_id
    }

    #[must_use]
    pub(crate) const fn fact_type(&self) -> ProductFactType {
        self.fact_type
    }

    #[must_use]
    pub(crate) const fn natural_key_digest(&self) -> [u8; 32] {
        self.natural_key_digest
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn event_id(&self) -> [u8; 16] {
        self.event_id
    }

    #[must_use]
    pub(crate) const fn onboarding_session_id(&self) -> Option<OnboardingSessionId> {
        self.onboarding_session_id
    }

    #[must_use]
    pub(crate) const fn document_id(&self) -> Option<ScreenDocumentId> {
        self.document_id
    }

    #[must_use]
    pub(crate) const fn operation_id(&self) -> Option<OperationId> {
        self.operation_id
    }

    #[must_use]
    pub(crate) const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub(crate) const fn received_at(&self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub(crate) fn bounded_reason(&self) -> Option<&str> {
        self.bounded_reason.as_deref()
    }
}

impl fmt::Debug for StoredProductFact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredProductFact")
            .field("fact_id", &"REDACTED")
            .field("fact_type", &self.fact_type)
            .field("natural_key_digest", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("event_id", &"REDACTED")
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("operation_id", &self.operation_id)
            .field("occurred_at", &self.occurred_at)
            .field("received_at", &self.received_at)
            .field("bounded_reason", &self.bounded_reason)
            .finish()
    }
}

/// Caller-classified first-use product-fact command. Digest bytes are created here.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistProductFact {
    event_id: [u8; 16],
    product_user_id: ProductUserId,
    fact_type: ProductFactType,
    onboarding_session_id: Option<OnboardingSessionId>,
    document_id: Option<ScreenDocumentId>,
    operation_id: Option<OperationId>,
    occurred_at: ServerInstant,
    bounded_reason: Option<Box<str>>,
}

impl PersistProductFact {
    pub(crate) fn start(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        occurred_at: ServerInstant,
    ) -> Result<Self, ProductFactRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            ProductFactType::Start,
            Some(onboarding_session_id),
            None,
            None,
            occurred_at,
            None,
        )
    }

    pub(crate) fn exit(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        occurred_at: ServerInstant,
        bounded_reason: Option<String>,
    ) -> Result<Self, ProductFactRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            ProductFactType::Exit,
            Some(onboarding_session_id),
            None,
            None,
            occurred_at,
            bounded_reason,
        )
    }

    pub(crate) fn validation(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        onboarding_session_id: Option<OnboardingSessionId>,
        occurred_at: ServerInstant,
        bounded_reason: Option<String>,
    ) -> Result<Self, ProductFactRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            ProductFactType::Validation,
            onboarding_session_id,
            None,
            None,
            occurred_at,
            bounded_reason,
        )
    }

    pub(crate) fn fallback(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        occurred_at: ServerInstant,
        bounded_reason: Option<String>,
    ) -> Result<Self, ProductFactRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            ProductFactType::Fallback,
            Some(onboarding_session_id),
            Some(document_id),
            None,
            occurred_at,
            bounded_reason,
        )
    }

    pub(crate) fn sync_failure(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        operation_id: OperationId,
        occurred_at: ServerInstant,
        bounded_reason: String,
    ) -> Result<Self, ProductFactRepositoryError> {
        Self::new(
            event_id,
            product_user_id,
            ProductFactType::SyncFailure,
            None,
            None,
            Some(operation_id),
            occurred_at,
            Some(bounded_reason),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        event_id: [u8; 16],
        product_user_id: ProductUserId,
        fact_type: ProductFactType,
        onboarding_session_id: Option<OnboardingSessionId>,
        document_id: Option<ScreenDocumentId>,
        operation_id: Option<OperationId>,
        occurred_at: ServerInstant,
        bounded_reason: Option<String>,
    ) -> Result<Self, ProductFactRepositoryError> {
        let bounded_reason = bounded_reason
            .map(|reason| validate_bounded_reason(&reason))
            .transpose()?;
        match fact_type {
            ProductFactType::Start | ProductFactType::Exit => {
                if onboarding_session_id.is_none()
                    || document_id.is_some()
                    || operation_id.is_some()
                {
                    return Err(ProductFactRepositoryError::InvalidInput);
                }
            }
            ProductFactType::Fallback => {
                if onboarding_session_id.is_none()
                    || document_id.is_none()
                    || operation_id.is_some()
                {
                    return Err(ProductFactRepositoryError::InvalidInput);
                }
            }
            ProductFactType::SyncFailure => {
                if operation_id.is_none() || bounded_reason.is_none() {
                    return Err(ProductFactRepositoryError::InvalidInput);
                }
            }
            ProductFactType::Validation => {}
        }
        Ok(Self {
            event_id,
            product_user_id,
            fact_type,
            onboarding_session_id,
            document_id,
            operation_id,
            occurred_at,
            bounded_reason,
        })
    }
}

impl fmt::Debug for PersistProductFact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistProductFact")
            .field("event_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("fact_type", &self.fact_type)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("operation_id", &self.operation_id)
            .field("occurred_at", &self.occurred_at)
            .field("bounded_reason", &self.bounded_reason)
            .finish()
    }
}

/// PostgreSQL implementation of product-fact persist and natural-key replay.
#[derive(Clone)]
pub(crate) struct SqlxProductFactRepository {
    pool: PgPool,
}

impl SqlxProductFactRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Persist or replay inside a caller-owned connection/transaction.
    pub(crate) async fn persist_on(
        &self,
        connection: &mut PgConnection,
        command: PersistProductFact,
    ) -> Result<PersistProductFactOutcome, ProductFactRepositoryError> {
        let digest = natural_key_digest(&command)?;
        match insert_product_fact(connection, &command, &digest).await {
            Ok(Some(stored)) => Ok(PersistProductFactOutcome::Inserted(stored)),
            Ok(None) => {
                if !source_event_bindings_match(connection, &command).await? {
                    return Err(ProductFactRepositoryError::Conflict);
                }
                let existing = load_existing(connection, &command, &digest)
                    .await?
                    .ok_or(ProductFactRepositoryError::CorruptStoredState)?;
                Ok(PersistProductFactOutcome::AlreadyPresent(existing))
            }
            Err(ProductFactRepositoryError::Conflict) => {
                let existing = load_existing(connection, &command, &digest).await?;
                match existing {
                    Some(stored) => Ok(PersistProductFactOutcome::AlreadyPresent(stored)),
                    None => Err(ProductFactRepositoryError::Conflict),
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Persist or replay in a repository-owned transaction.
    pub(crate) async fn persist(
        &self,
        command: PersistProductFact,
    ) -> Result<PersistProductFactOutcome, ProductFactRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ProductFactRepositoryError::Unavailable)?;
        let outcome = self.persist_on(&mut transaction, command).await?;
        transaction
            .commit()
            .await
            .map_err(|_| ProductFactRepositoryError::Unavailable)?;
        Ok(outcome)
    }

    /// Owner-scoped load of the session start fact. Another owner's session is `Ok(None)`.
    pub(crate) async fn load_start(
        &self,
        onboarding_session_id: OnboardingSessionId,
        product_user_id: ProductUserId,
    ) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ProductFactRepositoryError::Unavailable)?;
        load_session_typed(
            connection.as_mut(),
            ProductFactType::Start,
            onboarding_session_id,
            product_user_id,
        )
        .await
    }

    /// Owner-scoped load of the session exit fact.
    pub(crate) async fn load_exit(
        &self,
        onboarding_session_id: OnboardingSessionId,
        product_user_id: ProductUserId,
    ) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ProductFactRepositoryError::Unavailable)?;
        load_session_typed(
            connection.as_mut(),
            ProductFactType::Exit,
            onboarding_session_id,
            product_user_id,
        )
        .await
    }
}

/// Unkeyed SHA-256 over versioned length-prefixed high-entropy typed UUID inputs.
pub(crate) fn product_fact_natural_key_digest(
    fact_type: ProductFactType,
    event_id: [u8; 16],
    onboarding_session_id: Option<OnboardingSessionId>,
    document_id: Option<ScreenDocumentId>,
    operation_id: Option<OperationId>,
    bounded_reason: Option<&str>,
) -> Result<[u8; 32], ProductFactRepositoryError> {
    let mut hasher = Sha256::new();
    hasher.update(PRODUCT_FACT_NATURAL_KEY_DOMAIN);
    hasher.update([PRODUCT_FACT_NATURAL_KEY_ENCODING_VERSION]);
    write_len_prefixed(&mut hasher, fact_type.as_str().as_bytes());
    match fact_type {
        ProductFactType::Start | ProductFactType::Exit => {
            let session = onboarding_session_id.ok_or(ProductFactRepositoryError::InvalidInput)?;
            write_len_prefixed(&mut hasher, &session.as_bytes());
        }
        ProductFactType::Fallback => {
            let session = onboarding_session_id.ok_or(ProductFactRepositoryError::InvalidInput)?;
            let document = document_id.ok_or(ProductFactRepositoryError::InvalidInput)?;
            write_len_prefixed(&mut hasher, &session.as_bytes());
            write_len_prefixed(&mut hasher, &document.as_bytes());
        }
        ProductFactType::SyncFailure => {
            let operation = operation_id.ok_or(ProductFactRepositoryError::InvalidInput)?;
            let result = bounded_reason.ok_or(ProductFactRepositoryError::InvalidInput)?;
            write_len_prefixed(&mut hasher, &operation.as_bytes());
            write_len_prefixed(&mut hasher, result.as_bytes());
        }
        ProductFactType::Validation => {
            write_len_prefixed(&mut hasher, &event_id);
        }
    }
    Ok(hasher.finalize().into())
}

fn natural_key_digest(
    command: &PersistProductFact,
) -> Result<[u8; 32], ProductFactRepositoryError> {
    product_fact_natural_key_digest(
        command.fact_type,
        command.event_id,
        command.onboarding_session_id,
        command.document_id,
        command.operation_id,
        command.bounded_reason.as_deref(),
    )
}

fn write_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u32).to_be_bytes());
    hasher.update(bytes);
}

async fn insert_product_fact(
    connection: &mut PgConnection,
    command: &PersistProductFact,
    digest: &[u8; 32],
) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
    let result = sqlx::query(
        "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, document_id, operation_id, occurred_at, received_at,
                bounded_reason)
             SELECT
                pg_catalog.gen_random_uuid(), $1, $2, source.product_user_id, source.event_id,
                $5::uuid, $6::uuid, $7::uuid,
                TIMESTAMPTZ 'epoch' + $8 * INTERVAL '1 microsecond',
                clock_timestamp(),
                $9
               FROM onboarding.onboarding_event_ingestions AS source
              WHERE source.event_id = $4::uuid
                AND source.product_user_id = $3::uuid
                AND ($5::uuid IS NULL OR source.onboarding_session_id = $5::uuid)
                AND ($6::uuid IS NULL OR source.document_id = $6::uuid)
                AND ($7::uuid IS NULL OR source.operation_id = $7::uuid)
              LIMIT 1
             ON CONFLICT (fact_type, natural_key_digest) DO NOTHING
             RETURNING fact_id::pg_catalog.text AS fact_id,
                       fact_type,
                       natural_key_digest,
                       product_user_id::pg_catalog.text AS product_user_id,
                       event_id::pg_catalog.text AS event_id,
                       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                       document_id::pg_catalog.text AS document_id,
                       operation_id::pg_catalog.text AS operation_id,
                       (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
                       (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                       bounded_reason",
    )
    .bind(command.fact_type.as_str())
    .bind(digest.as_slice())
    .bind(uuid_text(command.product_user_id.as_bytes()))
    .bind(uuid_text(&command.event_id))
    .bind(
        command
            .onboarding_session_id
            .map(|id| uuid_text(&id.as_bytes())),
    )
    .bind(command.document_id.map(|id| uuid_text(&id.as_bytes())))
    .bind(command.operation_id.map(|id| uuid_text(&id.as_bytes())))
    .bind(command.occurred_at.as_unix_micros())
    .bind(command.bounded_reason.as_deref())
    .fetch_optional(&mut *connection)
    .await;

    match result {
        Ok(Some(row)) => Ok(Some(parse_product_fact(&row)?)),
        Ok(None) => Ok(None),
        Err(error) => Err(classify_write(error)),
    }
}

async fn source_event_bindings_match(
    connection: &mut PgConnection,
    command: &PersistProductFact,
) -> Result<bool, ProductFactRepositoryError> {
    let matched: Option<i32> = sqlx::query_scalar(
        "SELECT 1
           FROM onboarding.onboarding_event_ingestions
          WHERE event_id = $1::uuid
            AND product_user_id = $2::uuid
            AND ($3::uuid IS NULL OR onboarding_session_id = $3::uuid)
            AND ($4::uuid IS NULL OR document_id = $4::uuid)
            AND ($5::uuid IS NULL OR operation_id = $5::uuid)
          LIMIT 1",
    )
    .bind(uuid_text(&command.event_id))
    .bind(uuid_text(command.product_user_id.as_bytes()))
    .bind(
        command
            .onboarding_session_id
            .map(|id| uuid_text(&id.as_bytes())),
    )
    .bind(command.document_id.map(|id| uuid_text(&id.as_bytes())))
    .bind(command.operation_id.map(|id| uuid_text(&id.as_bytes())))
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| ProductFactRepositoryError::Unavailable)?;
    Ok(matched.is_some())
}

async fn load_existing(
    connection: &mut PgConnection,
    command: &PersistProductFact,
    digest: &[u8; 32],
) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
    if let Some(stored) = load_by_natural_key(connection, command.fact_type, digest).await? {
        if stored.product_user_id != command.product_user_id {
            return Err(ProductFactRepositoryError::Conflict);
        }
        return Ok(Some(stored));
    }
    if matches!(
        command.fact_type,
        ProductFactType::Start | ProductFactType::Exit
    ) && let Some(session) = command.onboarding_session_id
    {
        return load_session_typed(
            connection,
            command.fact_type,
            session,
            command.product_user_id,
        )
        .await;
    }
    Ok(None)
}

async fn load_by_natural_key(
    connection: &mut PgConnection,
    fact_type: ProductFactType,
    digest: &[u8; 32],
) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
    let rows = sqlx::query(
        "SELECT fact_id::pg_catalog.text AS fact_id,
                fact_type,
                natural_key_digest,
                product_user_id::pg_catalog.text AS product_user_id,
                event_id::pg_catalog.text AS event_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                operation_id::pg_catalog.text AS operation_id,
                (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
                (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                bounded_reason
           FROM onboarding.onboarding_product_facts
          WHERE fact_type = $1
            AND natural_key_digest = $2
          LIMIT 2",
    )
    .bind(fact_type.as_str())
    .bind(digest.as_slice())
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| ProductFactRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_product_fact(row)?)),
        _ => Err(ProductFactRepositoryError::CorruptStoredState),
    }
}

async fn load_session_typed(
    connection: &mut PgConnection,
    fact_type: ProductFactType,
    onboarding_session_id: OnboardingSessionId,
    product_user_id: ProductUserId,
) -> Result<Option<StoredProductFact>, ProductFactRepositoryError> {
    let rows = sqlx::query(
        "SELECT fact_id::pg_catalog.text AS fact_id,
                fact_type,
                natural_key_digest,
                product_user_id::pg_catalog.text AS product_user_id,
                event_id::pg_catalog.text AS event_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                operation_id::pg_catalog.text AS operation_id,
                (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
                (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                bounded_reason
           FROM onboarding.onboarding_product_facts
          WHERE fact_type = $1
            AND onboarding_session_id = $2::uuid
          LIMIT 2",
    )
    .bind(fact_type.as_str())
    .bind(uuid_text(&onboarding_session_id.as_bytes()))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| ProductFactRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => {
            let stored = parse_product_fact(row)?;
            if stored.product_user_id != product_user_id {
                return Ok(None);
            }
            Ok(Some(stored))
        }
        _ => Err(ProductFactRepositoryError::CorruptStoredState),
    }
}

fn parse_product_fact(row: &PgRow) -> Result<StoredProductFact, ProductFactRepositoryError> {
    let fact_id_text: String = row
        .try_get("fact_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let fact_id =
        parse_uuid_text(&fact_id_text).ok_or(ProductFactRepositoryError::CorruptStoredState)?;
    let fact_type_text: String = row
        .try_get("fact_type")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let fact_type = ProductFactType::parse(&fact_type_text)?;
    let digest_bytes: Vec<u8> = row
        .try_get("natural_key_digest")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let natural_key_digest: [u8; 32] = digest_bytes
        .try_into()
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let product_user_text: String = row
        .try_get("product_user_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let product_user_id = ProductUserId::from_bytes(
        parse_uuid_text(&product_user_text)
            .ok_or(ProductFactRepositoryError::CorruptStoredState)?,
    );
    let event_id_text: String = row
        .try_get("event_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let event_id =
        parse_uuid_text(&event_id_text).ok_or(ProductFactRepositoryError::CorruptStoredState)?;
    let session_text: Option<String> = row
        .try_get("onboarding_session_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let onboarding_session_id = session_text
        .map(|value| {
            parse_uuid_text(&value)
                .map(OnboardingSessionId::from_bytes)
                .ok_or(ProductFactRepositoryError::CorruptStoredState)
        })
        .transpose()?;
    let document_text: Option<String> = row
        .try_get("document_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let document_id = document_text
        .map(|value| {
            parse_uuid_text(&value)
                .map(ScreenDocumentId::from_bytes)
                .ok_or(ProductFactRepositoryError::CorruptStoredState)
        })
        .transpose()?;
    let operation_text: Option<String> = row
        .try_get("operation_id")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let operation_id = operation_text
        .map(|value| {
            parse_uuid_text(&value)
                .map(OperationId::from_bytes)
                .ok_or(ProductFactRepositoryError::CorruptStoredState)
        })
        .transpose()?;
    let occurred_at_micros: i64 = row
        .try_get("occurred_at_micros")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let received_at_micros: i64 = row
        .try_get("received_at_micros")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    let bounded_reason: Option<String> = row
        .try_get("bounded_reason")
        .map_err(|_| ProductFactRepositoryError::CorruptStoredState)?;
    Ok(StoredProductFact {
        fact_id,
        fact_type,
        natural_key_digest,
        product_user_id,
        event_id,
        onboarding_session_id,
        document_id,
        operation_id,
        occurred_at: ServerInstant::from_unix_micros(occurred_at_micros),
        received_at: ServerInstant::from_unix_micros(received_at_micros),
        bounded_reason: bounded_reason.map(Into::into),
    })
}

fn validate_bounded_reason(reason: &str) -> Result<Box<str>, ProductFactRepositoryError> {
    let chars = reason.chars().count();
    if chars == 0 || chars > MAXIMUM_BOUNDED_REASON_CHARS {
        return Err(ProductFactRepositoryError::InvalidInput);
    }
    if !reason
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return Err(ProductFactRepositoryError::InvalidInput);
    }
    Ok(reason.into())
}

fn classify_write(error: sqlx::Error) -> ProductFactRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            ProductFactRepositoryError::Conflict
        }
        _ => ProductFactRepositoryError::Unavailable,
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
