//! Compact HS256 timing-anchor JWS (ADR-0005, FR-EXP-016, RISK-016).
//!
//! Issued only for assigned experiment delivery. The verifier is purpose-separated
//! from Firebase RS256: algorithm HS256 only (no negotiation), type
//! `lewo-onboarding-time-anchor+jwt`, fixed issuer/audience, and a dedicated key ring.
//!
//! Signed claims bind anchor ID/`anchoredAt`, document/user/session/correlation IDs,
//! experiment/version, assignment/variant, document issue/expiry, schema and allowlist
//! versions, evidence deadline, purpose, and key ID. The token contains no bearer
//! credential, external subject, selected language, or date of birth.
//!
//! User binding is the document's server-issued [`AccountBindingId`] (ADR-0007), not
//! [`shared_kernel::ProductUserId`] and not a Firebase subject.
//!
//! Key model: exactly one active signing key and zero or more retained verify-only
//! keys. Retained keys never issue anchors. Active and previous keys remain verifiable
//! for the nine-day ring (24-hour document + 7-day evidence + one-day margin). Rotation
//! is a validated transition from the previous active key: the predecessor is retained
//! with at least its existing `verify_until`, which must cover every anchor it could
//! have issued. Configurations that truncate that horizon are rejected.
//!
//! Online/offline classification (FR-EXP-016): `candidate = anchoredAt + elapsed`.
//! Receipt before document expiry with `receivedAt - candidate` in `[-2s, +30s]` is
//! `online_received` and uses `receivedAt`. Otherwise `offline_anchored` only when the
//! candidate is no later than receipt + 2s and no more than seven days before receipt.

// T154 consumes HS256 issuance through `TimingAnchorIssuer`. T161/T162 verify
// exposure events through `TimingAnchorVerifier`; application classification owns
// counted online/offline vs diagnostic-only. This adapter still classifies in
// unit tests that compile the file via `#[path]`.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "issuance and verify are live; classify waits for exposure classification"
    )
)]

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, decode_header,
};
use rand::TryRng;
use rand::rngs::SysRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use shared_kernel::{AccountBindingId, ServerClock, ServerInstant};
use thiserror::Error;

use crate::application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, IssueTimingAnchorCommand,
    IssueTimingAnchorError, IssuedScreenTimingAnchor, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion, TimingAnchorDiagnostic, TimingAnchorIssuer,
    TimingAnchorVerifier, TimingAnchorVerifyOutcome, VerifyTimingAnchorCommand,
    VerifyTimingAnchorError,
};
use crate::domain::screen_document::{
    CorrelationId, OnboardingSessionId, SchemaVersion, ScreenDocumentId,
};

const TOKEN_TYP: &str = "lewo-onboarding-time-anchor+jwt";
const ISSUER: &str = "lewo.onboarding.timing-anchor";
const AUDIENCE: &str = "lewo.onboarding.timing-anchor.verify";
const TIMING_ANCHOR_PURPOSE: &str = "timing-anchor";
const TIMING_ANCHOR_PURPOSE_CLAIM: &str = "timing-anchor-v1";
const KEY_ID_DOMAIN_SEPARATOR: &[u8] = b"lewo.onboarding.timing-anchor-key-id\0";
pub const TIMING_ANCHOR_ENCODING_VERSION: u8 = 1;
/// Canonical base64url-no-pad length of a SHA-256 fingerprint (32 bytes → 43 chars).
pub const TIMING_ANCHOR_KEY_ID_CHARS: usize = 43;
const TIMING_ANCHOR_DIGEST_BYTES: usize = 32;
const MINIMUM_HMAC_KEY_BYTES: usize = 32;
const MAXIMUM_HMAC_KEY_BYTES: usize = 64;
const MAXIMUM_PURPOSE_CHARS: usize = 64;
const MAXIMUM_RETAINED_KEYS: usize = 31;
const MAXIMUM_TOKEN_BYTES: usize = 4096;
const MAXIMUM_HEADER_SEGMENT_BYTES: usize = 4 * 1024;
const MAXIMUM_PAYLOAD_SEGMENT_BYTES: usize = 12 * 1024;
const MICROS_PER_MILLISECOND: i64 = 1_000;
const MICROS_PER_SECOND: i64 = 1_000_000;
const TWO_SECONDS_MICROS: i64 = 2 * MICROS_PER_SECOND;
const THIRTY_SECONDS_MICROS: i64 = 30 * MICROS_PER_SECOND;
const DAY_MICROS: i64 = 86_400 * MICROS_PER_SECOND;
const SEVEN_DAYS_MICROS: i64 = 7 * DAY_MICROS;
const MAXIMUM_DOCUMENT_LIFETIME_MICROS: i64 = DAY_MICROS;
/// ADR-0005: 24-hour document window + seven delivery days + one-day operational margin.
const NINE_DAY_VERIFICATION_HORIZON_MICROS: i64 =
    MAXIMUM_DOCUMENT_LIFETIME_MICROS + SEVEN_DAYS_MICROS + DAY_MICROS;
const MAXIMUM_SCHEMA_VERSION_CHARS: usize = 128;

/// Bounded purpose tag cryptographically bound into a key identifier.
#[derive(Clone, PartialEq, Eq)]
pub struct TimingAnchorKeyPurpose(Box<str>);

impl TimingAnchorKeyPurpose {
    pub fn new(value: String) -> Result<Self, TimingAnchorError> {
        if value.is_empty()
            || value.chars().count() > MAXIMUM_PURPOSE_CHARS
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn timing_anchor() -> Self {
        Self(TIMING_ANCHOR_PURPOSE.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TimingAnchorKeyPurpose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TimingAnchorKeyPurpose")
            .field(&self.as_str())
            .finish()
    }
}

/// Stable, bounded key identifier persisted with each issued anchor.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TimingAnchorKeyId(Box<str>);

impl TimingAnchorKeyId {
    /// Parse a persisted key ID. Accepts only the canonical SHA-256 fingerprint form.
    pub fn new(value: String) -> Result<Self, TimingAnchorError> {
        parse_persisted_key_id(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TimingAnchorKeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TimingAnchorKeyId")
            .field(&self.as_str())
            .finish()
    }
}

/// Purpose-tagged secret key material. Debug output never contains key bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct TimingAnchorKeyMaterial {
    key_id: TimingAnchorKeyId,
    purpose: TimingAnchorKeyPurpose,
    encoding_version: u8,
    secret: Box<[u8]>,
}

impl TimingAnchorKeyMaterial {
    /// Construct material and derive its full SHA-256 key fingerprint.
    pub fn new(
        purpose: TimingAnchorKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, TimingAnchorError> {
        validate_material(&purpose, encoding_version, &secret)?;
        let key_id = derive_key_id(&purpose, encoding_version, &secret)?;
        Ok(Self {
            key_id,
            purpose,
            encoding_version,
            secret: secret.into_boxed_slice(),
        })
    }

    /// Validate operator-supplied key metadata against the secret material.
    pub fn from_expected_key_id(
        expected_key_id: TimingAnchorKeyId,
        purpose: TimingAnchorKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, TimingAnchorError> {
        validate_material(&purpose, encoding_version, &secret)?;
        let derived_key_id = derive_key_id(&purpose, encoding_version, &secret)?;
        if expected_key_id != derived_key_id {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        Ok(Self {
            key_id: derived_key_id,
            purpose,
            encoding_version,
            secret: secret.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &TimingAnchorKeyId {
        &self.key_id
    }

    #[must_use]
    pub fn purpose(&self) -> &TimingAnchorKeyPurpose {
        &self.purpose
    }

    #[must_use]
    pub const fn encoding_version(&self) -> u8 {
        self.encoding_version
    }
}

impl fmt::Debug for TimingAnchorKeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimingAnchorKeyMaterial")
            .field("key_id", &self.key_id)
            .field("purpose", &self.purpose)
            .field("encoding_version", &self.encoding_version)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// The only key permitted to issue new timing anchors.
#[derive(Clone, PartialEq, Eq)]
pub struct ActiveTimingAnchorKey {
    material: TimingAnchorKeyMaterial,
    sign_from: ServerInstant,
    sign_until: ServerInstant,
    verify_until: ServerInstant,
}

impl ActiveTimingAnchorKey {
    pub fn new(
        material: TimingAnchorKeyMaterial,
        sign_from: ServerInstant,
        sign_until: ServerInstant,
        verify_until: ServerInstant,
    ) -> Result<Self, TimingAnchorError> {
        require_timing_anchor_purpose(&material)?;
        if sign_from.as_unix_micros() >= sign_until.as_unix_micros() {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        ensure_nine_day_verification_horizon(sign_until, verify_until)?;
        Ok(Self {
            material,
            sign_from,
            sign_until,
            verify_until,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &TimingAnchorKeyId {
        self.material.key_id()
    }

    #[must_use]
    #[expect(
        dead_code,
        reason = "sign window accessor reserved for key-ring and event-ingestion consumers"
    )]
    pub const fn sign_from(&self) -> ServerInstant {
        self.sign_from
    }

    #[must_use]
    pub const fn sign_until(&self) -> ServerInstant {
        self.sign_until
    }

    #[must_use]
    pub const fn verify_until(&self) -> ServerInstant {
        self.verify_until
    }
}

impl fmt::Debug for ActiveTimingAnchorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveTimingAnchorKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.material.encoding_version())
            .field("sign_from", &self.sign_from)
            .field("sign_until", &self.sign_until)
            .field("verify_until", &self.verify_until)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Prior key accepted only for verification until a server-controlled instant.
///
/// `sign_until` is the last instant this key was allowed to issue anchors. `verify_until`
/// MUST cover that issuance window plus the nine-day evidence horizon (ADR-0005).
#[derive(Clone, PartialEq, Eq)]
pub struct RetainedTimingAnchorKey {
    material: TimingAnchorKeyMaterial,
    sign_until: ServerInstant,
    verify_until: ServerInstant,
}

impl RetainedTimingAnchorKey {
    pub fn new(
        material: TimingAnchorKeyMaterial,
        sign_until: ServerInstant,
        verify_until: ServerInstant,
    ) -> Result<Self, TimingAnchorError> {
        require_timing_anchor_purpose(&material)?;
        ensure_nine_day_verification_horizon(sign_until, verify_until)?;
        Ok(Self {
            material,
            sign_until,
            verify_until,
        })
    }

    /// Retain a previous active key without truncating its verification horizon.
    pub fn from_active(active: ActiveTimingAnchorKey) -> Result<Self, TimingAnchorError> {
        Self::new(active.material, active.sign_until, active.verify_until)
    }

    #[must_use]
    pub fn key_id(&self) -> &TimingAnchorKeyId {
        self.material.key_id()
    }

    #[must_use]
    pub const fn sign_until(&self) -> ServerInstant {
        self.sign_until
    }

    #[must_use]
    pub const fn verify_until(&self) -> ServerInstant {
        self.verify_until
    }
}

impl fmt::Debug for RetainedTimingAnchorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetainedTimingAnchorKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.material.encoding_version())
            .field("sign_until", &self.sign_until)
            .field("verify_until", &self.verify_until)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Validated active/retained key family for timing anchors.
#[derive(Clone, PartialEq, Eq)]
pub struct TimingAnchorKeyRing {
    active: ActiveTimingAnchorKey,
    retained: Vec<RetainedTimingAnchorKey>,
}

impl TimingAnchorKeyRing {
    pub fn new(
        active: ActiveTimingAnchorKey,
        retained: Vec<RetainedTimingAnchorKey>,
    ) -> Result<Self, TimingAnchorError> {
        if retained.len() > MAXIMUM_RETAINED_KEYS {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        if retained.iter().any(|key| key.key_id() == active.key_id()) {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        for (index, key) in retained.iter().enumerate() {
            if retained[..index]
                .iter()
                .any(|other| other.key_id() == key.key_id())
            {
                return Err(TimingAnchorError::InvalidConfiguration);
            }
        }
        Ok(Self { active, retained })
    }

    /// Replace the active key, retaining the predecessor with its existing `verify_until`.
    pub fn rotate(self, new_active: ActiveTimingAnchorKey) -> Result<Self, TimingAnchorError> {
        let predecessor = RetainedTimingAnchorKey::from_active(self.active)?;
        let mut retained = self.retained;
        retained.insert(0, predecessor);
        Self::new(new_active, retained)
    }

    #[must_use]
    #[expect(
        dead_code,
        reason = "active-key accessor reserved for key-ring and event-ingestion consumers"
    )]
    pub fn active(&self) -> &ActiveTimingAnchorKey {
        &self.active
    }

    #[must_use]
    pub fn retained(&self) -> &[RetainedTimingAnchorKey] {
        &self.retained
    }
}

impl fmt::Debug for TimingAnchorKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimingAnchorKeyRing")
            .field("active_key_id", self.active.key_id())
            .field("retained_key_count", &self.retained.len())
            .field("key_material", &"REDACTED")
            .finish()
    }
}

/// Random server-issued timing-anchor identity (TypeSpec `TimingAnchorId`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimingAnchorId([u8; 16]);

impl TimingAnchorId {
    /// Generate a fresh UUIDv4 with an RFC-compatible variant using CSPRNG.
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0_u8; 16];
        SysRng
            .try_fill_bytes(&mut bytes)
            .expect("OS randomness unavailable");
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(bytes)
    }

    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }

    #[must_use]
    pub fn to_canonical_uuid_text(self) -> String {
        format_uuid(&self.0)
    }
}

impl fmt::Debug for TimingAnchorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TimingAnchorId([REDACTED])")
    }
}

/// Assigned-delivery issuance inputs. Assignment identity and variant are required.
#[derive(Clone, PartialEq, Eq)]
pub struct TimingAnchorIssueRequest {
    document_id: ScreenDocumentId,
    account_binding_id: AccountBindingId,
    session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
    experiment_id: LanguageProfileOnboardingExperimentId,
    experiment_version: LanguageProfileOnboardingExperimentVersion,
    document_issued_at: ServerInstant,
    document_expires_at: ServerInstant,
    schema_version: SchemaVersion,
    allowlist_version: u32,
}

impl TimingAnchorIssueRequest {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        session_id: OnboardingSessionId,
        correlation_id: CorrelationId,
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        document_issued_at: ServerInstant,
        document_expires_at: ServerInstant,
        schema_version: SchemaVersion,
        allowlist_version: u32,
    ) -> Self {
        Self {
            document_id,
            account_binding_id,
            session_id,
            correlation_id,
            assignment_id,
            variant,
            experiment_id,
            experiment_version,
            document_issued_at,
            document_expires_at,
            schema_version,
            allowlist_version,
        }
    }

    #[must_use]
    pub fn bindings(&self) -> TimingAnchorBindings {
        TimingAnchorBindings {
            document_id: self.document_id,
            account_binding_id: self.account_binding_id,
            session_id: self.session_id,
            correlation_id: self.correlation_id,
            assignment_id: self.assignment_id,
            variant: self.variant,
            document_expires_at: self.document_expires_at,
            schema_version: self.schema_version.clone(),
            allowlist_version: self.allowlist_version,
        }
    }
}

impl fmt::Debug for TimingAnchorIssueRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimingAnchorIssueRequest")
            .field("document_id", &self.document_id)
            .field("account_binding_id", &"REDACTED")
            .field("session_id", &self.session_id)
            .field("correlation_id", &self.correlation_id)
            .field("assignment_id", &self.assignment_id)
            .field("variant", &self.variant)
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("document_issued_at", &self.document_issued_at)
            .field("document_expires_at", &self.document_expires_at)
            .field("schema_version", &self.schema_version)
            .field("allowlist_version", &self.allowlist_version)
            .finish()
    }
}

/// Expected bindings supplied at verification. Mismatches fail closed.
#[derive(Clone, PartialEq, Eq)]
pub struct TimingAnchorBindings {
    document_id: ScreenDocumentId,
    account_binding_id: AccountBindingId,
    session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
    document_expires_at: ServerInstant,
    schema_version: SchemaVersion,
    allowlist_version: u32,
}

impl TimingAnchorBindings {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    #[allow(dead_code)] // T156 verify callers construct expected bindings outside this module.
    pub fn new(
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        session_id: OnboardingSessionId,
        correlation_id: CorrelationId,
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
        document_expires_at: ServerInstant,
        schema_version: SchemaVersion,
        allowlist_version: u32,
    ) -> Self {
        Self {
            document_id,
            account_binding_id,
            session_id,
            correlation_id,
            assignment_id,
            variant,
            document_expires_at,
            schema_version,
            allowlist_version,
        }
    }
}

impl fmt::Debug for TimingAnchorBindings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimingAnchorBindings")
            .field("document_id", &self.document_id)
            .field("account_binding_id", &"REDACTED")
            .field("session_id", &self.session_id)
            .field("correlation_id", &self.correlation_id)
            .field("assignment_id", &self.assignment_id)
            .field("variant", &self.variant)
            .field("document_expires_at", &self.document_expires_at)
            .field("schema_version", &self.schema_version)
            .field("allowlist_version", &self.allowlist_version)
            .finish()
    }
}

/// Issued compact JWS plus public TypeSpec fields. Token bytes are never in Debug.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedTimingAnchor {
    token: Box<str>,
    anchor_id: TimingAnchorId,
    anchored_at: ServerInstant,
    expires_at: ServerInstant,
    key_id: TimingAnchorKeyId,
}

impl IssuedTimingAnchor {
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    #[must_use]
    pub const fn anchor_id(&self) -> TimingAnchorId {
        self.anchor_id
    }

    #[must_use]
    pub const fn anchored_at(&self) -> ServerInstant {
        self.anchored_at
    }

    #[must_use]
    pub const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }

    #[must_use]
    pub fn key_id(&self) -> &TimingAnchorKeyId {
        &self.key_id
    }
}

impl fmt::Debug for IssuedTimingAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedTimingAnchor")
            .field("token", &"REDACTED")
            .field("anchor_id", &self.anchor_id)
            .field("anchored_at", &self.anchored_at)
            .field("expires_at", &self.expires_at)
            .field("key_id", &self.key_id)
            .finish()
    }
}

/// Cryptographically verified anchor after signature, type, and binding checks.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedTimingAnchor {
    anchor_id: TimingAnchorId,
    anchored_at: ServerInstant,
    document_expires_at: ServerInstant,
    evidence_deadline: ServerInstant,
    key_id: TimingAnchorKeyId,
    bindings: TimingAnchorBindings,
}

impl VerifiedTimingAnchor {
    #[must_use]
    pub const fn anchor_id(&self) -> TimingAnchorId {
        self.anchor_id
    }

    #[must_use]
    pub const fn anchored_at(&self) -> ServerInstant {
        self.anchored_at
    }

    #[must_use]
    pub const fn document_expires_at(&self) -> ServerInstant {
        self.document_expires_at
    }

    #[must_use]
    pub const fn evidence_deadline(&self) -> ServerInstant {
        self.evidence_deadline
    }

    #[must_use]
    #[expect(dead_code, reason = "key identity reserved for ingestion diagnostics")]
    pub fn key_id(&self) -> &TimingAnchorKeyId {
        &self.key_id
    }

    #[must_use]
    #[expect(dead_code, reason = "bindings reserved for ingestion diagnostics")]
    pub fn bindings(&self) -> &TimingAnchorBindings {
        &self.bindings
    }
}

impl fmt::Debug for VerifiedTimingAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedTimingAnchor")
            .field("anchor_id", &self.anchor_id)
            .field("anchored_at", &self.anchored_at)
            .field("document_expires_at", &self.document_expires_at)
            .field("evidence_deadline", &self.evidence_deadline)
            .field("key_id", &self.key_id)
            .field("bindings", &self.bindings)
            .finish()
    }
}

/// Server-anchored exposure timing after a successful JWS verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExposureTiming {
    OnlineReceived { canonical_at: ServerInstant },
    OfflineAnchored { canonical_at: ServerInstant },
    Diagnostic { reason: TimingDiagnosticReason },
}

/// Bound failures that remain diagnostic-only (FR-EXP-016, RISK-016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingDiagnosticReason {
    ExpiredEvidence,
    ElapsedOutOfRange,
    DerivedTimeInFuture,
    RetryWindowExceeded,
}

impl TimingDiagnosticReason {
    #[must_use]
    #[expect(
        dead_code,
        reason = "diagnostic reason text reserved for event-ingestion consumers"
    )]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExpiredEvidence => "expired_evidence",
            Self::ElapsedOutOfRange => "elapsed_out_of_range",
            Self::DerivedTimeInFuture => "derived_time_in_future",
            Self::RetryWindowExceeded => "retry_window_exceeded",
        }
    }
}

/// HS256 timing-anchor issuer/verifier bound to a server clock and key ring.
#[derive(Clone)]
pub struct TimingAnchor {
    key_ring: TimingAnchorKeyRing,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl TimingAnchor {
    #[must_use]
    pub fn new(key_ring: TimingAnchorKeyRing, clock: Arc<dyn ServerClock + Send + Sync>) -> Self {
        Self { key_ring, clock }
    }

    /// Issue a compact HS256 JWS. Assignment identity and variant are required.
    pub fn issue(
        &self,
        request: &TimingAnchorIssueRequest,
    ) -> Result<IssuedTimingAnchor, TimingAnchorError> {
        validate_issue_request(request)?;
        let now = self.clock.now();
        if request.document_issued_at.as_unix_micros() > now.as_unix_micros()
            || request.document_expires_at.as_unix_micros() <= now.as_unix_micros()
        {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        let evidence_deadline = add_micros(request.document_expires_at, SEVEN_DAYS_MICROS)?;
        self.ensure_active_signing_coverage(evidence_deadline)?;
        let anchor_id = TimingAnchorId::generate();
        let claims = TimingAnchorClaims::from_issue(request, anchor_id, now, evidence_deadline)?;
        let mut header = Header::new(Algorithm::HS256);
        header.typ = Some(TOKEN_TYP.to_owned());
        header.kid = Some(self.key_ring.active.key_id().as_str().to_owned());
        let encoding_key = EncodingKey::from_secret(&self.key_ring.active.material.secret)
            .map_err(|_| TimingAnchorError::InvalidConfiguration)?;
        let token = encode_compact(&header, &claims, &encoding_key)?;
        if token.len() > MAXIMUM_TOKEN_BYTES {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        Ok(IssuedTimingAnchor {
            token: token.into_boxed_str(),
            anchor_id,
            anchored_at: now,
            expires_at: evidence_deadline,
            key_id: self.key_ring.active.key_id().clone(),
        })
    }

    /// Verify signature, algorithm, type, issuer, audience, purpose, key, and bindings.
    pub fn verify(
        &self,
        token: &str,
        expected: &TimingAnchorBindings,
    ) -> Result<VerifiedTimingAnchor, TimingAnchorError> {
        if token.is_empty() || token.len() > MAXIMUM_TOKEN_BYTES {
            return Err(TimingAnchorError::MalformedToken);
        }
        let token_bytes = token.as_bytes();
        let mut segments = token_bytes.split(|byte| *byte == b'.');
        let protected_header = segments.next().ok_or(TimingAnchorError::MalformedToken)?;
        let payload = segments.next().ok_or(TimingAnchorError::MalformedToken)?;
        let signature = segments.next().ok_or(TimingAnchorError::MalformedToken)?;
        if segments.next().is_some()
            || protected_header.is_empty()
            || payload.is_empty()
            || signature.is_empty()
            || protected_header.len() > MAXIMUM_HEADER_SEGMENT_BYTES
            || payload.len() > MAXIMUM_PAYLOAD_SEGMENT_BYTES
        {
            return Err(TimingAnchorError::MalformedToken);
        }

        let header = decode_header(token).map_err(|_| TimingAnchorError::MalformedToken)?;
        if header.alg != Algorithm::HS256 {
            return Err(TimingAnchorError::WrongAlgorithm);
        }
        if header.typ.as_deref() != Some(TOKEN_TYP) {
            return Err(TimingAnchorError::WrongType);
        }
        let key_id = header
            .kid
            .as_deref()
            .ok_or(TimingAnchorError::MalformedToken)?;
        let key_id = TimingAnchorKeyId::new(key_id.to_owned())?;
        let (material, verify_until) = self.lookup_verifiable_key(&key_id)?;
        if material.purpose().as_str() != TIMING_ANCHOR_PURPOSE {
            return Err(TimingAnchorError::WrongPurpose);
        }
        if material.encoding_version() != TIMING_ANCHOR_ENCODING_VERSION {
            return Err(TimingAnchorError::UnsupportedVersion);
        }
        let now = self.clock.now();
        if now.as_unix_micros() >= verify_until.as_unix_micros() {
            return Err(TimingAnchorError::ExpiredKey);
        }

        let mut validation = Validation::new(Algorithm::HS256);
        validation.algorithms = vec![Algorithm::HS256];
        validation.leeway = 0;
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.set_required_spec_claims(&["iss", "aud", "exp", "iat"]);
        validation.set_issuer(&[ISSUER]);
        validation.set_audience(&[AUDIENCE]);
        let decoding_key = DecodingKey::from_secret(&material.secret)
            .map_err(|_| TimingAnchorError::InvalidConfiguration)?;
        let token_data = decode::<TimingAnchorClaims>(token, &decoding_key, &validation)
            .map_err(|_| TimingAnchorError::MalformedToken)?;
        token_data.claims.into_verified(key_id, expected)
    }

    /// Classify a verified anchor using client elapsed milliseconds and server receipt.
    #[must_use]
    pub fn classify(
        verified: &VerifiedTimingAnchor,
        elapsed_milliseconds: u32,
        received_at: ServerInstant,
    ) -> ExposureTiming {
        classify_exposure(verified, elapsed_milliseconds, received_at)
    }

    /// Verify then classify. Crypto failures are `Err`; bound failures are diagnostic.
    pub fn verify_and_classify(
        &self,
        token: &str,
        expected: &TimingAnchorBindings,
        elapsed_milliseconds: u32,
        received_at: ServerInstant,
    ) -> Result<ExposureTiming, TimingAnchorError> {
        let verified = self.verify(token, expected)?;
        Ok(Self::classify(&verified, elapsed_milliseconds, received_at))
    }

    fn ensure_active_signing_coverage(
        &self,
        required_until: ServerInstant,
    ) -> Result<(), TimingAnchorError> {
        let now = self.clock.now();
        if required_until.as_unix_micros() <= now.as_unix_micros() {
            return Err(TimingAnchorError::InsufficientVerificationCoverage);
        }
        let active = &self.key_ring.active;
        if now < active.sign_from || now >= active.sign_until {
            return Err(TimingAnchorError::ExpiredKey);
        }
        if now >= active.verify_until {
            return Err(TimingAnchorError::ExpiredKey);
        }
        if active.verify_until.as_unix_micros() < required_until.as_unix_micros() {
            return Err(TimingAnchorError::InsufficientVerificationCoverage);
        }
        Ok(())
    }

    fn lookup_verifiable_key(
        &self,
        key_id: &TimingAnchorKeyId,
    ) -> Result<(&TimingAnchorKeyMaterial, ServerInstant), TimingAnchorError> {
        if self.key_ring.active.key_id() == key_id {
            return Ok((
                &self.key_ring.active.material,
                self.key_ring.active.verify_until,
            ));
        }
        let retained = self
            .key_ring
            .retained
            .iter()
            .find(|key| key.key_id() == key_id)
            .ok_or(TimingAnchorError::UnknownKey)?;
        Ok((&retained.material, retained.verify_until))
    }
}

impl fmt::Debug for TimingAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimingAnchor")
            .field("key_ring", &self.key_ring)
            .field("clock", &"ServerClock")
            .finish()
    }
}

impl TimingAnchorIssuer for TimingAnchor {
    fn issue(
        &self,
        command: &IssueTimingAnchorCommand,
    ) -> Result<IssuedScreenTimingAnchor, IssueTimingAnchorError> {
        let request = TimingAnchorIssueRequest::new(
            command.document_id(),
            command.account_binding_id(),
            command.session_id(),
            command.correlation_id(),
            command.assignment_id(),
            command.variant(),
            command.experiment_id(),
            command.experiment_version(),
            command.document_issued_at(),
            command.document_expires_at(),
            command.schema_version().clone(),
            command.allowlist_version(),
        );
        let issued =
            TimingAnchor::issue(self, &request).map_err(|_| IssueTimingAnchorError::Unavailable)?;
        Ok(IssuedScreenTimingAnchor::new(
            issued.token().to_owned(),
            issued.anchor_id().as_bytes(),
            issued.anchored_at(),
            issued.expires_at(),
            issued.key_id().as_str(),
        ))
    }
}

impl TimingAnchorVerifier for TimingAnchor {
    fn verify(
        &self,
        command: &VerifyTimingAnchorCommand,
    ) -> Result<TimingAnchorVerifyOutcome, VerifyTimingAnchorError> {
        let expected = TimingAnchorBindings::new(
            command.document_id(),
            command.account_binding_id(),
            command.session_id(),
            command.correlation_id(),
            command.assignment_id(),
            command.variant(),
            command.document_expires_at(),
            command.schema_version().clone(),
            command.allowlist_version(),
        );
        match TimingAnchor::verify(self, command.token(), &expected) {
            Ok(verified) => Ok(TimingAnchorVerifyOutcome::Verified {
                anchor_id: verified.anchor_id().as_bytes(),
                anchored_at: verified.anchored_at(),
                document_expires_at: verified.document_expires_at(),
                evidence_deadline: verified.evidence_deadline(),
            }),
            Err(TimingAnchorError::BindingMismatch) => Ok(TimingAnchorVerifyOutcome::Diagnostic {
                reason: TimingAnchorDiagnostic::AnchorBindingMismatch,
            }),
            Err(TimingAnchorError::ExpiredKey) => Ok(TimingAnchorVerifyOutcome::Diagnostic {
                reason: TimingAnchorDiagnostic::AnchorExpired,
            }),
            Err(TimingAnchorError::InvalidConfiguration)
            | Err(TimingAnchorError::InsufficientVerificationCoverage) => {
                Err(VerifyTimingAnchorError::Unavailable)
            }
            Err(
                TimingAnchorError::MalformedToken
                | TimingAnchorError::MalformedKeyId
                | TimingAnchorError::UnsupportedVersion
                | TimingAnchorError::UnknownKey
                | TimingAnchorError::WrongPurpose
                | TimingAnchorError::WrongAlgorithm
                | TimingAnchorError::WrongType
                | TimingAnchorError::WrongIssuer
                | TimingAnchorError::WrongAudience,
            ) => Ok(TimingAnchorVerifyOutcome::Diagnostic {
                reason: TimingAnchorDiagnostic::AnchorInvalid,
            }),
        }
    }
}

/// Bounded crypto/configuration failures without bindings, tokens, or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TimingAnchorError {
    #[error("timing-anchor configuration is invalid")]
    InvalidConfiguration,
    #[error("timing-anchor token is malformed")]
    MalformedToken,
    #[error("timing-anchor key identifier is malformed")]
    MalformedKeyId,
    #[error("timing-anchor version is unsupported")]
    UnsupportedVersion,
    #[error("timing-anchor key identifier is unknown")]
    UnknownKey,
    #[error("timing-anchor key has expired")]
    ExpiredKey,
    #[error("timing-anchor key purpose is not timing-anchor")]
    WrongPurpose,
    #[error("timing-anchor algorithm is not HS256")]
    WrongAlgorithm,
    #[error("timing-anchor type is not lewo-onboarding-time-anchor+jwt")]
    WrongType,
    #[error("timing-anchor issuer is invalid")]
    WrongIssuer,
    #[error("timing-anchor audience is invalid")]
    WrongAudience,
    #[error("timing-anchor bindings do not match")]
    BindingMismatch,
    #[error("timing-anchor key coverage is insufficient")]
    InsufficientVerificationCoverage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TimingAnchorClaims {
    iss: String,
    aud: String,
    exp: u64,
    iat: u64,
    ver: u8,
    pur: String,
    aid: String,
    aat: i64,
    did: String,
    uid: String,
    sid: String,
    cid: String,
    eid: String,
    evr: i32,
    asid: String,
    var: String,
    dexp: i64,
    dit: i64,
    edl: i64,
    sv: String,
    alv: u32,
}

impl TimingAnchorClaims {
    fn from_issue(
        request: &TimingAnchorIssueRequest,
        anchor_id: TimingAnchorId,
        anchored_at: ServerInstant,
        evidence_deadline: ServerInstant,
    ) -> Result<Self, TimingAnchorError> {
        Ok(Self {
            iss: ISSUER.to_owned(),
            aud: AUDIENCE.to_owned(),
            exp: unix_seconds(evidence_deadline)?,
            iat: unix_seconds(anchored_at)?,
            ver: TIMING_ANCHOR_ENCODING_VERSION,
            pur: TIMING_ANCHOR_PURPOSE_CLAIM.to_owned(),
            aid: anchor_id.to_canonical_uuid_text(),
            aat: anchored_at.as_unix_micros(),
            did: format_uuid(&request.document_id.as_bytes()),
            uid: request.account_binding_id.to_canonical_uuid_text(),
            sid: format_uuid(&request.session_id.as_bytes()),
            cid: format_uuid(&request.correlation_id.as_bytes()),
            eid: request.experiment_id.as_str().to_owned(),
            evr: request.experiment_version.as_i32(),
            asid: format_uuid(&request.assignment_id.as_bytes()),
            var: request.variant.as_str().to_owned(),
            dexp: request.document_expires_at.as_unix_micros(),
            dit: request.document_issued_at.as_unix_micros(),
            edl: evidence_deadline.as_unix_micros(),
            sv: request.schema_version.as_str().to_owned(),
            alv: request.allowlist_version,
        })
    }

    fn into_verified(
        self,
        key_id: TimingAnchorKeyId,
        expected: &TimingAnchorBindings,
    ) -> Result<VerifiedTimingAnchor, TimingAnchorError> {
        if self.ver != TIMING_ANCHOR_ENCODING_VERSION {
            return Err(TimingAnchorError::UnsupportedVersion);
        }
        if self.iss != ISSUER {
            return Err(TimingAnchorError::WrongIssuer);
        }
        if self.aud != AUDIENCE {
            return Err(TimingAnchorError::WrongAudience);
        }
        if self.pur != TIMING_ANCHOR_PURPOSE_CLAIM {
            return Err(TimingAnchorError::WrongPurpose);
        }
        if self.eid != LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
            || self.evr != LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
        {
            return Err(TimingAnchorError::BindingMismatch);
        }
        let variant = ExperimentAssignmentVariant::try_from_stored(&self.var)
            .map_err(|_| TimingAnchorError::BindingMismatch)?;
        let document_id = ScreenDocumentId::from_bytes(parse_uuid(&self.did)?);
        let account_binding_id = AccountBindingId::try_from_canonical_uuid_text(&self.uid)
            .map_err(|_| TimingAnchorError::MalformedToken)?;
        let session_id = OnboardingSessionId::from_bytes(parse_uuid(&self.sid)?);
        let correlation_id = CorrelationId::from_bytes(parse_uuid(&self.cid)?);
        let assignment_id = ExperimentAssignmentId::from_bytes(parse_uuid(&self.asid)?);
        let document_expires_at = ServerInstant::from_unix_micros(self.dexp);
        let schema_version =
            SchemaVersion::new(self.sv.clone()).map_err(|_| TimingAnchorError::MalformedToken)?;
        if document_id != expected.document_id
            || account_binding_id != expected.account_binding_id
            || session_id != expected.session_id
            || correlation_id != expected.correlation_id
            || assignment_id != expected.assignment_id
            || variant != expected.variant
            || document_expires_at != expected.document_expires_at
            || schema_version.as_str() != expected.schema_version.as_str()
            || self.alv != expected.allowlist_version
        {
            return Err(TimingAnchorError::BindingMismatch);
        }
        let anchored_at = ServerInstant::from_unix_micros(self.aat);
        let evidence_deadline = ServerInstant::from_unix_micros(self.edl);
        let expected_deadline = add_micros(document_expires_at, SEVEN_DAYS_MICROS)?;
        if evidence_deadline != expected_deadline
            || self.dit > self.aat
            || self.dexp <= self.dit
            || self.edl != self.dexp.saturating_add(SEVEN_DAYS_MICROS)
        {
            return Err(TimingAnchorError::MalformedToken);
        }
        let anchor_id = TimingAnchorId::from_bytes(parse_uuid(&self.aid)?);
        Ok(VerifiedTimingAnchor {
            anchor_id,
            anchored_at,
            document_expires_at,
            evidence_deadline,
            key_id,
            bindings: expected.clone(),
        })
    }
}

fn classify_exposure(
    verified: &VerifiedTimingAnchor,
    elapsed_milliseconds: u32,
    received_at: ServerInstant,
) -> ExposureTiming {
    if received_at.as_unix_micros() >= verified.evidence_deadline.as_unix_micros() {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ExpiredEvidence,
        };
    }
    let Some(elapsed_micros) = i64::from(elapsed_milliseconds).checked_mul(MICROS_PER_MILLISECOND)
    else {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ElapsedOutOfRange,
        };
    };
    let Some(candidate_micros) = verified
        .anchored_at
        .as_unix_micros()
        .checked_add(elapsed_micros)
    else {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ElapsedOutOfRange,
        };
    };
    if candidate_micros >= verified.evidence_deadline.as_unix_micros() {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ExpiredEvidence,
        };
    }
    let received = received_at.as_unix_micros();
    let Some(delta) = received.checked_sub(candidate_micros) else {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ElapsedOutOfRange,
        };
    };
    let before_document_expiry = received < verified.document_expires_at.as_unix_micros();
    if before_document_expiry && (-TWO_SECONDS_MICROS..=THIRTY_SECONDS_MICROS).contains(&delta) {
        return ExposureTiming::OnlineReceived {
            canonical_at: received_at,
        };
    }
    if candidate_micros > received.saturating_add(TWO_SECONDS_MICROS) {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::DerivedTimeInFuture,
        };
    }
    if candidate_micros < received.saturating_sub(SEVEN_DAYS_MICROS) {
        return ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::RetryWindowExceeded,
        };
    }
    ExposureTiming::OfflineAnchored {
        canonical_at: ServerInstant::from_unix_micros(candidate_micros),
    }
}

fn validate_issue_request(request: &TimingAnchorIssueRequest) -> Result<(), TimingAnchorError> {
    if request.experiment_id.as_str() != LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
        || request.experiment_version.as_i32() != LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
        || request.allowlist_version == 0
        || request.schema_version.as_str().is_empty()
        || request.schema_version.as_str().chars().count() > MAXIMUM_SCHEMA_VERSION_CHARS
    {
        return Err(TimingAnchorError::InvalidConfiguration);
    }
    let lifetime = request
        .document_expires_at
        .as_unix_micros()
        .checked_sub(request.document_issued_at.as_unix_micros())
        .ok_or(TimingAnchorError::InvalidConfiguration)?;
    if lifetime <= 0 || lifetime > MAXIMUM_DOCUMENT_LIFETIME_MICROS {
        return Err(TimingAnchorError::InvalidConfiguration);
    }
    Ok(())
}

fn encode_compact(
    header: &Header,
    claims: &TimingAnchorClaims,
    key: &EncodingKey,
) -> Result<String, TimingAnchorError> {
    jsonwebtoken::encode(header, claims, key).map_err(|_| TimingAnchorError::InvalidConfiguration)
}

fn require_timing_anchor_purpose(
    material: &TimingAnchorKeyMaterial,
) -> Result<(), TimingAnchorError> {
    if material.purpose().as_str() != TIMING_ANCHOR_PURPOSE {
        return Err(TimingAnchorError::WrongPurpose);
    }
    Ok(())
}

fn validate_material(
    purpose: &TimingAnchorKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<(), TimingAnchorError> {
    if purpose.as_str().is_empty()
        || encoding_version != TIMING_ANCHOR_ENCODING_VERSION
        || !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len())
    {
        return Err(TimingAnchorError::InvalidConfiguration);
    }
    Ok(())
}

fn derive_key_id(
    purpose: &TimingAnchorKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<TimingAnchorKeyId, TimingAnchorError> {
    let purpose_bytes = purpose.as_str().as_bytes();
    let purpose_len =
        u16::try_from(purpose_bytes.len()).map_err(|_| TimingAnchorError::InvalidConfiguration)?;
    let mut hasher = Sha256::new();
    hasher.update(KEY_ID_DOMAIN_SEPARATOR);
    hasher.update(purpose_len.to_be_bytes());
    hasher.update(purpose_bytes);
    hasher.update([encoding_version]);
    hasher.update(secret);
    let encoded = URL_SAFE_NO_PAD.encode(hasher.finalize());
    TimingAnchorKeyId::from_derived(encoded)
}

impl TimingAnchorKeyId {
    fn from_derived(encoded: String) -> Result<Self, TimingAnchorError> {
        if !is_canonical_key_id_grammar(&encoded) {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded.as_bytes())
            .map_err(|_| TimingAnchorError::InvalidConfiguration)?;
        if decoded.len() != TIMING_ANCHOR_DIGEST_BYTES {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
        if reencoded.as_bytes() != encoded.as_bytes() {
            return Err(TimingAnchorError::InvalidConfiguration);
        }
        Ok(Self(encoded.into_boxed_str()))
    }
}

fn parse_persisted_key_id(value: String) -> Result<TimingAnchorKeyId, TimingAnchorError> {
    if !is_canonical_key_id_grammar(&value) {
        return Err(TimingAnchorError::MalformedKeyId);
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .map_err(|_| TimingAnchorError::MalformedKeyId)?;
    if decoded.len() != TIMING_ANCHOR_DIGEST_BYTES {
        return Err(TimingAnchorError::MalformedKeyId);
    }
    let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
    if reencoded.as_bytes() != value.as_bytes() {
        return Err(TimingAnchorError::MalformedKeyId);
    }
    Ok(TimingAnchorKeyId(value.into_boxed_str()))
}

fn is_canonical_key_id_grammar(value: &str) -> bool {
    value.len() == TIMING_ANCHOR_KEY_ID_CHARS
        && value
            .bytes()
            .all(|byte| matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

fn format_uuid(bytes: &[u8; 16]) -> String {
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

fn parse_uuid(value: &str) -> Result<[u8; 16], TimingAnchorError> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || bytes[8] != b'-'
        || bytes[13] != b'-'
        || bytes[18] != b'-'
        || bytes[23] != b'-'
    {
        return Err(TimingAnchorError::MalformedToken);
    }
    let mut decoded = [0_u8; 16];
    let mut high = None;
    let mut output = 0_usize;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            continue;
        }
        let nibble = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => return Err(TimingAnchorError::MalformedToken),
        };
        if let Some(first) = high.take() {
            decoded[output] = (first << 4) | nibble;
            output += 1;
        } else {
            high = Some(nibble);
        }
    }
    if output != decoded.len() || high.is_some() {
        return Err(TimingAnchorError::MalformedToken);
    }
    Ok(decoded)
}

fn unix_seconds(instant: ServerInstant) -> Result<u64, TimingAnchorError> {
    u64::try_from(instant.as_unix_micros().div_euclid(MICROS_PER_SECOND))
        .map_err(|_| TimingAnchorError::InvalidConfiguration)
}

fn add_micros(instant: ServerInstant, delta: i64) -> Result<ServerInstant, TimingAnchorError> {
    instant
        .as_unix_micros()
        .checked_add(delta)
        .map(ServerInstant::from_unix_micros)
        .ok_or(TimingAnchorError::InvalidConfiguration)
}

fn ensure_nine_day_verification_horizon(
    sign_until: ServerInstant,
    verify_until: ServerInstant,
) -> Result<(), TimingAnchorError> {
    let required = add_micros(sign_until, NINE_DAY_VERIFICATION_HORIZON_MICROS)?;
    if verify_until.as_unix_micros() < required.as_unix_micros() {
        return Err(TimingAnchorError::InvalidConfiguration);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const NOW_MICROS: i64 = 1_700_000_000_000_000;

    struct ControllableClock {
        now: Mutex<ServerInstant>,
    }

    impl ControllableClock {
        fn new(unix_micros: i64) -> Self {
            Self {
                now: Mutex::new(ServerInstant::from_unix_micros(unix_micros)),
            }
        }

        fn set(&self, unix_micros: i64) {
            *self.now.lock().expect("clock lock") = ServerInstant::from_unix_micros(unix_micros);
        }
    }

    impl ServerClock for ControllableClock {
        fn now(&self) -> ServerInstant {
            *self.now.lock().expect("clock lock")
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("binding")
    }

    fn secret(seed: u8) -> Vec<u8> {
        let mut bytes = vec![seed; 32];
        bytes[0] = 0x7e;
        bytes
    }

    fn material(seed: u8) -> TimingAnchorKeyMaterial {
        TimingAnchorKeyMaterial::new(
            TimingAnchorKeyPurpose::timing_anchor(),
            TIMING_ANCHOR_ENCODING_VERSION,
            secret(seed),
        )
        .expect("material")
    }

    fn active_key(seed: u8) -> ActiveTimingAnchorKey {
        ActiveTimingAnchorKey::new(
            material(seed),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        )
        .expect("active")
    }

    fn retained_key(seed: u8, sign_until: i64, verify_until: i64) -> RetainedTimingAnchorKey {
        RetainedTimingAnchorKey::new(
            material(seed),
            ServerInstant::from_unix_micros(sign_until),
            ServerInstant::from_unix_micros(verify_until),
        )
        .expect("retained")
    }

    fn service(
        active: ActiveTimingAnchorKey,
        retained: Vec<RetainedTimingAnchorKey>,
        clock: Arc<ControllableClock>,
    ) -> TimingAnchor {
        TimingAnchor::new(
            TimingAnchorKeyRing::new(active, retained).expect("ring"),
            clock,
        )
    }

    fn schema() -> SchemaVersion {
        SchemaVersion::new("1").expect("schema")
    }

    fn issue_request() -> TimingAnchorIssueRequest {
        TimingAnchorIssueRequest::new(
            ScreenDocumentId::from_bytes(uuid_bytes(0x11)),
            binding(0x21),
            OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
            CorrelationId::from_bytes(uuid_bytes(0x41)),
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
            ExperimentAssignmentVariant::Compact,
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            ServerInstant::from_unix_micros(NOW_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
            schema(),
            1,
        )
    }

    fn canonical_unknown_key_id() -> String {
        URL_SAFE_NO_PAD.encode([0xab_u8; 32])
    }

    fn unsigned_claims(token: &str) -> TimingAnchorClaims {
        let payload = token.split('.').nth(1).expect("payload");
        let json = URL_SAFE_NO_PAD
            .decode(payload.as_bytes())
            .expect("payload b64");
        serde_json::from_slice(&json).expect("claims")
    }

    #[test]
    fn timing_anchor_issues_hs256_with_required_type_issuer_audience_and_kid() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let issued = service(active_key(0x11), Vec::new(), clock)
            .issue(&issue_request())
            .expect("issue");
        assert!(issued.token().len() <= MAXIMUM_TOKEN_BYTES);
        let header = decode_header(issued.token()).expect("header");
        assert_eq!(header.alg, Algorithm::HS256);
        assert_eq!(header.typ.as_deref(), Some(TOKEN_TYP));
        assert_eq!(header.kid.as_deref(), Some(issued.key_id().as_str()));
        assert_eq!(
            issued.expires_at().as_unix_micros(),
            NOW_MICROS + 8 * DAY_MICROS
        );
    }

    #[test]
    fn timing_anchor_verify_round_trip_assigned_compact() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x12), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        digest
            .verify(issued.token(), &request.bindings())
            .expect("verify");
    }

    #[test]
    fn timing_anchor_retained_key_verifies_after_rotation() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let predecessor = active_key(0x13);
        let original_verify_until = predecessor.verify_until();
        let old = service(predecessor.clone(), Vec::new(), clock.clone());
        let request = issue_request();
        let issued = old.issue(&request).expect("issue");
        let rotated_ring = TimingAnchorKeyRing::new(predecessor, Vec::new())
            .expect("ring")
            .rotate(active_key(0x14))
            .expect("rotate");
        assert_eq!(
            rotated_ring.retained()[0].verify_until(),
            original_verify_until
        );
        let rotated = TimingAnchor::new(rotated_ring, clock);
        rotated
            .verify(issued.token(), &request.bindings())
            .expect("retained verify");
        let new_issued = rotated.issue(&request).expect("new issue");
        assert_ne!(new_issued.key_id().as_str(), issued.key_id().as_str());
    }

    #[test]
    fn timing_anchor_expired_retained_key_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let predecessor = active_key(0x15);
        let boundary = predecessor.verify_until().as_unix_micros();
        let old = service(predecessor.clone(), Vec::new(), clock.clone());
        let request = issue_request();
        let issued = old.issue(&request).expect("issue");
        let rotated = TimingAnchor::new(
            TimingAnchorKeyRing::new(predecessor, Vec::new())
                .expect("ring")
                .rotate(active_key(0x16))
                .expect("rotate"),
            clock.clone(),
        );
        clock.set(boundary - 1);
        rotated
            .verify(issued.token(), &request.bindings())
            .expect("before boundary");
        clock.set(boundary);
        assert_eq!(
            rotated.verify(issued.token(), &request.bindings()),
            Err(TimingAnchorError::ExpiredKey)
        );
    }

    #[test]
    fn timing_anchor_premature_retained_horizon_is_rejected() {
        let predecessor = active_key(0x30);
        let sign_until = predecessor.sign_until();
        assert_eq!(
            RetainedTimingAnchorKey::new(
                material(0x30),
                sign_until,
                ServerInstant::from_unix_micros(NOW_MICROS),
            ),
            Err(TimingAnchorError::InvalidConfiguration)
        );
        assert_eq!(
            RetainedTimingAnchorKey::new(
                material(0x30),
                sign_until,
                ServerInstant::from_unix_micros(NOW_MICROS + 8 * DAY_MICROS),
            ),
            Err(TimingAnchorError::InvalidConfiguration)
        );
        let just_short =
            add_micros(sign_until, NINE_DAY_VERIFICATION_HORIZON_MICROS - 1).expect("horizon");
        assert_eq!(
            RetainedTimingAnchorKey::new(material(0x30), sign_until, just_short),
            Err(TimingAnchorError::InvalidConfiguration)
        );
    }

    #[test]
    fn timing_anchor_retained_key_accepts_exact_nine_day_horizon() {
        let predecessor = active_key(0x32);
        let sign_until = predecessor.sign_until();
        let exact = add_micros(sign_until, NINE_DAY_VERIFICATION_HORIZON_MICROS).expect("horizon");
        let retained = retained_key(0x32, sign_until.as_unix_micros(), exact.as_unix_micros());
        assert_eq!(retained.verify_until(), exact);
        assert_eq!(retained.sign_until(), sign_until);
        TimingAnchorKeyRing::new(active_key(0x33), vec![retained]).expect("ring");
    }

    #[test]
    fn timing_anchor_active_key_must_cover_nine_day_issuance_horizon() {
        assert_eq!(
            ActiveTimingAnchorKey::new(
                material(0x34),
                ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
                ServerInstant::from_unix_micros(
                    NOW_MICROS + 30 * DAY_MICROS + NINE_DAY_VERIFICATION_HORIZON_MICROS - 1
                ),
            ),
            Err(TimingAnchorError::InvalidConfiguration)
        );
    }

    #[test]
    fn timing_anchor_wrong_purpose_material_is_rejected() {
        let other = TimingAnchorKeyPurpose::new("profile-operation-digest".to_owned()).unwrap();
        let material =
            TimingAnchorKeyMaterial::new(other, TIMING_ANCHOR_ENCODING_VERSION, secret(0x17))
                .unwrap();
        assert_eq!(
            ActiveTimingAnchorKey::new(
                material,
                ServerInstant::from_unix_micros(NOW_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS),
            ),
            Err(TimingAnchorError::WrongPurpose)
        );
    }

    #[test]
    fn timing_anchor_wrong_purpose_claim_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x18), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let header = decode_header(issued.token()).expect("header");
        let mut claims = unsigned_claims(issued.token());
        claims.pur = "profile-operation-digest".to_owned();
        let key = EncodingKey::from_secret(&secret(0x18)).expect("fixture key");
        let forged = jsonwebtoken::encode(&header, &claims, &key).expect("forge");
        assert_eq!(
            digest.verify(&forged, &request.bindings()),
            Err(TimingAnchorError::WrongPurpose)
        );
    }

    #[test]
    fn timing_anchor_unknown_key_id_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x19), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let mut header = decode_header(issued.token()).expect("header");
        header.kid = Some(canonical_unknown_key_id());
        let claims = unsigned_claims(issued.token());
        let key = EncodingKey::from_secret(&secret(0x19)).expect("fixture key");
        let forged = jsonwebtoken::encode(&header, &claims, &key).expect("forge");
        assert_eq!(
            digest.verify(&forged, &request.bindings()),
            Err(TimingAnchorError::UnknownKey)
        );
    }

    #[test]
    fn timing_anchor_binding_mismatch_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1a), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let mut bindings = request.bindings();
        bindings.document_id = ScreenDocumentId::from_bytes(uuid_bytes(0x99));
        assert_eq!(
            digest.verify(issued.token(), &bindings),
            Err(TimingAnchorError::BindingMismatch)
        );
    }

    #[test]
    fn timing_anchor_user_variant_session_and_expiry_bindings_participate() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1b), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let mut user = request.bindings();
        user.account_binding_id = binding(0x22);
        assert_eq!(
            digest.verify(issued.token(), &user),
            Err(TimingAnchorError::BindingMismatch)
        );
        let mut variant = request.bindings();
        variant.variant = ExperimentAssignmentVariant::Guided;
        assert_eq!(
            digest.verify(issued.token(), &variant),
            Err(TimingAnchorError::BindingMismatch)
        );
        let mut expiry = request.bindings();
        expiry.document_expires_at = ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS - 1);
        assert_eq!(
            digest.verify(issued.token(), &expiry),
            Err(TimingAnchorError::BindingMismatch)
        );
    }

    #[test]
    fn timing_anchor_wrong_type_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1c), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let mut header = decode_header(issued.token()).expect("header");
        header.typ = Some("JWT".to_owned());
        let claims = unsigned_claims(issued.token());
        let key = EncodingKey::from_secret(&secret(0x1c)).expect("fixture key");
        let forged = jsonwebtoken::encode(&header, &claims, &key).expect("forge");
        assert_eq!(
            digest.verify(&forged, &request.bindings()),
            Err(TimingAnchorError::WrongType)
        );
    }

    #[test]
    fn timing_anchor_non_hs256_algorithm_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1d), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let mut parts = issued.token().split('.');
        let _header = parts.next().expect("header");
        let payload = parts.next().expect("payload");
        let signature = parts.next().expect("signature");
        let rs256_header = URL_SAFE_NO_PAD
            .encode(br#"{"alg":"RS256","typ":"lewo-onboarding-time-anchor+jwt","kid":"x"}"#);
        let forged_rs256 = format!("{rs256_header}.{payload}.{signature}");
        assert_eq!(
            digest.verify(&forged_rs256, &request.bindings()),
            Err(TimingAnchorError::WrongAlgorithm)
        );
        let none_header = URL_SAFE_NO_PAD
            .encode(br#"{"alg":"none","typ":"lewo-onboarding-time-anchor+jwt","kid":"x"}"#);
        let forged_none = format!("{none_header}.{payload}.");
        assert_eq!(
            digest.verify(&forged_none, &request.bindings()),
            Err(TimingAnchorError::MalformedToken)
        );
    }

    #[test]
    fn timing_anchor_online_received_uses_received_at() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1e), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let received = ServerInstant::from_unix_micros(NOW_MICROS + 1_500_000);
        let classified = digest
            .verify_and_classify(issued.token(), &request.bindings(), 0, received)
            .expect("classify");
        assert_eq!(
            classified,
            ExposureTiming::OnlineReceived {
                canonical_at: received
            }
        );
    }

    #[test]
    fn timing_anchor_offline_anchored_uses_candidate() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1f), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let elapsed_ms = 60_000_u32;
        let received = ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS + MICROS_PER_SECOND);
        let classified = digest
            .verify_and_classify(issued.token(), &request.bindings(), elapsed_ms, received)
            .expect("classify");
        assert_eq!(
            classified,
            ExposureTiming::OfflineAnchored {
                canonical_at: ServerInstant::from_unix_micros(NOW_MICROS + 60_000 * 1_000)
            }
        );
    }

    #[test]
    fn timing_anchor_future_candidate_is_diagnostic() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x20), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let received = ServerInstant::from_unix_micros(NOW_MICROS);
        let classified = digest
            .verify_and_classify(issued.token(), &request.bindings(), 5_000, received)
            .expect("classify");
        assert_eq!(
            classified,
            ExposureTiming::Diagnostic {
                reason: TimingDiagnosticReason::DerivedTimeInFuture
            }
        );
    }

    #[test]
    fn timing_anchor_retry_window_exceeded_is_diagnostic() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x21), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let received = ServerInstant::from_unix_micros(NOW_MICROS + 8 * DAY_MICROS - 1);
        let classified = digest
            .verify_and_classify(issued.token(), &request.bindings(), 0, received)
            .expect("classify");
        assert_eq!(
            classified,
            ExposureTiming::Diagnostic {
                reason: TimingDiagnosticReason::RetryWindowExceeded
            }
        );
    }

    #[test]
    fn timing_anchor_expired_evidence_is_diagnostic() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x22), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let received = ServerInstant::from_unix_micros(NOW_MICROS + 8 * DAY_MICROS);
        let classified = digest
            .verify_and_classify(issued.token(), &request.bindings(), 0, received)
            .expect("classify");
        assert_eq!(
            classified,
            ExposureTiming::Diagnostic {
                reason: TimingDiagnosticReason::ExpiredEvidence
            }
        );
    }

    #[test]
    fn timing_anchor_debug_redacts_token_secret_and_user_binding() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x23), Vec::new(), clock);
        let request = issue_request();
        let issued = digest.issue(&request).expect("issue");
        let rendered = format!("{digest:?} {request:?} {issued:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(issued.token()));
        assert!(!rendered.contains(&request.account_binding_id.to_canonical_uuid_text()));
        assert!(!rendered.to_ascii_lowercase().contains("7e232323"));
    }

    #[test]
    fn timing_anchor_same_key_id_with_different_secret_is_rejected() {
        let original = material(0x24);
        assert_eq!(
            TimingAnchorKeyMaterial::from_expected_key_id(
                original.key_id().clone(),
                TimingAnchorKeyPurpose::timing_anchor(),
                TIMING_ANCHOR_ENCODING_VERSION,
                secret(0x25),
            ),
            Err(TimingAnchorError::InvalidConfiguration)
        );
    }
}
