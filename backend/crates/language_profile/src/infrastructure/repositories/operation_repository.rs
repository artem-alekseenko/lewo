//! SQLx persistence for profile-operation authorization, replay, results, and tombstones.
//!
//! A new authorization copies `account_binding_id` with `INSERT .. SELECT` from the
//! locked profile head. No authorization or mutation input type in this module carries
//! a binding, so caller-controlled data cannot become binding authority. Submission
//! digests are always assembled with the binding restored from the full operation row.
//!
//! Full-operation and tombstone transitions retain transaction ownership at the caller.
//! Mutation callers can therefore preserve the operation-before-profile-head lock order,
//! and compaction can commit its tombstone insert and full-row delete atomically.

use std::fmt;

use serde_json::Value;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::domain::catalogue::LanguageOptionId;
use crate::infrastructure::crypto::operation_digest::{
    CanonicalOperationPayload, OperationDigest, OperationDigestError, StoredOperationDigest,
};

const OPERATION_LIFETIME_MICROS: i64 = 7 * 24 * 60 * 60 * 1_000_000;
const MAXIMUM_ERROR_CODE_BYTES: usize = 64;
const MAXIMUM_RESULT_DETAILS_BYTES: usize = 4_096;
const DIGEST_VERSION_PREFIX: &str = "v";

/// Cross-module identifiers copied with one server-issued operation authorization.
///
/// Deliberately absent: `AccountBindingId`. The adapter obtains it only from the locked
/// profile head.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct OperationAuthorizationRequest {
    operation_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
}

impl OperationAuthorizationRequest {
    #[must_use]
    pub(crate) const fn new(
        operation_id: [u8; 16],
        onboarding_session_id: [u8; 16],
        document_id: [u8; 16],
        correlation_id: [u8; 16],
    ) -> Self {
        Self {
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
        }
    }

    #[must_use]
    pub(crate) const fn operation_id(&self) -> &[u8; 16] {
        &self.operation_id
    }
}

impl fmt::Debug for OperationAuthorizationRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationAuthorizationRequest")
            .field("operation_id", &"REDACTED")
            .field("onboarding_session_id", &"REDACTED")
            .field("document_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .finish()
    }
}

/// A normalized mutation request. Binding authority is intentionally impossible to pass.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OperationSubmissionRequest {
    operation_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
    observed_version: Option<u32>,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl OperationSubmissionRequest {
    /// Capture the submitted selection for digest comparison.
    ///
    /// Target cardinality is not validated here. Owner, expiry, and replay/reuse
    /// classification must run first; LanguageSet validation maps empty/oversized
    /// first-use selections after that.
    pub(crate) fn new(
        authorization: OperationAuthorizationRequest,
        observed_version: Option<u32>,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: impl IntoIterator<Item = LanguageOptionId>,
    ) -> Self {
        Self {
            operation_id: authorization.operation_id,
            onboarding_session_id: authorization.onboarding_session_id,
            document_id: authorization.document_id,
            correlation_id: authorization.correlation_id,
            observed_version,
            native_option_id,
            learning_option_id,
            target_option_ids: target_option_ids.into_iter().collect(),
        }
    }

    #[must_use]
    pub(crate) const fn operation_id(&self) -> &[u8; 16] {
        &self.operation_id
    }
}

impl fmt::Debug for OperationSubmissionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationSubmissionRequest")
            .field("operation_id", &"REDACTED")
            .field("authorization_context", &"REDACTED")
            .field("observed_version", &self.observed_version)
            .field("language_options", &"REDACTED")
            .field("target_count", &self.target_option_ids.len())
            .finish()
    }
}

/// Immutable authorization state restored from a full operation row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct AuthorizedOperation {
    operation_id: [u8; 16],
    product_user_id: ProductUserId,
    account_binding_id: AccountBindingId,
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
    authorized_at: ServerInstant,
    expires_at: ServerInstant,
}

impl AuthorizedOperation {
    #[must_use]
    pub(crate) const fn operation_id(&self) -> &[u8; 16] {
        &self.operation_id
    }

    #[must_use]
    pub(crate) const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub(crate) const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }

    fn matches_authorization(&self, request: &OperationAuthorizationRequest) -> bool {
        self.operation_id == request.operation_id
            && self.onboarding_session_id == request.onboarding_session_id
            && self.document_id == request.document_id
            && self.correlation_id == request.correlation_id
    }

    fn matches_submission_context(&self, request: &OperationSubmissionRequest) -> bool {
        self.operation_id == request.operation_id
            && self.onboarding_session_id == request.onboarding_session_id
            && self.document_id == request.document_id
            && self.correlation_id == request.correlation_id
    }
}

impl fmt::Debug for AuthorizedOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizedOperation")
            .field("identifiers", &"REDACTED")
            .field("account_binding_id", &"REDACTED")
            .field("authorized_at", &self.authorized_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OperationAuthorizationOutcome {
    Created(AuthorizedOperation),
    Existing(AuthorizedOperation),
}

impl OperationAuthorizationOutcome {
    #[must_use]
    pub(crate) const fn operation(self) -> AuthorizedOperation {
        match self {
            Self::Created(operation) | Self::Existing(operation) => operation,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerminalOperationResultKind {
    Accepted,
    Unchanged,
    Conflict,
    ValidationFailed,
}

impl TerminalOperationResultKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Unchanged => "unchanged",
            Self::Conflict => "conflict",
            Self::ValidationFailed => "validation_failed",
        }
    }

    fn parse(value: &str) -> Result<Self, OperationRepositoryError> {
        match value {
            "accepted" => Ok(Self::Accepted),
            "unchanged" => Ok(Self::Unchanged),
            "conflict" => Ok(Self::Conflict),
            "validation_failed" => Ok(Self::ValidationFailed),
            _ => Err(OperationRepositoryError::CorruptStoredState),
        }
    }
}

/// Logical terminal result retained for exact replay.
#[derive(Clone, PartialEq)]
pub(crate) struct TerminalOperationResult {
    kind: TerminalOperationResultKind,
    error_code: Option<Box<str>>,
    resulting_language_set_id: Option<[u8; 16]>,
    resulting_version: Option<u32>,
    current_version: Option<u32>,
    details: Option<Value>,
    contract_major: u16,
    completed_at: Option<ServerInstant>,
}

impl TerminalOperationResult {
    pub(crate) fn accepted(
        resulting_language_set_id: [u8; 16],
        resulting_version: u32,
        contract_major: u16,
    ) -> Result<Self, OperationRepositoryError> {
        Self::validated(
            TerminalOperationResultKind::Accepted,
            None,
            Some(resulting_language_set_id),
            Some(resulting_version),
            Some(resulting_version),
            None,
            contract_major,
            None,
        )
    }

    pub(crate) fn unchanged(
        resulting_language_set_id: [u8; 16],
        resulting_version: u32,
        contract_major: u16,
    ) -> Result<Self, OperationRepositoryError> {
        Self::validated(
            TerminalOperationResultKind::Unchanged,
            None,
            Some(resulting_language_set_id),
            Some(resulting_version),
            Some(resulting_version),
            None,
            contract_major,
            None,
        )
    }

    pub(crate) fn conflict(
        error_code: &str,
        current_version: u32,
        contract_major: u16,
    ) -> Result<Self, OperationRepositoryError> {
        Self::validated(
            TerminalOperationResultKind::Conflict,
            Some(error_code.to_owned()),
            None,
            None,
            Some(current_version),
            None,
            contract_major,
            None,
        )
    }

    pub(crate) fn validation_failed(
        error_code: &str,
        details: Value,
        contract_major: u16,
    ) -> Result<Self, OperationRepositoryError> {
        Self::validated(
            TerminalOperationResultKind::ValidationFailed,
            Some(error_code.to_owned()),
            None,
            None,
            None,
            Some(details),
            contract_major,
            None,
        )
    }

    #[must_use]
    pub(crate) const fn kind(&self) -> TerminalOperationResultKind {
        self.kind
    }

    #[must_use]
    pub(crate) fn error_code(&self) -> Option<&str> {
        self.error_code.as_deref()
    }

    #[must_use]
    pub(crate) fn resulting_language_set_id(&self) -> Option<[u8; 16]> {
        self.resulting_language_set_id
    }

    #[must_use]
    pub(crate) const fn resulting_version(&self) -> Option<u32> {
        self.resulting_version
    }

    #[must_use]
    pub(crate) const fn current_version(&self) -> Option<u32> {
        self.current_version
    }

    #[must_use]
    pub(crate) const fn completed_at(&self) -> Option<ServerInstant> {
        self.completed_at
    }

    #[allow(clippy::too_many_arguments)]
    fn validated(
        kind: TerminalOperationResultKind,
        error_code: Option<String>,
        resulting_language_set_id: Option<[u8; 16]>,
        resulting_version: Option<u32>,
        current_version: Option<u32>,
        details: Option<Value>,
        contract_major: u16,
        completed_at: Option<ServerInstant>,
    ) -> Result<Self, OperationRepositoryError> {
        if contract_major == 0 || i16::try_from(contract_major).is_err() {
            return Err(OperationRepositoryError::InvalidInput);
        }
        if error_code.as_ref().is_some_and(|value| {
            value.is_empty() || value.len() > MAXIMUM_ERROR_CODE_BYTES || !is_bounded_code(value)
        }) {
            return Err(OperationRepositoryError::InvalidInput);
        }
        if details.as_ref().is_some_and(|value| {
            !value.is_object()
                || serde_json::to_vec(value)
                    .map_or(true, |encoded| encoded.len() > MAXIMUM_RESULT_DETAILS_BYTES)
        }) {
            return Err(OperationRepositoryError::InvalidInput);
        }
        let shape_is_valid = match kind {
            TerminalOperationResultKind::Accepted | TerminalOperationResultKind::Unchanged => {
                error_code.is_none()
                    && resulting_language_set_id.is_some()
                    && resulting_version.is_some()
                    && current_version == resulting_version
                    && details.is_none()
            }
            TerminalOperationResultKind::Conflict => {
                error_code.is_some()
                    && resulting_language_set_id.is_none()
                    && resulting_version.is_none()
                    && current_version.is_some()
                    && details.is_none()
            }
            TerminalOperationResultKind::ValidationFailed => {
                error_code.is_some()
                    && resulting_language_set_id.is_none()
                    && resulting_version.is_none()
                    && current_version.is_none()
                    && details.is_some()
            }
        };
        if !shape_is_valid {
            return Err(OperationRepositoryError::InvalidInput);
        }
        Ok(Self {
            kind,
            error_code: error_code.map(String::into_boxed_str),
            resulting_language_set_id,
            resulting_version,
            current_version,
            details,
            contract_major,
            completed_at,
        })
    }
}

impl fmt::Debug for TerminalOperationResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalOperationResult")
            .field("kind", &self.kind)
            .field("error_code", &self.error_code)
            .field("resulting_language_set_id", &"REDACTED")
            .field("resulting_version", &self.resulting_version)
            .field("current_version", &self.current_version)
            .field("details", &self.details.as_ref().map(|_| "REDACTED"))
            .field("contract_major", &self.contract_major)
            .field("completed_at", &self.completed_at)
            .finish()
    }
}

/// Opaque first-use claim. Only this repository can combine a request with the stored
/// authoritative binding and produce the digest carried here.
pub(crate) struct FreshOperationSubmission {
    operation: AuthorizedOperation,
    observed_version: Option<u32>,
    digest: Option<StoredOperationDigest>,
}

impl FreshOperationSubmission {
    #[must_use]
    pub(crate) const fn operation(&self) -> AuthorizedOperation {
        self.operation
    }

    #[must_use]
    pub(crate) const fn digest(&self) -> Option<&StoredOperationDigest> {
        self.digest.as_ref()
    }
}

impl fmt::Debug for FreshOperationSubmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FreshOperationSubmission")
            .field("operation", &self.operation)
            .field("observed_version", &self.observed_version)
            .field("digest", &"REDACTED")
            .finish()
    }
}

#[derive(Debug)]
pub(crate) enum OperationSubmissionDecision {
    Fresh(FreshOperationSubmission),
    Replay {
        operation_binding: AccountBindingId,
        result: TerminalOperationResult,
    },
    IdentifierReused,
    Expired,
    IntegrityUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OperationCompactionOutcome {
    Compacted { expired_at: ServerInstant },
    AlreadyCompacted { expired_at: ServerInstant },
    NotYetEligible,
}

/// Bounded repository failures. No variant contains owner, operation, or binding values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum OperationRepositoryError {
    #[error("operation repository unavailable")]
    Unavailable,
    #[error("operation was not found")]
    NotFound,
    #[error("operation authorization conflicts with existing state")]
    Conflict,
    #[error("operation input is invalid")]
    InvalidInput,
    #[error("stored operation state is invalid")]
    CorruptStoredState,
    #[error("operation digest is unavailable")]
    DigestUnavailable,
}

#[derive(Clone)]
pub(crate) struct SqlxOperationRepository {
    pool: PgPool,
    digest: OperationDigest,
}

impl SqlxOperationRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool, digest: OperationDigest) -> Self {
        Self { pool, digest }
    }

    /// Authorize a new operation or return the exact existing authorization.
    ///
    /// The insert does not bind an `AccountBindingId` parameter. It selects the value
    /// from the locked authoritative head in the same transaction.
    pub(crate) async fn authorize(
        &self,
        product_user_id: ProductUserId,
        request: &OperationAuthorizationRequest,
    ) -> Result<OperationAuthorizationOutcome, OperationRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;

        if let Some(operation) = load_full_any(&mut transaction, request.operation_id()).await? {
            let outcome = existing_authorization(operation, product_user_id, request)?;
            transaction.commit().await.map_err(unavailable)?;
            return Ok(outcome);
        }
        if let Some(tombstone) =
            load_tombstone_any(&mut transaction, request.operation_id()).await?
        {
            return Err(owner_scoped_nonreuse(
                tombstone.product_user_id,
                product_user_id,
            ));
        }

        // Absent-operation calls for one owner serialize here. A second read after this
        // lock observes a concurrent compaction or authorization before insertion.
        let locked_binding = lock_profile_head(&mut transaction, product_user_id).await?;
        if let Some(operation) = load_full_any(&mut transaction, request.operation_id()).await? {
            let outcome = existing_authorization(operation, product_user_id, request)?;
            transaction.commit().await.map_err(unavailable)?;
            return Ok(outcome);
        }
        if let Some(tombstone) =
            load_tombstone_any(&mut transaction, request.operation_id()).await?
        {
            return Err(owner_scoped_nonreuse(
                tombstone.product_user_id,
                product_user_id,
            ));
        }

        let inserted = sqlx::query(
            "INSERT INTO language_profile.profile_operations(
                operation_id, product_user_id, account_binding_id,
                onboarding_session_id, document_id, correlation_id,
                authorized_at, expires_at, state)
             SELECT $1::uuid, head.product_user_id, head.account_binding_id,
                    $2::uuid, $3::uuid, $4::uuid,
                    authorized_clock.now_at,
                    authorized_clock.now_at + $5 * INTERVAL '1 microsecond',
                    'authorized'
               FROM language_profile.language_profiles AS head
               CROSS JOIN LATERAL (
                    SELECT clock_timestamp() AS now_at
               ) AS authorized_clock
              WHERE head.product_user_id = $6::uuid
             ON CONFLICT (operation_id) DO NOTHING",
        )
        .bind(uuid_text(request.operation_id()))
        .bind(uuid_text(&request.onboarding_session_id))
        .bind(uuid_text(&request.document_id))
        .bind(uuid_text(&request.correlation_id))
        .bind(OPERATION_LIFETIME_MICROS)
        .bind(uuid_text(product_user_id.as_bytes()))
        .execute(&mut *transaction)
        .await
        .map_err(classify_write)?
        .rows_affected();

        let operation = load_full_any(&mut transaction, request.operation_id())
            .await?
            .ok_or(OperationRepositoryError::Conflict)?;
        if inserted == 1 {
            if operation.product_user_id != product_user_id
                || operation.account_binding_id != locked_binding
                || !operation.matches_authorization(request)
            {
                return Err(OperationRepositoryError::CorruptStoredState);
            }
            transaction.commit().await.map_err(unavailable)?;
            return Ok(OperationAuthorizationOutcome::Created(operation));
        }
        if inserted != 0 {
            return Err(OperationRepositoryError::CorruptStoredState);
        }

        let outcome = existing_authorization(operation, product_user_id, request)?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(outcome)
    }

    /// Lock and classify a mutation submission inside the caller-owned transaction.
    ///
    /// Expiry is evaluated from PostgreSQL after the row lock. Operation/head binding
    /// divergence fails closed before replay-or-reuse classification. For terminal
    /// operations, the digest is rebuilt with the operation row's binding copy, never
    /// request data.
    pub(crate) async fn classify_submission(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
        request: &OperationSubmissionRequest,
    ) -> Result<OperationSubmissionDecision, OperationRepositoryError> {
        let Some(stored) = load_stored_operation_any(connection, request.operation_id()).await?
        else {
            return match load_tombstone_any(connection, request.operation_id()).await? {
                Some(tombstone) if tombstone.product_user_id == product_user_id => {
                    Ok(OperationSubmissionDecision::Expired)
                }
                _ => Err(OperationRepositoryError::NotFound),
            };
        };
        if stored.operation.product_user_id != product_user_id
            || !stored.operation.matches_submission_context(request)
        {
            return Err(OperationRepositoryError::NotFound);
        }

        let now = database_now(connection).await?;
        if now >= stored.operation.expires_at {
            return Ok(OperationSubmissionDecision::Expired);
        }
        let head_binding = match lock_profile_head(connection, product_user_id).await {
            Ok(binding) => binding,
            Err(OperationRepositoryError::NotFound) => {
                return Ok(OperationSubmissionDecision::IntegrityUnavailable);
            }
            Err(error) => return Err(error),
        };
        if head_binding != stored.operation.account_binding_id {
            return Ok(OperationSubmissionDecision::IntegrityUnavailable);
        }
        let payload = match CanonicalOperationPayload::new(
            stored.operation.account_binding_id,
            request.observed_version,
            request.native_option_id,
            request.learning_option_id,
            request.target_option_ids.iter().copied(),
        ) {
            Ok(payload) => payload,
            Err(OperationDigestError::InvalidConfiguration) => {
                return Ok(classify_noncanonical_selection(
                    &stored,
                    request.observed_version,
                ));
            }
            Err(error) => return Err(map_digest_input(error)),
        };

        match stored.state {
            StoredOperationState::Authorized => {
                let digest = self
                    .digest
                    .create(&payload, stored.operation.expires_at)
                    .map_err(map_digest_failure)?;
                Ok(OperationSubmissionDecision::Fresh(
                    FreshOperationSubmission {
                        operation: stored.operation,
                        observed_version: request.observed_version,
                        digest: Some(digest),
                    },
                ))
            }
            StoredOperationState::Terminal {
                digest,
                result,
                stored_observed_version,
            } => {
                if stored_observed_version != request.observed_version {
                    return Ok(OperationSubmissionDecision::IdentifierReused);
                }
                match self
                    .digest
                    .verify(&digest, &payload, stored.operation.expires_at)
                {
                    Ok(()) => Ok(OperationSubmissionDecision::Replay {
                        operation_binding: stored.operation.account_binding_id,
                        result,
                    }),
                    Err(OperationDigestError::PayloadMismatch) => {
                        Ok(OperationSubmissionDecision::IdentifierReused)
                    }
                    Err(error) => Err(map_digest_failure(error)),
                }
            }
        }
    }

    /// Persist a first-use digest and logical result atomically with caller-owned writes.
    pub(crate) async fn store_result(
        &self,
        connection: &mut PgConnection,
        submission: &FreshOperationSubmission,
        result: &TerminalOperationResult,
    ) -> Result<TerminalOperationResult, OperationRepositoryError> {
        if result.completed_at.is_some() {
            return Err(OperationRepositoryError::InvalidInput);
        }
        let digest = submission
            .digest
            .as_ref()
            .ok_or(OperationRepositoryError::InvalidInput)?;
        let details = result
            .details
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| OperationRepositoryError::InvalidInput)?;
        let updated = sqlx::query(
            "UPDATE language_profile.profile_operations
                SET canonical_payload_hmac = $3,
                    payload_hmac_key_id = $4,
                    hash_rule_version = $5,
                    observed_version = $6,
                    state = 'terminal',
                    result_kind = $7,
                    error_code = $8,
                    resulting_language_set_id = $9::uuid,
                    resulting_version = $10,
                    current_version = $11,
                    result_details = $12::jsonb,
                    result_contract_major = $13,
                    completed_at = clock_timestamp()
              WHERE operation_id = $1::uuid
                AND product_user_id = $2::uuid
                AND account_binding_id = $14::uuid
                AND state = 'authorized'
                AND canonical_payload_hmac IS NULL",
        )
        .bind(uuid_text(submission.operation.operation_id()))
        .bind(uuid_text(submission.operation.product_user_id.as_bytes()))
        .bind(digest.digest_bytes().as_slice())
        .bind(digest.key_id().as_str())
        .bind(digest_version_text(digest.digest_format_version()))
        .bind(submission.observed_version.map(i64::from))
        .bind(result.kind.as_str())
        .bind(result.error_code.as_deref())
        .bind(result.resulting_language_set_id.map(|id| uuid_text(&id)))
        .bind(result.resulting_version.map(i64::from))
        .bind(result.current_version.map(i64::from))
        .bind(details)
        .bind(
            i16::try_from(result.contract_major)
                .map_err(|_| OperationRepositoryError::InvalidInput)?,
        )
        .bind(
            submission
                .operation
                .account_binding_id
                .to_canonical_uuid_text(),
        )
        .execute(&mut *connection)
        .await
        .map_err(classify_write)?
        .rows_affected();
        if updated != 1 {
            return Err(OperationRepositoryError::Conflict);
        }

        let stored = load_stored_operation_any(connection, submission.operation.operation_id())
            .await?
            .ok_or(OperationRepositoryError::CorruptStoredState)?;
        match stored.state {
            StoredOperationState::Terminal { result, .. } => Ok(result),
            StoredOperationState::Authorized => Err(OperationRepositoryError::CorruptStoredState),
        }
    }

    /// Atomically replace one eligible full row with the minimal non-reuse tombstone.
    ///
    /// `eligible_before` is a server-derived retention cutoff supplied by the owning
    /// cleanup application service. The repository additionally refuses compaction until
    /// the immutable operation expiry has passed. The tombstone schema has no binding or
    /// digest/result/context columns.
    pub(crate) async fn compact_to_tombstone(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
        operation_id: &[u8; 16],
        eligible_before: ServerInstant,
    ) -> Result<OperationCompactionOutcome, OperationRepositoryError> {
        let Some(stored) = load_stored_operation_any(connection, operation_id).await? else {
            return match load_tombstone_any(connection, operation_id).await? {
                Some(tombstone) if tombstone.product_user_id == product_user_id => {
                    Ok(OperationCompactionOutcome::AlreadyCompacted {
                        expired_at: tombstone.expired_at,
                    })
                }
                _ => Err(OperationRepositoryError::NotFound),
            };
        };
        if stored.operation.product_user_id != product_user_id {
            return Err(OperationRepositoryError::NotFound);
        }
        let now = database_now(connection).await?;
        if now < stored.operation.expires_at || stored.operation.authorized_at > eligible_before {
            return Ok(OperationCompactionOutcome::NotYetEligible);
        }

        let inserted = sqlx::query(
            "INSERT INTO language_profile.operation_nonreuse_tombstones(
                operation_id, product_user_id, expired_at)
             VALUES ($1::uuid, $2::uuid,
                     TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond')
             ON CONFLICT (operation_id) DO NOTHING",
        )
        .bind(uuid_text(operation_id))
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(stored.operation.expires_at.as_unix_micros())
        .execute(&mut *connection)
        .await
        .map_err(classify_write)?
        .rows_affected();
        if inserted == 0 {
            let tombstone = load_tombstone_any(connection, operation_id)
                .await?
                .ok_or(OperationRepositoryError::Conflict)?;
            if tombstone.product_user_id != product_user_id
                || tombstone.expired_at != stored.operation.expires_at
            {
                return Err(OperationRepositoryError::Conflict);
            }
        } else if inserted != 1 {
            return Err(OperationRepositoryError::CorruptStoredState);
        }

        let deleted = sqlx::query(
            "DELETE FROM language_profile.profile_operations
              WHERE operation_id = $1::uuid
                AND product_user_id = $2::uuid",
        )
        .bind(uuid_text(operation_id))
        .bind(uuid_text(product_user_id.as_bytes()))
        .execute(&mut *connection)
        .await
        .map_err(classify_write)?
        .rows_affected();
        if deleted != 1 {
            return Err(OperationRepositoryError::Conflict);
        }
        Ok(OperationCompactionOutcome::Compacted {
            expired_at: stored.operation.expires_at,
        })
    }

    /// Own the compaction transaction so the application adapter can remain SQLx-free.
    pub(crate) async fn compact_in_owned_transaction(
        &self,
        product_user_id: ProductUserId,
        operation_id: &[u8; 16],
        eligible_before: ServerInstant,
    ) -> Result<OperationCompactionOutcome, OperationRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let outcome = self
            .compact_to_tombstone(
                &mut transaction,
                product_user_id,
                operation_id,
                eligible_before,
            )
            .await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(outcome)
    }
}

fn existing_authorization(
    operation: AuthorizedOperation,
    product_user_id: ProductUserId,
    request: &OperationAuthorizationRequest,
) -> Result<OperationAuthorizationOutcome, OperationRepositoryError> {
    if operation.product_user_id != product_user_id {
        return Err(OperationRepositoryError::NotFound);
    }
    if !operation.matches_authorization(request) {
        return Err(OperationRepositoryError::Conflict);
    }
    Ok(OperationAuthorizationOutcome::Existing(operation))
}

fn owner_scoped_nonreuse(
    stored_owner: ProductUserId,
    request_owner: ProductUserId,
) -> OperationRepositoryError {
    if stored_owner == request_owner {
        OperationRepositoryError::Conflict
    } else {
        OperationRepositoryError::NotFound
    }
}

async fn lock_profile_head(
    connection: &mut PgConnection,
    product_user_id: ProductUserId,
) -> Result<AccountBindingId, OperationRepositoryError> {
    let row = sqlx::query(
        "SELECT account_binding_id::pg_catalog.text AS account_binding_id
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid
          FOR UPDATE",
    )
    .bind(uuid_text(product_user_id.as_bytes()))
    .fetch_optional(connection)
    .await
    .map_err(unavailable)?
    .ok_or(OperationRepositoryError::NotFound)?;
    let binding: String = row
        .try_get("account_binding_id")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    AccountBindingId::try_from_canonical_uuid_text(&binding)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)
}

struct StoredOperation {
    operation: AuthorizedOperation,
    state: StoredOperationState,
}

enum StoredOperationState {
    Authorized,
    Terminal {
        digest: StoredOperationDigest,
        result: TerminalOperationResult,
        stored_observed_version: Option<u32>,
    },
}

async fn load_full_any(
    connection: &mut PgConnection,
    operation_id: &[u8; 16],
) -> Result<Option<AuthorizedOperation>, OperationRepositoryError> {
    Ok(load_stored_operation_any(connection, operation_id)
        .await?
        .map(|stored| stored.operation))
}

async fn load_stored_operation_any(
    connection: &mut PgConnection,
    operation_id: &[u8; 16],
) -> Result<Option<StoredOperation>, OperationRepositoryError> {
    let row = sqlx::query(
        "SELECT operation_id::pg_catalog.text AS operation_id,
                product_user_id::pg_catalog.text AS product_user_id,
                account_binding_id::pg_catalog.text AS account_binding_id,
                onboarding_session_id::pg_catalog.text AS onboarding_session_id,
                document_id::pg_catalog.text AS document_id,
                correlation_id::pg_catalog.text AS correlation_id,
                (EXTRACT(EPOCH FROM authorized_at) * 1000000)::bigint
                    AS authorized_at_micros,
                (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros,
                state, canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                observed_version, result_kind, error_code,
                resulting_language_set_id::pg_catalog.text AS resulting_language_set_id,
                resulting_version, current_version,
                result_details::pg_catalog.text AS result_details_text,
                result_contract_major,
                (EXTRACT(EPOCH FROM completed_at) * 1000000)::bigint AS completed_at_micros
           FROM language_profile.profile_operations
          WHERE operation_id = $1::uuid
          FOR UPDATE",
    )
    .bind(uuid_text(operation_id))
    .fetch_optional(connection)
    .await
    .map_err(unavailable)?;
    row.as_ref().map(stored_operation_from_row).transpose()
}

fn stored_operation_from_row(row: &PgRow) -> Result<StoredOperation, OperationRepositoryError> {
    let operation = AuthorizedOperation {
        operation_id: uuid_column(row, "operation_id")?,
        product_user_id: ProductUserId::from_bytes(uuid_column(row, "product_user_id")?),
        account_binding_id: AccountBindingId::try_from_canonical_uuid_text(
            &row.try_get::<String, _>("account_binding_id")
                .map_err(|_| OperationRepositoryError::CorruptStoredState)?,
        )
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?,
        onboarding_session_id: uuid_column(row, "onboarding_session_id")?,
        document_id: uuid_column(row, "document_id")?,
        correlation_id: uuid_column(row, "correlation_id")?,
        authorized_at: ServerInstant::from_unix_micros(i64_column(row, "authorized_at_micros")?),
        expires_at: ServerInstant::from_unix_micros(i64_column(row, "expires_at_micros")?),
    };
    if operation.expires_at <= operation.authorized_at {
        return Err(OperationRepositoryError::CorruptStoredState);
    }

    let state: String = row
        .try_get("state")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    let stored_state = match state.as_str() {
        "authorized" => {
            if any_terminal_column_present(row)? {
                return Err(OperationRepositoryError::CorruptStoredState);
            }
            StoredOperationState::Authorized
        }
        "terminal" => terminal_state_from_row(row)?,
        _ => return Err(OperationRepositoryError::CorruptStoredState),
    };
    Ok(StoredOperation {
        operation,
        state: stored_state,
    })
}

fn terminal_state_from_row(row: &PgRow) -> Result<StoredOperationState, OperationRepositoryError> {
    let digest_bytes: Vec<u8> = required_column(row, "canonical_payload_hmac")?;
    let key_id: String = required_column(row, "payload_hmac_key_id")?;
    let version_text: String = required_column(row, "hash_rule_version")?;
    let digest = StoredOperationDigest::from_persisted(
        &digest_bytes,
        key_id,
        parse_digest_version(&version_text)?,
    )
    .map_err(map_persisted_digest)?;
    let observed_version = optional_u32(row, "observed_version")?;
    let kind = TerminalOperationResultKind::parse(&required_column::<String>(row, "result_kind")?)?;
    let error_code: Option<String> = row
        .try_get("error_code")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    let resulting_language_set_id = row
        .try_get::<Option<String>, _>("resulting_language_set_id")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?
        .map(|value| parse_uuid_text(&value).ok_or(OperationRepositoryError::CorruptStoredState))
        .transpose()?;
    let resulting_version = optional_u32(row, "resulting_version")?;
    let current_version = optional_u32(row, "current_version")?;
    let details = row
        .try_get::<Option<String>, _>("result_details_text")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?
        .map(|encoded| {
            serde_json::from_str(&encoded).map_err(|_| OperationRepositoryError::CorruptStoredState)
        })
        .transpose()?;
    let contract_major = u16::try_from(required_column::<i16>(row, "result_contract_major")?)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    let completed_at = Some(ServerInstant::from_unix_micros(required_column::<i64>(
        row,
        "completed_at_micros",
    )?));
    let result = TerminalOperationResult::validated(
        kind,
        error_code,
        resulting_language_set_id,
        resulting_version,
        current_version,
        details,
        contract_major,
        completed_at,
    )
    .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    Ok(StoredOperationState::Terminal {
        digest,
        result,
        stored_observed_version: observed_version,
    })
}

fn any_terminal_column_present(row: &PgRow) -> Result<bool, OperationRepositoryError> {
    let present: bool = row
        .try_get::<Option<Vec<u8>>, _>("canonical_payload_hmac")
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?
        .is_some()
        || row
            .try_get::<Option<String>, _>("payload_hmac_key_id")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<String>, _>("hash_rule_version")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<String>, _>("result_kind")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<i64>, _>("observed_version")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<String>, _>("error_code")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<String>, _>("resulting_language_set_id")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<i64>, _>("resulting_version")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<i64>, _>("current_version")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<String>, _>("result_details_text")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<i16>, _>("result_contract_major")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some()
        || row
            .try_get::<Option<i64>, _>("completed_at_micros")
            .map_err(|_| OperationRepositoryError::CorruptStoredState)?
            .is_some();
    Ok(present)
}

#[derive(Clone, Copy)]
struct StoredTombstone {
    product_user_id: ProductUserId,
    expired_at: ServerInstant,
}

async fn load_tombstone_any(
    connection: &mut PgConnection,
    operation_id: &[u8; 16],
) -> Result<Option<StoredTombstone>, OperationRepositoryError> {
    // Tombstones are immutable (runtime role: SELECT, INSERT only). FOR UPDATE would
    // require UPDATE privilege and fail closed as unavailable after compaction.
    let row = sqlx::query(
        "SELECT product_user_id::pg_catalog.text AS product_user_id,
                (EXTRACT(EPOCH FROM expired_at) * 1000000)::bigint AS expired_at_micros
           FROM language_profile.operation_nonreuse_tombstones
          WHERE operation_id = $1::uuid",
    )
    .bind(uuid_text(operation_id))
    .fetch_optional(connection)
    .await
    .map_err(unavailable)?;
    row.as_ref()
        .map(|row| {
            Ok(StoredTombstone {
                product_user_id: ProductUserId::from_bytes(uuid_column(row, "product_user_id")?),
                expired_at: ServerInstant::from_unix_micros(i64_column(row, "expired_at_micros")?),
            })
        })
        .transpose()
}

async fn database_now(
    connection: &mut PgConnection,
) -> Result<ServerInstant, OperationRepositoryError> {
    let micros: i64 =
        sqlx::query_scalar("SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000000)::bigint")
            .fetch_one(connection)
            .await
            .map_err(unavailable)?;
    Ok(ServerInstant::from_unix_micros(micros))
}

fn uuid_column(row: &PgRow, name: &str) -> Result<[u8; 16], OperationRepositoryError> {
    let value: String = row
        .try_get(name)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?;
    parse_uuid_text(&value).ok_or(OperationRepositoryError::CorruptStoredState)
}

fn i64_column(row: &PgRow, name: &str) -> Result<i64, OperationRepositoryError> {
    row.try_get(name)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)
}

fn required_column<T>(row: &PgRow, name: &str) -> Result<T, OperationRepositoryError>
where
    for<'decode> T: sqlx::Decode<'decode, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get::<Option<T>, _>(name)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?
        .ok_or(OperationRepositoryError::CorruptStoredState)
}

fn optional_u32(row: &PgRow, name: &str) -> Result<Option<u32>, OperationRepositoryError> {
    row.try_get::<Option<i64>, _>(name)
        .map_err(|_| OperationRepositoryError::CorruptStoredState)?
        .map(|value| u32::try_from(value).map_err(|_| OperationRepositoryError::CorruptStoredState))
        .transpose()
}

fn digest_version_text(version: u8) -> String {
    format!("{DIGEST_VERSION_PREFIX}{version}")
}

fn parse_digest_version(value: &str) -> Result<u8, OperationRepositoryError> {
    value
        .strip_prefix(DIGEST_VERSION_PREFIX)
        .and_then(|version| version.parse().ok())
        .ok_or(OperationRepositoryError::CorruptStoredState)
}

fn is_bounded_code(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn classify_noncanonical_selection(
    stored: &StoredOperation,
    observed_version: Option<u32>,
) -> OperationSubmissionDecision {
    match &stored.state {
        StoredOperationState::Authorized => {
            OperationSubmissionDecision::Fresh(FreshOperationSubmission {
                operation: stored.operation,
                observed_version,
                digest: None,
            })
        }
        StoredOperationState::Terminal { .. } => OperationSubmissionDecision::IdentifierReused,
    }
}

fn map_digest_input(_: OperationDigestError) -> OperationRepositoryError {
    OperationRepositoryError::InvalidInput
}

fn map_persisted_digest(error: OperationDigestError) -> OperationRepositoryError {
    match error {
        OperationDigestError::MalformedDigest
        | OperationDigestError::MalformedKeyId
        | OperationDigestError::UnsupportedVersion => OperationRepositoryError::CorruptStoredState,
        _ => map_digest_failure(error),
    }
}

fn map_digest_failure(error: OperationDigestError) -> OperationRepositoryError {
    match error {
        OperationDigestError::MalformedDigest
        | OperationDigestError::MalformedKeyId
        | OperationDigestError::UnsupportedVersion
        | OperationDigestError::WrongPurpose
        | OperationDigestError::PayloadMismatch => OperationRepositoryError::CorruptStoredState,
        OperationDigestError::InvalidConfiguration
        | OperationDigestError::UnknownKey
        | OperationDigestError::ExpiredKey
        | OperationDigestError::InsufficientVerificationCoverage => {
            OperationRepositoryError::DigestUnavailable
        }
    }
}

fn classify_write(error: sqlx::Error) -> OperationRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            OperationRepositoryError::Conflict
        }
        _ => OperationRepositoryError::Unavailable,
    }
}

fn unavailable(_: sqlx::Error) -> OperationRepositoryError {
    OperationRepositoryError::Unavailable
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
    let mut bytes = [0_u8; 16];
    hex::decode_to_slice(compact, &mut bytes).ok()?;
    Some(bytes)
}
