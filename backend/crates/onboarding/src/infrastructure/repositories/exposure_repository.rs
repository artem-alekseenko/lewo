//! SQLx adapter for counted experiment exposures (FR-EXP-008, DM-010).
//!
//! Inserts immutable `onboarding.counted_exposures` rows keyed by
//! `(product_user_id, experiment_id, experiment_version)`. First insert stores one
//! counted exposure. Exact retries return that row unchanged and never UPDATE.
//! Rendering a different variant does not create a second row. Assignment, document
//! receipt, and cache storage create no row here.
//!
//! Counted first-use event ingestions must commit with the matching exposure in the
//! same transaction (`persist_on`). Production module registration remains T160.

#![allow(
    dead_code,
    reason = "T160 composition and T161 ingestion consume persist/load; lewo_tests path-includes this module"
)]

use std::fmt;

use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion,
};
use crate::domain::screen_document::{OnboardingSessionId, ScreenDocumentId};

const MAXIMUM_TIMING_RULE_VERSION_CHARS: usize = 128;

/// Bounded repository failures. Variants never carry owner, event, or digest bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum CountedExposureRepositoryError {
    #[error("onboarding counted-exposure repository unavailable")]
    Unavailable,
    #[error("stored counted exposure is invalid")]
    CorruptStoredState,
    #[error("onboarding counted-exposure persistence conflict")]
    Conflict,
    #[error("onboarding counted-exposure input is invalid")]
    InvalidInput,
}

/// Reviewed exposure timing classification persisted with the counted row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExposureTimingMode {
    OnlineReceived,
    OfflineAnchored,
}

impl ExposureTimingMode {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::OnlineReceived => "online_received",
            Self::OfflineAnchored => "offline_anchored",
        }
    }

    fn parse(value: &str) -> Result<Self, CountedExposureRepositoryError> {
        match value {
            "online_received" => Ok(Self::OnlineReceived),
            "offline_anchored" => Ok(Self::OfflineAnchored),
            _ => Err(CountedExposureRepositoryError::CorruptStoredState),
        }
    }
}

/// Bounded timing-rule version stored with the counted row.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TimingRuleVersion(Box<str>);

impl TimingRuleVersion {
    pub(crate) fn try_from_stored(value: &str) -> Result<Self, CountedExposureRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_TIMING_RULE_VERSION_CHARS {
            return Err(CountedExposureRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    fn try_from_input(value: &str) -> Result<Self, CountedExposureRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_TIMING_RULE_VERSION_CHARS {
            return Err(CountedExposureRepositoryError::InvalidInput);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TimingRuleVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TimingRuleVersion").field(&self.0).finish()
    }
}

/// First insert versus sticky user/experiment/version retry (DM-010, FR-EXP-008).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PersistCountedExposureOutcome {
    Inserted(CountedExposure),
    AlreadyPresent(CountedExposure),
}

impl PersistCountedExposureOutcome {
    #[must_use]
    pub(crate) fn stored_exposure(&self) -> &CountedExposure {
        match self {
            Self::Inserted(exposure) | Self::AlreadyPresent(exposure) => exposure,
        }
    }
}

/// Immutable counted exposure restored for replay.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CountedExposure {
    counted_exposure_id: [u8; 16],
    product_user_id: ProductUserId,
    experiment_id: LanguageProfileOnboardingExperimentId,
    experiment_version: LanguageProfileOnboardingExperimentVersion,
    assignment_id: ExperimentAssignmentId,
    event_id: [u8; 16],
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    variant: ExperimentAssignmentVariant,
    canonical_exposure_at: ServerInstant,
    received_at: ServerInstant,
    timing_mode: ExposureTimingMode,
    timing_rule_version: TimingRuleVersion,
}

impl CountedExposure {
    #[must_use]
    pub(crate) const fn counted_exposure_id(&self) -> [u8; 16] {
        self.counted_exposure_id
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn experiment_id(&self) -> LanguageProfileOnboardingExperimentId {
        self.experiment_id
    }

    #[must_use]
    pub(crate) const fn experiment_version(&self) -> LanguageProfileOnboardingExperimentVersion {
        self.experiment_version
    }

    #[must_use]
    pub(crate) const fn assignment_id(&self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub(crate) const fn event_id(&self) -> [u8; 16] {
        self.event_id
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
    pub(crate) const fn variant(&self) -> ExperimentAssignmentVariant {
        self.variant
    }

    #[must_use]
    pub(crate) const fn canonical_exposure_at(&self) -> ServerInstant {
        self.canonical_exposure_at
    }

    #[must_use]
    pub(crate) const fn received_at(&self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub(crate) const fn timing_mode(&self) -> ExposureTimingMode {
        self.timing_mode
    }

    #[must_use]
    pub(crate) fn timing_rule_version(&self) -> &TimingRuleVersion {
        &self.timing_rule_version
    }
}

impl fmt::Debug for CountedExposure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CountedExposure")
            .field("counted_exposure_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("assignment_id", &self.assignment_id)
            .field("event_id", &"REDACTED")
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("variant", &self.variant)
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .field("received_at", &self.received_at)
            .field("timing_mode", &self.timing_mode)
            .field("timing_rule_version", &self.timing_rule_version)
            .finish()
    }
}

/// First-use counted-exposure command. Server generates identity; receipt time is
/// the same instant used for exposure classification.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistCountedExposure {
    product_user_id: ProductUserId,
    assignment_id: ExperimentAssignmentId,
    event_id: [u8; 16],
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    variant: ExperimentAssignmentVariant,
    canonical_exposure_at: ServerInstant,
    received_at: ServerInstant,
    timing_mode: ExposureTimingMode,
    timing_rule_version: TimingRuleVersion,
}

impl PersistCountedExposure {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        product_user_id: ProductUserId,
        assignment_id: ExperimentAssignmentId,
        event_id: [u8; 16],
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        variant: ExperimentAssignmentVariant,
        canonical_exposure_at: ServerInstant,
        received_at: ServerInstant,
        timing_mode: ExposureTimingMode,
        timing_rule_version: &str,
    ) -> Result<Self, CountedExposureRepositoryError> {
        Ok(Self {
            product_user_id,
            assignment_id,
            event_id,
            onboarding_session_id,
            document_id,
            variant,
            canonical_exposure_at,
            received_at,
            timing_mode,
            timing_rule_version: TimingRuleVersion::try_from_input(timing_rule_version)?,
        })
    }
}

impl fmt::Debug for PersistCountedExposure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistCountedExposure")
            .field("product_user_id", &"REDACTED")
            .field("assignment_id", &self.assignment_id)
            .field("event_id", &"REDACTED")
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("document_id", &self.document_id)
            .field("variant", &self.variant)
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .field("received_at", &self.received_at)
            .field("timing_mode", &self.timing_mode)
            .field("timing_rule_version", &self.timing_rule_version)
            .finish()
    }
}

/// PostgreSQL implementation of counted-exposure persist and sticky replay.
#[derive(Clone)]
pub(crate) struct SqlxCountedExposureRepository {
    pool: PgPool,
}

impl SqlxCountedExposureRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Persist or replay inside a caller-owned connection/transaction.
    ///
    /// Counted first-use event ingestions must share this transaction (T161).
    pub(crate) async fn persist_on(
        &self,
        connection: &mut PgConnection,
        command: PersistCountedExposure,
    ) -> Result<PersistCountedExposureOutcome, CountedExposureRepositoryError> {
        match insert_counted_exposure(connection, &command).await {
            Ok(Some(stored)) => Ok(PersistCountedExposureOutcome::Inserted(stored)),
            Ok(None) => {
                let existing = load_sticky(connection, command.product_user_id)
                    .await?
                    .ok_or(CountedExposureRepositoryError::CorruptStoredState)?;
                Ok(PersistCountedExposureOutcome::AlreadyPresent(existing))
            }
            Err(CountedExposureRepositoryError::Conflict) => {
                let existing = load_sticky(connection, command.product_user_id).await?;
                match existing {
                    Some(stored) => Ok(PersistCountedExposureOutcome::AlreadyPresent(stored)),
                    None => Err(CountedExposureRepositoryError::Conflict),
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Owner-scoped load of the version-1 layout-experiment counted exposure.
    pub(crate) async fn load_language_profile_onboarding_exposure(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<CountedExposure>, CountedExposureRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| CountedExposureRepositoryError::Unavailable)?;
        load_sticky(connection.as_mut(), product_user_id).await
    }

    /// Load the counted exposure that was committed with a specific event ID.
    ///
    /// Exact event retries reconstruct timing mode from this row (FR-EXP-011,
    /// FM-EXP-002). The event-ingestion table does not store `timing_mode`.
    #[allow(clippy::unused_self)]
    pub(crate) async fn load_by_event_id_on(
        &self,
        connection: &mut PgConnection,
        event_id: [u8; 16],
    ) -> Result<Option<CountedExposure>, CountedExposureRepositoryError> {
        load_by_event_id(connection, event_id).await
    }
}

async fn insert_counted_exposure(
    connection: &mut PgConnection,
    command: &PersistCountedExposure,
) -> Result<Option<CountedExposure>, CountedExposureRepositoryError> {
    let result = sqlx::query(
        "INSERT INTO onboarding.counted_exposures(
                counted_exposure_id, product_user_id, experiment_id, experiment_version,
                assignment_id, event_id, onboarding_session_id, document_id, variant,
                canonical_exposure_at, received_at, timing_mode, timing_rule_version)
             VALUES (
                pg_catalog.gen_random_uuid(), $1::uuid, $2, $3,
                $4::uuid, $5::uuid, $6::uuid, $7::uuid, $8,
                TIMESTAMPTZ 'epoch' + $9 * INTERVAL '1 microsecond',
                TIMESTAMPTZ 'epoch' + $10 * INTERVAL '1 microsecond',
                $11, $12)
             ON CONFLICT (product_user_id, experiment_id, experiment_version) DO NOTHING
             RETURNING counted_exposure_id::pg_catalog.text AS counted_exposure_id,
                       product_user_id::pg_catalog.text AS product_user_id,
                       experiment_id,
                       experiment_version,
                       assignment_id::pg_catalog.text AS assignment_id,
                       event_id::pg_catalog.text AS event_id,
                       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                       document_id::pg_catalog.text AS document_id,
                       variant,
                       (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint
                           AS canonical_exposure_at_micros,
                       (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                       timing_mode,
                       timing_rule_version",
    )
    .bind(uuid_text(command.product_user_id.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(uuid_text(&command.assignment_id.as_bytes()))
    .bind(uuid_text(&command.event_id))
    .bind(uuid_text(&command.onboarding_session_id.as_bytes()))
    .bind(uuid_text(&command.document_id.as_bytes()))
    .bind(command.variant.as_str())
    .bind(command.canonical_exposure_at.as_unix_micros())
    .bind(command.received_at.as_unix_micros())
    .bind(command.timing_mode.as_str())
    .bind(command.timing_rule_version.as_str())
    .fetch_optional(&mut *connection)
    .await;

    match result {
        Ok(Some(row)) => Ok(Some(parse_counted_exposure(&row)?)),
        Ok(None) => Ok(None),
        Err(error) => Err(classify_write(error)),
    }
}

async fn load_sticky(
    connection: &mut PgConnection,
    product_user_id: ProductUserId,
) -> Result<Option<CountedExposure>, CountedExposureRepositoryError> {
    let rows = sqlx::query(
        "SELECT counted_exposure_id::pg_catalog.text AS counted_exposure_id,
                product_user_id::pg_catalog.text AS product_user_id,
                experiment_id,
                experiment_version,
                assignment_id::pg_catalog.text AS assignment_id,
                event_id::pg_catalog.text AS event_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                variant,
                (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint
                    AS canonical_exposure_at_micros,
                (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                timing_mode,
                timing_rule_version
           FROM onboarding.counted_exposures
          WHERE product_user_id = $1::uuid
            AND experiment_id = $2
            AND experiment_version = $3
          LIMIT 2",
    )
    .bind(uuid_text(product_user_id.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CountedExposureRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_counted_exposure(row)?)),
        _ => Err(CountedExposureRepositoryError::CorruptStoredState),
    }
}

async fn load_by_event_id(
    connection: &mut PgConnection,
    event_id: [u8; 16],
) -> Result<Option<CountedExposure>, CountedExposureRepositoryError> {
    let rows = sqlx::query(
        "SELECT counted_exposure_id::pg_catalog.text AS counted_exposure_id,
                product_user_id::pg_catalog.text AS product_user_id,
                experiment_id,
                experiment_version,
                assignment_id::pg_catalog.text AS assignment_id,
                event_id::pg_catalog.text AS event_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                variant,
                (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint
                    AS canonical_exposure_at_micros,
                (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
                timing_mode,
                timing_rule_version
           FROM onboarding.counted_exposures
          WHERE event_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&event_id))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CountedExposureRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_counted_exposure(row)?)),
        _ => Err(CountedExposureRepositoryError::CorruptStoredState),
    }
}

fn parse_counted_exposure(row: &PgRow) -> Result<CountedExposure, CountedExposureRepositoryError> {
    let exposure_id_text: String = row
        .try_get("counted_exposure_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let counted_exposure_id = parse_uuid_text(&exposure_id_text)
        .ok_or(CountedExposureRepositoryError::CorruptStoredState)?;
    let product_user_text: String = row
        .try_get("product_user_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let product_user_id = ProductUserId::from_bytes(
        parse_uuid_text(&product_user_text)
            .ok_or(CountedExposureRepositoryError::CorruptStoredState)?,
    );
    let experiment_id_text: String = row
        .try_get("experiment_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let experiment_id = LanguageProfileOnboardingExperimentId::try_from_stored(&experiment_id_text)
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let experiment_version_value: i32 = row
        .try_get("experiment_version")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let experiment_version =
        LanguageProfileOnboardingExperimentVersion::try_from_stored(experiment_version_value)
            .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let assignment_id_text: String = row
        .try_get("assignment_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let assignment_id = ExperimentAssignmentId::from_bytes(
        parse_uuid_text(&assignment_id_text)
            .ok_or(CountedExposureRepositoryError::CorruptStoredState)?,
    );
    let event_id_text: String = row
        .try_get("event_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let event_id = parse_uuid_text(&event_id_text)
        .ok_or(CountedExposureRepositoryError::CorruptStoredState)?;
    let session_text: String = row
        .try_get("onboarding_session_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let onboarding_session_id = OnboardingSessionId::from_bytes(
        parse_uuid_text(&session_text).ok_or(CountedExposureRepositoryError::CorruptStoredState)?,
    );
    let document_text: String = row
        .try_get("document_id")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let document_id = ScreenDocumentId::from_bytes(
        parse_uuid_text(&document_text)
            .ok_or(CountedExposureRepositoryError::CorruptStoredState)?,
    );
    let variant_text: String = row
        .try_get("variant")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let variant = ExperimentAssignmentVariant::try_from_stored(&variant_text)
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let canonical_exposure_at_micros: i64 = row
        .try_get("canonical_exposure_at_micros")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let received_at_micros: i64 = row
        .try_get("received_at_micros")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let timing_mode_text: String = row
        .try_get("timing_mode")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let timing_mode = ExposureTimingMode::parse(&timing_mode_text)?;
    let timing_rule_version_text: String = row
        .try_get("timing_rule_version")
        .map_err(|_| CountedExposureRepositoryError::CorruptStoredState)?;
    let timing_rule_version = TimingRuleVersion::try_from_stored(&timing_rule_version_text)?;
    Ok(CountedExposure {
        counted_exposure_id,
        product_user_id,
        experiment_id,
        experiment_version,
        assignment_id,
        event_id,
        onboarding_session_id,
        document_id,
        variant,
        canonical_exposure_at: ServerInstant::from_unix_micros(canonical_exposure_at_micros),
        received_at: ServerInstant::from_unix_micros(received_at_micros),
        timing_mode,
        timing_rule_version,
    })
}

fn classify_write(error: sqlx::Error) -> CountedExposureRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            CountedExposureRepositoryError::Conflict
        }
        _ => CountedExposureRepositoryError::Unavailable,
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
