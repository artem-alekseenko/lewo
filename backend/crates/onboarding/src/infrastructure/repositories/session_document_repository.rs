//! SQLx persistence for onboarding sessions and screen-document attempts.
//!
//! Draft rows never store `account_binding_id`. Issued finalization writes the
//! caller-supplied binding in the same UPDATE that transitions `draft` → `issued`.
//! Compatibility failure never receives a binding. This adapter does not read
//! private profile-owned tables and does not generate `AccountBindingId`.

use std::fmt;

use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

const MAXIMUM_CAPABILITY_RULE_VERSION_BYTES: usize = 128;
const MAXIMUM_FAILURE_REASON_BYTES: usize = 64;
const MAXIMUM_SCHEMA_VERSION_BYTES: usize = 32;
const MAXIMUM_LOCALE_BYTES: usize = 35;
const MINIMUM_LOCALE_BYTES: usize = 2;
const MAXIMUM_MANIFEST_BYTES: usize = 8192;
#[allow(
    dead_code,
    reason = "used by assigned-document finalization; T119 path-includes this file without that path"
)]
const MAXIMUM_TIMING_ANCHOR_KEY_ID_BYTES: usize = 64;

/// Bounded repository failures. No variant contains owner or binding identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum SessionDocumentRepositoryError {
    #[error("onboarding session document repository unavailable")]
    Unavailable,
    #[error("stored onboarding resolution is invalid")]
    CorruptStoredState,
    #[error("onboarding resolution persistence conflict")]
    Conflict,
    #[error("invalid resolution state and account binding combination")]
    InvalidStateBinding,
}

/// PostgreSQL adapter for onboarding sessions and document-attempt rows.
#[derive(Clone)]
pub(crate) struct SqlxSessionDocumentRepository {
    pub(crate) pool: PgPool,
}

/// Identifiers for one newly created open session. Binding is never stored here.
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "constructed by create_draft_attempt internals and T119 repository tests"
)]
pub(crate) struct NewOnboardingSession {
    onboarding_session_id: [u8; 16],
    product_user_id: ProductUserId,
    correlation_id: [u8; 16],
}

impl NewOnboardingSession {
    #[must_use]
    #[allow(dead_code, reason = "paired with NewOnboardingSession construction")]
    pub(crate) const fn new(
        onboarding_session_id: [u8; 16],
        product_user_id: ProductUserId,
        correlation_id: [u8; 16],
    ) -> Self {
        Self {
            onboarding_session_id,
            product_user_id,
            correlation_id,
        }
    }
}

impl fmt::Debug for NewOnboardingSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewOnboardingSession")
            .field("onboarding_session_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .finish()
    }
}

/// Draft document-attempt. Deliberately has no `AccountBindingId` field.
#[derive(Clone, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "constructed by create_draft_attempt internals and T119 repository tests"
)]
pub(crate) struct NewDraftResolution {
    document_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    product_user_id: ProductUserId,
    operation_id: [u8; 16],
    correlation_id: [u8; 16],
    capabilities_digest: [u8; 32],
    capability_rule_version: String,
}

impl NewDraftResolution {
    #[must_use]
    #[allow(dead_code, reason = "paired with NewDraftResolution construction")]
    pub(crate) fn new(
        document_id: [u8; 16],
        onboarding_session_id: [u8; 16],
        product_user_id: ProductUserId,
        operation_id: [u8; 16],
        correlation_id: [u8; 16],
        capabilities_digest: [u8; 32],
        capability_rule_version: impl Into<String>,
    ) -> Self {
        Self {
            document_id,
            onboarding_session_id,
            product_user_id,
            operation_id,
            correlation_id,
            capabilities_digest,
            capability_rule_version: capability_rule_version.into(),
        }
    }
}

impl fmt::Debug for NewDraftResolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewDraftResolution")
            .field("document_id", &"REDACTED")
            .field("onboarding_session_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("operation_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .field("capability_rule_version", &self.capability_rule_version)
            .finish()
    }
}

/// Issued document metadata written with the binding in one `draft` → `issued` UPDATE.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct IssuedFinalization {
    document_id: [u8; 16],
    account_binding_id: AccountBindingId,
    schema_version: String,
    document_version: i32,
    catalogue_version: i64,
    presentation_locale: String,
    direction: String,
    required_component_manifest: String,
    document_digest: [u8; 32],
    assignment_id: Option<[u8; 16]>,
    experiment_version: Option<i32>,
    variant: Option<String>,
    timing_anchor_id: Option<[u8; 16]>,
    timing_anchor_key_id: Option<String>,
    timing_anchor_at: Option<ServerInstant>,
}

impl IssuedFinalization {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        document_id: [u8; 16],
        account_binding_id: AccountBindingId,
        schema_version: impl Into<String>,
        document_version: i32,
        catalogue_version: i64,
        presentation_locale: impl Into<String>,
        direction: impl Into<String>,
        required_component_manifest: impl Into<String>,
        document_digest: [u8; 32],
    ) -> Result<Self, SessionDocumentRepositoryError> {
        let schema_version = schema_version.into();
        let presentation_locale = presentation_locale.into();
        let direction = direction.into();
        let required_component_manifest = required_component_manifest.into();
        if schema_version.is_empty() || schema_version.len() > MAXIMUM_SCHEMA_VERSION_BYTES {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if document_version <= 0 || catalogue_version <= 0 {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if presentation_locale.len() < MINIMUM_LOCALE_BYTES
            || presentation_locale.len() > MAXIMUM_LOCALE_BYTES
        {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if direction != "ltr" && direction != "rtl" {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if required_component_manifest.is_empty()
            || required_component_manifest.len() > MAXIMUM_MANIFEST_BYTES
        {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        Ok(Self {
            document_id,
            account_binding_id,
            schema_version,
            document_version,
            catalogue_version,
            presentation_locale,
            direction,
            required_component_manifest,
            document_digest,
            assignment_id: None,
            experiment_version: None,
            variant: None,
            timing_anchor_id: None,
            timing_anchor_key_id: None,
            timing_anchor_at: None,
        })
    }

    #[allow(
        dead_code,
        reason = "used by the production finalize adapter; T119 path-includes this file without assignment"
    )]
    pub(crate) fn with_assignment_binding(
        mut self,
        assignment_id: [u8; 16],
        experiment_version: i32,
        variant: impl Into<String>,
        timing_anchor_id: [u8; 16],
        timing_anchor_key_id: impl Into<String>,
        timing_anchor_at: ServerInstant,
    ) -> Result<Self, SessionDocumentRepositoryError> {
        let variant = variant.into();
        let timing_anchor_key_id = timing_anchor_key_id.into();
        if experiment_version <= 0 {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if variant != "guided" && variant != "compact" {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        if timing_anchor_key_id.is_empty()
            || timing_anchor_key_id.len() > MAXIMUM_TIMING_ANCHOR_KEY_ID_BYTES
        {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        self.assignment_id = Some(assignment_id);
        self.experiment_version = Some(experiment_version);
        self.variant = Some(variant);
        self.timing_anchor_id = Some(timing_anchor_id);
        self.timing_anchor_key_id = Some(timing_anchor_key_id);
        self.timing_anchor_at = Some(timing_anchor_at);
        Ok(self)
    }
}

impl fmt::Debug for IssuedFinalization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedFinalization")
            .field("document_id", &"REDACTED")
            .field("account_binding_id", &"REDACTED")
            .field("schema_version", &self.schema_version)
            .field("document_version", &self.document_version)
            .field("catalogue_version", &self.catalogue_version)
            .field("direction", &self.direction)
            .finish()
    }
}

/// Compatibility-failure finalization. Binding is impossible to pass.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CompatibilityFailure {
    document_id: [u8; 16],
    failure_reason: String,
}

impl CompatibilityFailure {
    pub(crate) fn new(
        document_id: [u8; 16],
        failure_reason: impl Into<String>,
    ) -> Result<Self, SessionDocumentRepositoryError> {
        let failure_reason = failure_reason.into();
        if failure_reason.is_empty() || failure_reason.len() > MAXIMUM_FAILURE_REASON_BYTES {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        Ok(Self {
            document_id,
            failure_reason,
        })
    }
}

impl fmt::Debug for CompatibilityFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompatibilityFailure")
            .field("document_id", &"REDACTED")
            .field("failure_reason", &self.failure_reason)
            .finish()
    }
}

/// Persisted resolution state restored from PostgreSQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResolutionState {
    Draft,
    Issued,
    CompatibilityUnavailable,
}

/// Owner-scoped resolution row. Binding and digest are redacted in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StoredResolution {
    document_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    product_user_id: ProductUserId,
    operation_id: [u8; 16],
    correlation_id: [u8; 16],
    account_binding_id: Option<AccountBindingId>,
    resolution_state: ResolutionState,
    capabilities_digest: [u8; 32],
    capability_rule_version: String,
    schema_version: Option<String>,
    document_version: Option<i32>,
    catalogue_version: Option<i64>,
    presentation_locale: Option<String>,
    direction: Option<String>,
    required_component_manifest: Option<String>,
    document_digest: Option<[u8; 32]>,
}

impl StoredResolution {
    #[must_use]
    pub(crate) const fn document_id(&self) -> &[u8; 16] {
        &self.document_id
    }

    #[must_use]
    pub(crate) const fn onboarding_session_id(&self) -> &[u8; 16] {
        &self.onboarding_session_id
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn operation_id(&self) -> &[u8; 16] {
        &self.operation_id
    }

    #[must_use]
    pub(crate) const fn correlation_id(&self) -> &[u8; 16] {
        &self.correlation_id
    }

    #[must_use]
    pub(crate) const fn account_binding_id(&self) -> Option<AccountBindingId> {
        self.account_binding_id
    }

    #[must_use]
    pub(crate) const fn resolution_state(&self) -> ResolutionState {
        self.resolution_state
    }

    #[must_use]
    pub(crate) const fn capabilities_digest(&self) -> &[u8; 32] {
        &self.capabilities_digest
    }

    #[must_use]
    pub(crate) fn capability_rule_version(&self) -> &str {
        &self.capability_rule_version
    }

    #[must_use]
    pub(crate) fn schema_version(&self) -> Option<&str> {
        self.schema_version.as_deref()
    }

    #[must_use]
    pub(crate) const fn document_version(&self) -> Option<i32> {
        self.document_version
    }

    #[must_use]
    pub(crate) const fn catalogue_version(&self) -> Option<i64> {
        self.catalogue_version
    }

    #[must_use]
    pub(crate) fn presentation_locale(&self) -> Option<&str> {
        self.presentation_locale.as_deref()
    }

    #[must_use]
    pub(crate) fn direction(&self) -> Option<&str> {
        self.direction.as_deref()
    }

    #[must_use]
    pub(crate) fn required_component_manifest(&self) -> Option<&str> {
        self.required_component_manifest.as_deref()
    }

    #[must_use]
    pub(crate) const fn document_digest(&self) -> Option<&[u8; 32]> {
        self.document_digest.as_ref()
    }
}

impl fmt::Debug for StoredResolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredResolution")
            .field("document_id", &"REDACTED")
            .field("onboarding_session_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("operation_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .field("account_binding_id", &"REDACTED")
            .field("resolution_state", &self.resolution_state)
            .field("capabilities_digest", &"REDACTED")
            .field("capability_rule_version", &self.capability_rule_version)
            .field("schema_version", &self.schema_version)
            .field("catalogue_version", &self.catalogue_version)
            .finish()
    }
}

impl SqlxSessionDocumentRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Insert an open session. Session rows do not carry a binding.
    #[allow(
        dead_code,
        reason = "low-level helper used by create_draft_attempt internals and T119 tests"
    )]
    pub(crate) async fn insert_open_session(
        &self,
        session: NewOnboardingSession,
    ) -> Result<(), SessionDocumentRepositoryError> {
        let result = sqlx::query(
            "INSERT INTO onboarding.onboarding_sessions(
                onboarding_session_id, product_user_id, correlation_id, status,
                created_at, expires_at)
             VALUES (
                $1::uuid, $2::uuid, $3::uuid, 'open',
                clock_timestamp(), clock_timestamp() + INTERVAL '1 day')",
        )
        .bind(uuid_text(&session.onboarding_session_id))
        .bind(uuid_text(session.product_user_id.as_bytes()))
        .bind(uuid_text(&session.correlation_id))
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(classify_write(error)),
        }
    }

    /// Persist an open session and draft resolution with server-generated identifiers.
    ///
    /// `account_binding_id` is always null. Session, document, and correlation UUIDs come
    /// from PostgreSQL `gen_random_uuid()` rather than the caller.
    pub(crate) async fn create_draft_attempt(
        &self,
        product_user_id: ProductUserId,
        operation_id: [u8; 16],
        capabilities_digest: [u8; 32],
        capability_rule_version: impl Into<String>,
    ) -> Result<StoredResolution, SessionDocumentRepositoryError> {
        let capability_rule_version = capability_rule_version.into();
        if capability_rule_version.is_empty()
            || capability_rule_version.len() > MAXIMUM_CAPABILITY_RULE_VERSION_BYTES
        {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| SessionDocumentRepositoryError::Unavailable)?;
        let row = sqlx::query(
            "WITH created_session AS (
                INSERT INTO onboarding.onboarding_sessions(
                    onboarding_session_id, product_user_id, correlation_id, status,
                    created_at, expires_at)
                VALUES (
                    pg_catalog.gen_random_uuid(), $1::uuid, pg_catalog.gen_random_uuid(),
                    'open', pg_catalog.clock_timestamp(),
                    pg_catalog.clock_timestamp() + INTERVAL '1 day')
                RETURNING onboarding_session_id, product_user_id, correlation_id
             )
             INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id,
                correlation_id, capabilities_digest, capability_rule_version,
                resolution_state, account_binding_id, created_at)
             SELECT pg_catalog.gen_random_uuid(),
                    onboarding_session_id, product_user_id, $2::uuid, correlation_id,
                    $3, $4, 'draft', NULL, pg_catalog.clock_timestamp()
               FROM created_session
             RETURNING document_id::pg_catalog.text AS document_id,
                       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                       product_user_id::pg_catalog.text AS product_user_id,
                       operation_id::pg_catalog.text AS operation_id,
                       correlation_id::pg_catalog.text AS correlation_id,
                       account_binding_id::pg_catalog.text AS account_binding_id,
                       resolution_state,
                       capabilities_digest,
                       capability_rule_version,
                       schema_version,
                       document_version,
                       catalogue_version,
                       presentation_locale,
                       direction,
                       required_component_manifest::pg_catalog.text AS required_component_manifest,
                       document_digest",
        )
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(uuid_text(&operation_id))
        .bind(capabilities_digest.as_slice())
        .bind(&capability_rule_version)
        .fetch_one(&mut *transaction)
        .await;
        let stored = match row {
            Ok(row) => parse_resolution(&row)?,
            Err(error) => return Err(classify_write(error)),
        };
        transaction
            .commit()
            .await
            .map_err(|_| SessionDocumentRepositoryError::Unavailable)?;
        Ok(stored)
    }

    /// Persist a draft resolution with `account_binding_id` left null.
    #[allow(
        dead_code,
        reason = "low-level helper used by create_draft_attempt internals and T119 tests"
    )]
    pub(crate) async fn insert_draft_resolution(
        &self,
        draft: NewDraftResolution,
    ) -> Result<(), SessionDocumentRepositoryError> {
        if draft.capability_rule_version.is_empty()
            || draft.capability_rule_version.len() > MAXIMUM_CAPABILITY_RULE_VERSION_BYTES
        {
            return Err(SessionDocumentRepositoryError::InvalidStateBinding);
        }
        let result = sqlx::query(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id,
                correlation_id, capabilities_digest, capability_rule_version,
                resolution_state, account_binding_id, created_at)
             VALUES (
                $1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6, $7,
                'draft', NULL, clock_timestamp())",
        )
        .bind(uuid_text(&draft.document_id))
        .bind(uuid_text(&draft.onboarding_session_id))
        .bind(uuid_text(draft.product_user_id.as_bytes()))
        .bind(uuid_text(&draft.operation_id))
        .bind(uuid_text(&draft.correlation_id))
        .bind(draft.capabilities_digest.as_slice())
        .bind(&draft.capability_rule_version)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(classify_write(error)),
        }
    }

    /// Set the binding in the same UPDATE that transitions `draft` → `issued`.
    ///
    /// `issued_at` and `expires_at` are calculated from one `clock_timestamp()`
    /// value. Two calls can differ by microseconds and violate the 24-hour
    /// cache-window check, which finalization maps to an unavailable response.
    pub(crate) async fn finalize_issued(
        &self,
        issued: IssuedFinalization,
    ) -> Result<StoredResolution, SessionDocumentRepositoryError> {
        let result = sqlx::query(
            "UPDATE onboarding.screen_document_resolutions
                SET resolution_state = 'issued',
                    account_binding_id = $2::uuid,
                    schema_version = $3,
                    document_version = $4,
                    catalogue_version = $5,
                    presentation_locale = $6,
                    direction = $7,
                    required_component_manifest = $8::jsonb,
                    document_digest = $9,
                    issued_at = clock.issued_at,
                    expires_at = clock.issued_at + INTERVAL '24 hours',
                    assignment_id = $10::uuid,
                    experiment_version = $11,
                    variant = $12,
                    timing_anchor_id = $13::uuid,
                    timing_anchor_key_id = $14,
                    timing_anchor_at = CASE WHEN $15::bigint IS NULL THEN NULL
                         ELSE TIMESTAMPTZ 'epoch' + $15 * INTERVAL '1 microsecond' END
               FROM (SELECT pg_catalog.clock_timestamp() AS issued_at) AS clock
              WHERE document_id = $1::uuid
                AND resolution_state = 'draft'
                AND account_binding_id IS NULL",
        )
        .bind(uuid_text(&issued.document_id))
        .bind(issued.account_binding_id.to_canonical_uuid_text())
        .bind(&issued.schema_version)
        .bind(issued.document_version)
        .bind(issued.catalogue_version)
        .bind(&issued.presentation_locale)
        .bind(&issued.direction)
        .bind(&issued.required_component_manifest)
        .bind(issued.document_digest.as_slice())
        .bind(issued.assignment_id.as_ref().map(uuid_text))
        .bind(issued.experiment_version)
        .bind(issued.variant.as_deref())
        .bind(issued.timing_anchor_id.as_ref().map(uuid_text))
        .bind(issued.timing_anchor_key_id.as_deref())
        .bind(
            issued
                .timing_anchor_at
                .map(|instant| instant.as_unix_micros()),
        )
        .execute(&self.pool)
        .await;
        match result {
            Ok(done) if done.rows_affected() == 1 => self
                .load_by_document_id(issued.document_id)
                .await?
                .ok_or(SessionDocumentRepositoryError::CorruptStoredState),
            Ok(_) => Err(SessionDocumentRepositoryError::Conflict),
            Err(error) => Err(classify_write(error)),
        }
    }

    /// Finalize compatibility failure without writing a binding.
    #[allow(
        dead_code,
        reason = "low-level helper used by record-compatibility-failure internals and T119 tests"
    )]
    pub(crate) async fn record_compatibility_unavailable(
        &self,
        failure: CompatibilityFailure,
    ) -> Result<StoredResolution, SessionDocumentRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| SessionDocumentRepositoryError::Unavailable)?;
        Self::record_compatibility_unavailable_in_connection(connection.as_mut(), failure).await
    }

    /// Apply the `draft` → `compatibility_unavailable` UPDATE on a caller-owned connection.
    pub(crate) async fn record_compatibility_unavailable_in_connection(
        connection: &mut PgConnection,
        failure: CompatibilityFailure,
    ) -> Result<StoredResolution, SessionDocumentRepositoryError> {
        let row = sqlx::query(
            "UPDATE onboarding.screen_document_resolutions
                SET resolution_state = 'compatibility_unavailable',
                    failure_reason = $2,
                    account_binding_id = NULL
              WHERE document_id = $1::uuid
                AND resolution_state = 'draft'
                AND account_binding_id IS NULL
             RETURNING document_id::pg_catalog.text AS document_id,
                       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                       product_user_id::pg_catalog.text AS product_user_id,
                       operation_id::pg_catalog.text AS operation_id,
                       correlation_id::pg_catalog.text AS correlation_id,
                       account_binding_id::pg_catalog.text AS account_binding_id,
                       resolution_state,
                       capabilities_digest,
                       capability_rule_version,
                       schema_version,
                       document_version,
                       catalogue_version,
                       presentation_locale,
                       direction,
                       required_component_manifest::pg_catalog.text AS required_component_manifest,
                       document_digest",
        )
        .bind(uuid_text(&failure.document_id))
        .bind(&failure.failure_reason)
        .fetch_optional(connection)
        .await;
        match row {
            Ok(Some(row)) => parse_resolution(&row),
            Ok(None) => Err(SessionDocumentRepositoryError::Conflict),
            Err(error) => Err(classify_write(error)),
        }
    }

    pub(crate) async fn load_by_document_id(
        &self,
        document_id: [u8; 16],
    ) -> Result<Option<StoredResolution>, SessionDocumentRepositoryError> {
        let row = sqlx::query(
            "SELECT document_id::pg_catalog.text AS document_id,
                    onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                    product_user_id::pg_catalog.text AS product_user_id,
                    operation_id::pg_catalog.text AS operation_id,
                    correlation_id::pg_catalog.text AS correlation_id,
                    account_binding_id::pg_catalog.text AS account_binding_id,
                    resolution_state,
                    capabilities_digest,
                    capability_rule_version,
                    schema_version,
                    document_version,
                    catalogue_version,
                    presentation_locale,
                    direction,
                    required_component_manifest::pg_catalog.text AS required_component_manifest,
                    document_digest
               FROM onboarding.screen_document_resolutions
              WHERE document_id = $1::uuid",
        )
        .bind(uuid_text(&document_id))
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| SessionDocumentRepositoryError::Unavailable)?;
        match row {
            None => Ok(None),
            Some(row) => Ok(Some(parse_resolution(&row)?)),
        }
    }

    pub(crate) async fn load_by_operation_id(
        &self,
        operation_id: [u8; 16],
    ) -> Result<Option<StoredResolution>, SessionDocumentRepositoryError> {
        let row = sqlx::query(
            "SELECT document_id::pg_catalog.text AS document_id,
                    onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                    product_user_id::pg_catalog.text AS product_user_id,
                    operation_id::pg_catalog.text AS operation_id,
                    correlation_id::pg_catalog.text AS correlation_id,
                    account_binding_id::pg_catalog.text AS account_binding_id,
                    resolution_state,
                    capabilities_digest,
                    capability_rule_version,
                    schema_version,
                    document_version,
                    catalogue_version,
                    presentation_locale,
                    direction,
                    required_component_manifest::pg_catalog.text AS required_component_manifest,
                    document_digest
               FROM onboarding.screen_document_resolutions
              WHERE operation_id = $1::uuid",
        )
        .bind(uuid_text(&operation_id))
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| SessionDocumentRepositoryError::Unavailable)?;
        match row {
            None => Ok(None),
            Some(row) => Ok(Some(parse_resolution(&row)?)),
        }
    }
}

fn parse_resolution(row: &PgRow) -> Result<StoredResolution, SessionDocumentRepositoryError> {
    let document_id = parse_uuid_column(row, "document_id")?;
    let onboarding_session_id = parse_uuid_column(row, "onboarding_session_id")?;
    let product_user_bytes = parse_uuid_column(row, "product_user_id")?;
    let operation_id = parse_uuid_column(row, "operation_id")?;
    let correlation_id = parse_uuid_column(row, "correlation_id")?;
    let binding_text: Option<String> = row
        .try_get("account_binding_id")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let account_binding_id = match binding_text {
        None => None,
        Some(text) => Some(
            AccountBindingId::try_from_canonical_uuid_text(&text)
                .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?,
        ),
    };
    let state_text: String = row
        .try_get("resolution_state")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let resolution_state = match state_text.as_str() {
        "draft" => ResolutionState::Draft,
        "issued" => ResolutionState::Issued,
        "compatibility_unavailable" => ResolutionState::CompatibilityUnavailable,
        _ => return Err(SessionDocumentRepositoryError::CorruptStoredState),
    };
    let digest_bytes: Vec<u8> = row
        .try_get("capabilities_digest")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let capabilities_digest: [u8; 32] = digest_bytes
        .try_into()
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let capability_rule_version: String = row
        .try_get("capability_rule_version")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    if capability_rule_version.is_empty()
        || capability_rule_version.len() > MAXIMUM_CAPABILITY_RULE_VERSION_BYTES
    {
        return Err(SessionDocumentRepositoryError::CorruptStoredState);
    }
    let issued_fields = parse_issued_fields(row)?;
    match (resolution_state, account_binding_id, issued_fields) {
        (ResolutionState::Issued, Some(binding), Some(issued)) => Ok(StoredResolution {
            document_id,
            onboarding_session_id,
            product_user_id: ProductUserId::from_bytes(product_user_bytes),
            operation_id,
            correlation_id,
            account_binding_id: Some(binding),
            resolution_state,
            capabilities_digest,
            capability_rule_version,
            schema_version: Some(issued.schema_version),
            document_version: Some(issued.document_version),
            catalogue_version: Some(issued.catalogue_version),
            presentation_locale: Some(issued.presentation_locale),
            direction: Some(issued.direction),
            required_component_manifest: Some(issued.required_component_manifest),
            document_digest: Some(issued.document_digest),
        }),
        (ResolutionState::Draft, None, None)
        | (ResolutionState::CompatibilityUnavailable, None, None) => Ok(StoredResolution {
            document_id,
            onboarding_session_id,
            product_user_id: ProductUserId::from_bytes(product_user_bytes),
            operation_id,
            correlation_id,
            account_binding_id: None,
            resolution_state,
            capabilities_digest,
            capability_rule_version,
            schema_version: None,
            document_version: None,
            catalogue_version: None,
            presentation_locale: None,
            direction: None,
            required_component_manifest: None,
            document_digest: None,
        }),
        _ => Err(SessionDocumentRepositoryError::CorruptStoredState),
    }
}

struct ParsedIssuedFields {
    schema_version: String,
    document_version: i32,
    catalogue_version: i64,
    presentation_locale: String,
    direction: String,
    required_component_manifest: String,
    document_digest: [u8; 32],
}

fn parse_issued_fields(
    row: &PgRow,
) -> Result<Option<ParsedIssuedFields>, SessionDocumentRepositoryError> {
    let schema_version: Option<String> = row
        .try_get("schema_version")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let document_version: Option<i32> = row
        .try_get("document_version")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let catalogue_version: Option<i64> = row
        .try_get("catalogue_version")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let presentation_locale: Option<String> = row
        .try_get("presentation_locale")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let direction: Option<String> = row
        .try_get("direction")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let required_component_manifest: Option<String> = row
        .try_get("required_component_manifest")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    let document_digest_bytes: Option<Vec<u8>> = row
        .try_get("document_digest")
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    match (
        schema_version,
        document_version,
        catalogue_version,
        presentation_locale,
        direction,
        required_component_manifest,
        document_digest_bytes,
    ) {
        (None, None, None, None, None, None, None) => Ok(None),
        (
            Some(schema_version),
            Some(document_version),
            Some(catalogue_version),
            Some(presentation_locale),
            Some(direction),
            Some(required_component_manifest),
            Some(digest_bytes),
        ) => {
            if schema_version.is_empty() || schema_version.len() > MAXIMUM_SCHEMA_VERSION_BYTES {
                return Err(SessionDocumentRepositoryError::CorruptStoredState);
            }
            if document_version <= 0 || catalogue_version <= 0 {
                return Err(SessionDocumentRepositoryError::CorruptStoredState);
            }
            if presentation_locale.len() < MINIMUM_LOCALE_BYTES
                || presentation_locale.len() > MAXIMUM_LOCALE_BYTES
            {
                return Err(SessionDocumentRepositoryError::CorruptStoredState);
            }
            if direction != "ltr" && direction != "rtl" {
                return Err(SessionDocumentRepositoryError::CorruptStoredState);
            }
            if required_component_manifest.is_empty()
                || required_component_manifest.len() > MAXIMUM_MANIFEST_BYTES
            {
                return Err(SessionDocumentRepositoryError::CorruptStoredState);
            }
            let document_digest: [u8; 32] = digest_bytes
                .try_into()
                .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
            Ok(Some(ParsedIssuedFields {
                schema_version,
                document_version,
                catalogue_version,
                presentation_locale,
                direction,
                required_component_manifest,
                document_digest,
            }))
        }
        _ => Err(SessionDocumentRepositoryError::CorruptStoredState),
    }
}

fn parse_uuid_column(
    row: &PgRow,
    column: &str,
) -> Result<[u8; 16], SessionDocumentRepositoryError> {
    let text: String = row
        .try_get(column)
        .map_err(|_| SessionDocumentRepositoryError::CorruptStoredState)?;
    parse_uuid_text(&text).ok_or(SessionDocumentRepositoryError::CorruptStoredState)
}

fn classify_write(error: sqlx::Error) -> SessionDocumentRepositoryError {
    match &error {
        sqlx::Error::Database(database) if database.code().as_deref() == Some("23514") => {
            SessionDocumentRepositoryError::InvalidStateBinding
        }
        sqlx::Error::Database(database)
            if matches!(database.code().as_deref(), Some("23503" | "23505")) =>
        {
            SessionDocumentRepositoryError::Conflict
        }
        _ => SessionDocumentRepositoryError::Unavailable,
    }
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let b = bytes;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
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
    let mut bytes = [0_u8; 16];
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    if compact.len() != 32 {
        return None;
    }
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
