//! Onboarding event digest (FR-EXP-010/011, ADR-0002).
//!
//! # Canonical version-1 byte layout
//!
//! ```text
//! "lewo.onboarding.event-digest\0"     fixed domain separator
//! 0x01                                   digest-format version (u8)
//! event_type                             u16 BE length + TypeSpec token UTF-8
//! schema_version                         u16 BE length + UTF-8
//! occurred_at                            i64 big-endian unix microseconds
//! onboarding_session_id                  16 raw UUID bytes
//! platform                               u16 BE length + TypeSpec token UTF-8
//! application_version                    u16 BE length + UTF-8
//! document_id                            16 raw UUID bytes
//! correlation_id                        16 raw UUID bytes
//! operation_id_marker                    u8: 0x00 = None, 0x01 = Some
//! [optional] operation_id                16 raw UUID bytes
//! experiment_marker                     u8: 0x00 = None, 0x01 = Some
//! [optional] experiment_id               u16 BE length + UTF-8
//! [optional] experiment_version           i32 big-endian
//! [optional] assignment_id              16 raw UUID bytes
//! [optional] variant                     u16 BE length + TypeSpec token UTF-8
//! body                                   closed, type-specific length-prefixed fields
//! ```
//!
//! The stored digest is HMAC-SHA-256 (exactly 32 bytes) under a purpose-separated
//! key. Encoding uses fixed-width big-endian integers, raw UUID bytes, and
//! length-prefixed UTF-8 tokens — no JSON, Serde, locale-sensitive operations, or
//! Unicode normalization.
//!
//! # Excluded from the digest
//!
//! `eventId` (idempotency key, not payload identity), `ProductUserId`,
//! `AccountBindingId`, `receivedAt`, bearer tokens, Firebase issuer/subject,
//! timing-anchor JWS bytes, ingestion result, diagnostic reason,
//! `canonicalExposureAt`, audit metadata, and HTTP headers.
//!
//! # Key model
//!
//! Exactly one active signing key and zero or more retained verify-only keys.
//! Retained keys never create digests. Key IDs bind purpose, encoding version, and
//! secret bytes. Verification uses the HMAC library constant-time `verify_slice`
//! API. Active and retained keys MUST remain verifiable for the 90-day
//! exact-deduplication period after they could last create a digest.
//!
//! Boundary semantics (server-controlled clocks):
//!
//! ```text
//! now < verify_until  => verification may be allowed
//! now >= verify_until => expired key, fail closed
//! required_verification_until > now => event still within the dedup horizon
//! required_verification_until <= now => fail closed (dedup period elapsed)
//! ```

// T158 persists create/verify artifacts; T161 classifies retries through detect_retry.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "event-ingestion repository and service consume create/verify/detect_retry"
    )
)]

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest as _, Sha256};
use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use crate::application::ClientPlatform;
use crate::application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use crate::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId, SemanticId,
};

use super::timing_anchor::TimingAnchorId;

type HmacSha256 = Hmac<Sha256>;

const DOMAIN_SEPARATOR: &[u8] = b"lewo.onboarding.event-digest\0";
const KEY_ID_DOMAIN_SEPARATOR: &[u8] = b"lewo.onboarding.event-digest-key-id\0";
const EVENT_DIGEST_PURPOSE: &str = "event-digest";
pub const EVENT_DIGEST_ENCODING_VERSION: u8 = 1;
pub const EVENT_DIGEST_BYTES: usize = 32;
/// Canonical base64url-no-pad length of a SHA-256 fingerprint (32 bytes → 43 chars).
pub const EVENT_DIGEST_KEY_ID_CHARS: usize = 43;
/// Persisted `hash_rule_version` for version-1 event digests.
pub const EVENT_DIGEST_HASH_RULE_VERSION: &str = "v1";
const MINIMUM_HMAC_KEY_BYTES: usize = 32;
const MAXIMUM_HMAC_KEY_BYTES: usize = 64;
const MAXIMUM_PURPOSE_CHARS: usize = 64;
const MAXIMUM_RETAINED_KEYS: usize = 31;
const MAXIMUM_APPLICATION_VERSION_CHARS: usize = 64;
const MAXIMUM_VALIDATION_ISSUES: usize = 16;
const MICROS_PER_SECOND: i64 = 1_000_000;
const DAY_MICROS: i64 = 86_400 * MICROS_PER_SECOND;
/// ADR-0002: event-digest keys remain verifiable for the 90-day exact-dedup period.
pub const EVENT_DEDUPLICATION_PERIOD_MICROS: i64 = 90 * DAY_MICROS;
const OPTIONAL_ABSENT: u8 = 0x00;
const OPTIONAL_PRESENT: u8 = 0x01;

/// Bounded purpose tag cryptographically bound into a key identifier.
#[derive(Clone, PartialEq, Eq)]
pub struct EventDigestKeyPurpose(Box<str>);

impl EventDigestKeyPurpose {
    pub fn new(value: String) -> Result<Self, EventDigestError> {
        if value.is_empty()
            || value.chars().count() > MAXIMUM_PURPOSE_CHARS
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(EventDigestError::InvalidConfiguration);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn event_digest() -> Self {
        Self(EVENT_DIGEST_PURPOSE.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for EventDigestKeyPurpose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EventDigestKeyPurpose")
            .field(&self.as_str())
            .finish()
    }
}

/// Stable, bounded key identifier persisted with each digest.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct EventDigestKeyId(Box<str>);

impl EventDigestKeyId {
    /// Parse a persisted key ID. Accepts only the canonical SHA-256 fingerprint form.
    pub fn new(value: String) -> Result<Self, EventDigestError> {
        parse_persisted_key_id(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for EventDigestKeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EventDigestKeyId")
            .field(&self.as_str())
            .finish()
    }
}

/// Purpose-tagged secret key material. Debug output never contains key bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct EventDigestKeyMaterial {
    key_id: EventDigestKeyId,
    purpose: EventDigestKeyPurpose,
    encoding_version: u8,
    secret: Box<[u8]>,
}

impl EventDigestKeyMaterial {
    /// Construct material and derive its full SHA-256 key fingerprint.
    pub fn new(
        purpose: EventDigestKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, EventDigestError> {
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
    ///
    /// Reusing an old key ID with different bytes is rejected as invalid configuration.
    pub fn from_expected_key_id(
        expected_key_id: EventDigestKeyId,
        purpose: EventDigestKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, EventDigestError> {
        validate_material(&purpose, encoding_version, &secret)?;
        let derived_key_id = derive_key_id(&purpose, encoding_version, &secret)?;
        if expected_key_id != derived_key_id {
            return Err(EventDigestError::InvalidConfiguration);
        }
        Ok(Self {
            key_id: derived_key_id,
            purpose,
            encoding_version,
            secret: secret.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &EventDigestKeyId {
        &self.key_id
    }

    #[must_use]
    pub fn purpose(&self) -> &EventDigestKeyPurpose {
        &self.purpose
    }

    #[must_use]
    pub const fn encoding_version(&self) -> u8 {
        self.encoding_version
    }
}

impl fmt::Debug for EventDigestKeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventDigestKeyMaterial")
            .field("key_id", &self.key_id)
            .field("purpose", &self.purpose)
            .field("encoding_version", &self.encoding_version)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// The only key permitted to create new event digests.
#[derive(Clone, PartialEq, Eq)]
pub struct ActiveEventDigestKey {
    material: EventDigestKeyMaterial,
    sign_from: ServerInstant,
    sign_until: ServerInstant,
    verify_until: ServerInstant,
}

impl ActiveEventDigestKey {
    pub fn new(
        material: EventDigestKeyMaterial,
        sign_from: ServerInstant,
        sign_until: ServerInstant,
        verify_until: ServerInstant,
    ) -> Result<Self, EventDigestError> {
        require_event_digest_purpose(&material)?;
        if sign_from.as_unix_micros() >= sign_until.as_unix_micros() {
            return Err(EventDigestError::InvalidConfiguration);
        }
        ensure_deduplication_verification_horizon(sign_until, verify_until)?;
        Ok(Self {
            material,
            sign_from,
            sign_until,
            verify_until,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &EventDigestKeyId {
        self.material.key_id()
    }

    #[must_use]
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

impl fmt::Debug for ActiveEventDigestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveEventDigestKey")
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
/// `sign_until` is the last instant this key was allowed to create digests.
/// `verify_until` MUST cover that issuance window plus the 90-day dedup horizon.
#[derive(Clone, PartialEq, Eq)]
pub struct RetainedEventDigestKey {
    material: EventDigestKeyMaterial,
    sign_until: ServerInstant,
    verify_until: ServerInstant,
}

impl RetainedEventDigestKey {
    pub fn new(
        material: EventDigestKeyMaterial,
        sign_until: ServerInstant,
        verify_until: ServerInstant,
    ) -> Result<Self, EventDigestError> {
        require_event_digest_purpose(&material)?;
        ensure_deduplication_verification_horizon(sign_until, verify_until)?;
        Ok(Self {
            material,
            sign_until,
            verify_until,
        })
    }

    /// Retain a previous active key without truncating its verification horizon.
    pub fn from_active(active: ActiveEventDigestKey) -> Result<Self, EventDigestError> {
        Self::new(active.material, active.sign_until, active.verify_until)
    }

    #[must_use]
    pub fn key_id(&self) -> &EventDigestKeyId {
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

impl fmt::Debug for RetainedEventDigestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetainedEventDigestKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.material.encoding_version())
            .field("sign_until", &self.sign_until)
            .field("verify_until", &self.verify_until)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Validated active/retained key family for event digests.
#[derive(Clone, PartialEq, Eq)]
pub struct EventDigestKeyRing {
    active: ActiveEventDigestKey,
    retained: Vec<RetainedEventDigestKey>,
}

impl EventDigestKeyRing {
    pub fn new(
        active: ActiveEventDigestKey,
        retained: Vec<RetainedEventDigestKey>,
    ) -> Result<Self, EventDigestError> {
        if retained.len() > MAXIMUM_RETAINED_KEYS {
            return Err(EventDigestError::InvalidConfiguration);
        }
        if retained.iter().any(|key| key.key_id() == active.key_id()) {
            return Err(EventDigestError::InvalidConfiguration);
        }
        for (index, key) in retained.iter().enumerate() {
            if retained[..index]
                .iter()
                .any(|other| other.key_id() == key.key_id())
            {
                return Err(EventDigestError::InvalidConfiguration);
            }
        }
        Ok(Self { active, retained })
    }

    /// Replace the active key, retaining the predecessor with its existing `verify_until`.
    pub fn rotate(self, new_active: ActiveEventDigestKey) -> Result<Self, EventDigestError> {
        let predecessor = RetainedEventDigestKey::from_active(self.active)?;
        let mut retained = self.retained;
        retained.insert(0, predecessor);
        Self::new(new_active, retained)
    }

    #[must_use]
    pub fn active(&self) -> &ActiveEventDigestKey {
        &self.active
    }

    #[must_use]
    pub fn retained(&self) -> &[RetainedEventDigestKey] {
        &self.retained
    }
}

impl fmt::Debug for EventDigestKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventDigestKeyRing")
            .field("active_key_id", self.active.key_id())
            .field("retained_key_count", &self.retained.len())
            .field("key_material", &"REDACTED")
            .finish()
    }
}

/// Shared v1 envelope fields required on every client event (FR-EXP-010).
#[derive(Clone, PartialEq, Eq)]
pub struct CanonicalEventEnvelope {
    schema_version: SchemaVersion,
    occurred_at: ServerInstant,
    session_id: OnboardingSessionId,
    platform: ClientPlatform,
    application_version: Box<str>,
    document_id: ScreenDocumentId,
    correlation_id: CorrelationId,
}

impl CanonicalEventEnvelope {
    pub fn new(
        schema_version: SchemaVersion,
        occurred_at: ServerInstant,
        session_id: OnboardingSessionId,
        platform: ClientPlatform,
        application_version: impl Into<String>,
        document_id: ScreenDocumentId,
        correlation_id: CorrelationId,
    ) -> Result<Self, EventDigestError> {
        let application_version = application_version.into();
        if application_version.is_empty()
            || application_version.chars().count() > MAXIMUM_APPLICATION_VERSION_CHARS
            || application_version
                .bytes()
                .any(|byte| byte.is_ascii_control())
        {
            return Err(EventDigestError::InvalidConfiguration);
        }
        Ok(Self {
            schema_version,
            occurred_at,
            session_id,
            platform,
            application_version: application_version.into_boxed_str(),
            document_id,
            correlation_id,
        })
    }

    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub const fn session_id(&self) -> OnboardingSessionId {
        self.session_id
    }

    #[must_use]
    pub const fn platform(&self) -> ClientPlatform {
        self.platform
    }

    #[must_use]
    pub fn application_version(&self) -> &str {
        &self.application_version
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }
}

impl fmt::Debug for CanonicalEventEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanonicalEventEnvelope")
            .field("schema_version", &self.schema_version)
            .field("occurred_at", &self.occurred_at)
            .field("session_id", &"REDACTED")
            .field("platform", &self.platform)
            .field("application_version", &self.application_version)
            .field("document_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .finish()
    }
}

/// Optional assignment/experiment bindings required on applicable event variants.
#[derive(Clone, PartialEq, Eq)]
pub struct CanonicalExperimentContext {
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
}

impl CanonicalExperimentContext {
    #[must_use]
    pub const fn new(
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
    ) -> Self {
        Self {
            assignment_id,
            variant,
        }
    }

    #[must_use]
    pub const fn assignment_id(&self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub const fn variant(&self) -> ExperimentAssignmentVariant {
        self.variant
    }
}

impl fmt::Debug for CanonicalExperimentContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanonicalExperimentContext")
            .field("experiment_id", &LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
            .field(
                "experiment_version",
                &LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            )
            .field("assignment_id", &"REDACTED")
            .field("variant", &self.variant)
            .finish()
    }
}

/// Accepted-first LanguageSet identity bound into completion events.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageSetId([u8; 16]);

impl LanguageSetId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for LanguageSetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LanguageSetId([REDACTED])")
    }
}

/// Closed TypeSpec `eventType` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventType {
    OnboardingStarted,
    ExperimentVariantRendered,
    ValidationError,
    OnboardingCompleted,
    OnboardingExited,
    SafeFallbackRendered,
    SynchronizationFailed,
}

impl EventType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnboardingStarted => "onboarding_started",
            Self::ExperimentVariantRendered => "experiment_variant_rendered",
            Self::ValidationError => "validation_error",
            Self::OnboardingCompleted => "onboarding_completed",
            Self::OnboardingExited => "onboarding_exited",
            Self::SafeFallbackRendered => "safe_fallback_rendered",
            Self::SynchronizationFailed => "synchronization_failed",
        }
    }
}

/// Closed TypeSpec `preventedAction` for validation-error events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationPreventedAction {
    Advance,
    Save,
}

impl ValidationPreventedAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Advance => "advance",
            Self::Save => "save",
        }
    }
}

/// Closed TypeSpec `ProfileValidationIssueCode` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValidationIssueCode {
    NativeLanguageRequired,
    LearningLanguageRequired,
    NativeLanguageIsTarget,
    TargetLanguageRequired,
    TargetLanguageLimitExceeded,
    DuplicateTargetLanguage,
    UnsupportedLanguage,
    WritingSystemRequired,
}

impl ValidationIssueCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeLanguageRequired => "native_language_required",
            Self::LearningLanguageRequired => "learning_language_required",
            Self::NativeLanguageIsTarget => "native_language_is_target",
            Self::TargetLanguageRequired => "target_language_required",
            Self::TargetLanguageLimitExceeded => "target_language_limit_exceeded",
            Self::DuplicateTargetLanguage => "duplicate_target_language",
            Self::UnsupportedLanguage => "unsupported_language",
            Self::WritingSystemRequired => "writing_system_required",
        }
    }
}

/// Closed TypeSpec `OnboardingExitReason` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::enum_variant_names,
    reason = "TypeSpec tokens all begin with user_"
)]
pub enum OnboardingExitReason {
    UserSelectedExit,
    UserClosedOnboarding,
    UserNavigatedAway,
}

impl OnboardingExitReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserSelectedExit => "user_selected_exit",
            Self::UserClosedOnboarding => "user_closed_onboarding",
            Self::UserNavigatedAway => "user_navigated_away",
        }
    }
}

/// Closed TypeSpec `SafeFallbackReason` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeFallbackReason {
    UnsupportedRequiredComponent,
    UnsupportedRequiredAction,
    DocumentIncompatible,
    DocumentExpired,
    CachedDocumentInvalid,
}

impl SafeFallbackReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedRequiredComponent => "unsupported_required_component",
            Self::UnsupportedRequiredAction => "unsupported_required_action",
            Self::DocumentIncompatible => "document_incompatible",
            Self::DocumentExpired => "document_expired",
            Self::CachedDocumentInvalid => "cached_document_invalid",
        }
    }
}

/// Closed TypeSpec `SynchronizationFailureCode` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynchronizationFailureCode {
    AuthenticationRequired,
    TokenExpired,
    InvalidToken,
    IdentityNotMappable,
    ConsentRequired,
    AccountDisabled,
    AccountDeleted,
    AccountAccessUnavailable,
    EligibilityUnavailable,
    ResourceNotFound,
    LanguageSetVersionConflict,
    OperationIdentifierReused,
    OperationExpired,
    InputLimitExceeded,
    NativeLanguageRequired,
    LearningLanguageRequired,
    NativeLanguageIsTarget,
    TargetLanguageRequired,
    TargetLanguageLimitExceeded,
    DuplicateTargetLanguage,
    UnsupportedLanguage,
    WritingSystemRequired,
    RateLimitExceeded,
    AuthenticationUnavailable,
}

impl SynchronizationFailureCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthenticationRequired => "authentication_required",
            Self::TokenExpired => "token_expired",
            Self::InvalidToken => "invalid_token",
            Self::IdentityNotMappable => "identity_not_mappable",
            Self::ConsentRequired => "consent_required",
            Self::AccountDisabled => "account_disabled",
            Self::AccountDeleted => "account_deleted",
            Self::AccountAccessUnavailable => "account_access_unavailable",
            Self::EligibilityUnavailable => "eligibility_unavailable",
            Self::ResourceNotFound => "resource_not_found",
            Self::LanguageSetVersionConflict => "language_set_version_conflict",
            Self::OperationIdentifierReused => "operation_identifier_reused",
            Self::OperationExpired => "operation_expired",
            Self::InputLimitExceeded => "input_limit_exceeded",
            Self::NativeLanguageRequired => "native_language_required",
            Self::LearningLanguageRequired => "learning_language_required",
            Self::NativeLanguageIsTarget => "native_language_is_target",
            Self::TargetLanguageRequired => "target_language_required",
            Self::TargetLanguageLimitExceeded => "target_language_limit_exceeded",
            Self::DuplicateTargetLanguage => "duplicate_target_language",
            Self::UnsupportedLanguage => "unsupported_language",
            Self::WritingSystemRequired => "writing_system_required",
            Self::RateLimitExceeded => "rate_limit_exceeded",
            Self::AuthenticationUnavailable => "authentication_unavailable",
        }
    }
}

/// Closed type-specific body for the seven v1 event variants.
#[derive(Clone, PartialEq, Eq)]
pub enum CanonicalEventBody {
    OnboardingStarted,
    ExperimentVariantRendered {
        timing: CanonicalTimingEvidence,
        anchor_id: TimingAnchorId,
    },
    ValidationError {
        prevented_action: ValidationPreventedAction,
        issue_codes: Vec<ValidationIssueCode>,
    },
    OnboardingCompleted {
        language_set_id: LanguageSetId,
        language_set_version: u32,
    },
    OnboardingExited {
        reason: OnboardingExitReason,
    },
    SafeFallbackRendered {
        reason: SafeFallbackReason,
        failed_section_id: Option<SemanticId>,
    },
    SynchronizationFailed {
        result_code: SynchronizationFailureCode,
        retryable: bool,
        attempt_number: u8,
    },
}

/// TypeSpec-aligned render timing: bounded elapsed or clock discontinuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalTimingEvidence {
    Elapsed { milliseconds: u32 },
    ClockDiscontinuity,
}

impl CanonicalEventBody {
    #[must_use]
    pub const fn event_type(&self) -> EventType {
        match self {
            Self::OnboardingStarted => EventType::OnboardingStarted,
            Self::ExperimentVariantRendered { .. } => EventType::ExperimentVariantRendered,
            Self::ValidationError { .. } => EventType::ValidationError,
            Self::OnboardingCompleted { .. } => EventType::OnboardingCompleted,
            Self::OnboardingExited { .. } => EventType::OnboardingExited,
            Self::SafeFallbackRendered { .. } => EventType::SafeFallbackRendered,
            Self::SynchronizationFailed { .. } => EventType::SynchronizationFailed,
        }
    }
}

impl fmt::Debug for CanonicalEventBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OnboardingStarted => f.debug_struct("OnboardingStarted").finish(),
            Self::ExperimentVariantRendered { timing, .. } => f
                .debug_struct("ExperimentVariantRendered")
                .field("timing", timing)
                .field("anchor_id", &"REDACTED")
                .finish(),
            Self::ValidationError {
                prevented_action,
                issue_codes,
            } => f
                .debug_struct("ValidationError")
                .field("prevented_action", prevented_action)
                .field("issue_count", &issue_codes.len())
                .finish(),
            Self::OnboardingCompleted {
                language_set_version,
                ..
            } => f
                .debug_struct("OnboardingCompleted")
                .field("language_set_id", &"REDACTED")
                .field("language_set_version", language_set_version)
                .finish(),
            Self::OnboardingExited { reason } => f
                .debug_struct("OnboardingExited")
                .field("reason", reason)
                .finish(),
            Self::SafeFallbackRendered {
                reason,
                failed_section_id,
            } => f
                .debug_struct("SafeFallbackRendered")
                .field("reason", reason)
                .field("failed_section_id", failed_section_id)
                .finish(),
            Self::SynchronizationFailed {
                result_code,
                retryable,
                attempt_number,
            } => f
                .debug_struct("SynchronizationFailed")
                .field("result_code", result_code)
                .field("retryable", retryable)
                .field("attempt_number", attempt_number)
                .finish(),
        }
    }
}

/// Canonical bounded event payload for version-1 digests.
#[derive(Clone, PartialEq, Eq)]
pub struct CanonicalEventPayload {
    envelope: CanonicalEventEnvelope,
    operation_id: Option<OperationId>,
    experiment: Option<CanonicalExperimentContext>,
    body: CanonicalEventBody,
}

impl CanonicalEventPayload {
    pub fn new(
        envelope: CanonicalEventEnvelope,
        operation_id: Option<OperationId>,
        experiment: Option<CanonicalExperimentContext>,
        body: CanonicalEventBody,
    ) -> Result<Self, EventDigestError> {
        validate_body(&body, operation_id, experiment.as_ref())?;
        Ok(Self {
            envelope,
            operation_id,
            experiment,
            body,
        })
    }

    #[must_use]
    pub fn envelope(&self) -> &CanonicalEventEnvelope {
        &self.envelope
    }

    #[must_use]
    pub const fn operation_id(&self) -> Option<OperationId> {
        self.operation_id
    }

    #[must_use]
    pub fn experiment(&self) -> Option<&CanonicalExperimentContext> {
        self.experiment.as_ref()
    }

    #[must_use]
    pub fn body(&self) -> &CanonicalEventBody {
        &self.body
    }

    #[must_use]
    pub const fn event_type(&self) -> EventType {
        self.body.event_type()
    }
}

impl fmt::Debug for CanonicalEventPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanonicalEventPayload")
            .field("envelope", &self.envelope)
            .field("operation_id", &self.operation_id.map(|_| "REDACTED"))
            .field("experiment", &self.experiment)
            .field("body", &self.body)
            .finish()
    }
}

/// Persistable digest artifact. Debug output never contains digest bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredEventDigest {
    digest: [u8; EVENT_DIGEST_BYTES],
    key_id: EventDigestKeyId,
    digest_format_version: u8,
}

impl StoredEventDigest {
    pub fn from_persisted(
        digest: &[u8],
        key_id: String,
        digest_format_version: u8,
    ) -> Result<Self, EventDigestError> {
        if digest_format_version != EVENT_DIGEST_ENCODING_VERSION {
            return Err(EventDigestError::UnsupportedVersion);
        }
        let digest: [u8; EVENT_DIGEST_BYTES] = digest
            .try_into()
            .map_err(|_| EventDigestError::MalformedDigest)?;
        Ok(Self {
            digest,
            key_id: EventDigestKeyId::new(key_id)?,
            digest_format_version,
        })
    }

    #[must_use]
    pub const fn digest_bytes(&self) -> &[u8; EVENT_DIGEST_BYTES] {
        &self.digest
    }

    #[must_use]
    pub fn key_id(&self) -> &EventDigestKeyId {
        &self.key_id
    }

    #[must_use]
    pub const fn digest_format_version(&self) -> u8 {
        self.digest_format_version
    }

    #[must_use]
    pub const fn hash_rule_version(&self) -> &'static str {
        EVENT_DIGEST_HASH_RULE_VERSION
    }
}

impl fmt::Debug for StoredEventDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredEventDigest")
            .field("digest", &"REDACTED")
            .field("digest_bytes", &EVENT_DIGEST_BYTES)
            .field("key_id", &self.key_id)
            .field("digest_format_version", &self.digest_format_version)
            .finish()
    }
}

/// Exact-retry versus changed-payload classification (FR-EXP-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventRetryDetection {
    ExactRetry,
    ChangedPayload,
}

/// HMAC service bound to a server-controlled clock and injected key ring.
#[derive(Clone)]
pub struct EventDigest {
    key_ring: EventDigestKeyRing,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl EventDigest {
    #[must_use]
    pub fn new(key_ring: EventDigestKeyRing, clock: Arc<dyn ServerClock + Send + Sync>) -> Self {
        Self { key_ring, clock }
    }

    /// Create a stored artifact with the active key only.
    ///
    /// `required_verification_until` is the immutable 90-day deduplication horizon
    /// for this event. The active key must be in its signing interval and remain
    /// verify-able at least until that instant.
    pub fn create(
        &self,
        payload: &CanonicalEventPayload,
        required_verification_until: ServerInstant,
    ) -> Result<StoredEventDigest, EventDigestError> {
        self.ensure_active_signing_coverage(required_verification_until)?;
        let digest = sign_payload(&self.key_ring.active.material, payload)?;
        Ok(StoredEventDigest {
            digest,
            key_id: self.key_ring.active.key_id().clone(),
            digest_format_version: EVENT_DIGEST_ENCODING_VERSION,
        })
    }

    /// Cryptographically verify a persisted digest for the full deduplication horizon.
    ///
    /// Order: supported version → known key → purpose/version match → current key
    /// validity → coverage through `required_verification_until` → horizon still after
    /// `now` → HMAC `verify_slice`.
    pub fn verify(
        &self,
        stored: &StoredEventDigest,
        payload: &CanonicalEventPayload,
        required_verification_until: ServerInstant,
    ) -> Result<(), EventDigestError> {
        if stored.digest_format_version != EVENT_DIGEST_ENCODING_VERSION {
            return Err(EventDigestError::UnsupportedVersion);
        }
        let (material, verify_until) = self.lookup_verifiable_key(stored.key_id())?;
        if material.purpose().as_str() != EVENT_DIGEST_PURPOSE {
            return Err(EventDigestError::WrongPurpose);
        }
        if material.encoding_version() != stored.digest_format_version {
            return Err(EventDigestError::UnsupportedVersion);
        }
        self.ensure_verify_horizon(verify_until, required_verification_until)?;
        let message = encode_payload(payload, material.encoding_version())?;
        let mut mac = HmacSha256::new_from_slice(&material.secret)
            .map_err(|_| EventDigestError::InvalidConfiguration)?;
        mac.update(&message);
        mac.verify_slice(&stored.digest)
            .map_err(|_| EventDigestError::PayloadMismatch)
    }

    /// Classify an incoming payload against a stored digest for exact retry vs reuse.
    pub fn detect_retry(
        &self,
        stored: &StoredEventDigest,
        payload: &CanonicalEventPayload,
        required_verification_until: ServerInstant,
    ) -> Result<EventRetryDetection, EventDigestError> {
        match self.verify(stored, payload, required_verification_until) {
            Ok(()) => Ok(EventRetryDetection::ExactRetry),
            Err(EventDigestError::PayloadMismatch) => Ok(EventRetryDetection::ChangedPayload),
            Err(error) => Err(error),
        }
    }

    /// Deduplication deadline: `ingested_at` plus the configured 90-day period.
    pub fn deduplication_until(
        ingested_at: ServerInstant,
    ) -> Result<ServerInstant, EventDigestError> {
        ingested_at
            .as_unix_micros()
            .checked_add(EVENT_DEDUPLICATION_PERIOD_MICROS)
            .map(ServerInstant::from_unix_micros)
            .ok_or(EventDigestError::InvalidConfiguration)
    }

    /// Fail closed unless the active key can sign now and verify through `required_until`.
    pub fn ensure_active_signing_coverage(
        &self,
        required_until: ServerInstant,
    ) -> Result<(), EventDigestError> {
        let now = self.clock.now();
        if required_until.as_unix_micros() <= now.as_unix_micros() {
            return Err(EventDigestError::InsufficientVerificationCoverage);
        }
        let active = &self.key_ring.active;
        if now < active.sign_from || now >= active.sign_until {
            return Err(EventDigestError::ExpiredKey);
        }
        if now >= active.verify_until {
            return Err(EventDigestError::ExpiredKey);
        }
        if active.verify_until.as_unix_micros() < required_until.as_unix_micros() {
            return Err(EventDigestError::InsufficientVerificationCoverage);
        }
        Ok(())
    }

    /// Fail closed unless a key is currently verifiable and covers `required_until`.
    pub fn ensure_key_is_verifiable_through(
        &self,
        key_id: &EventDigestKeyId,
        required_until: ServerInstant,
    ) -> Result<(), EventDigestError> {
        let (_material, verify_until) = self.lookup_verifiable_key(key_id)?;
        self.ensure_verify_horizon(verify_until, required_until)
    }

    fn ensure_verify_horizon(
        &self,
        verify_until: ServerInstant,
        required_until: ServerInstant,
    ) -> Result<(), EventDigestError> {
        let now = self.clock.now();
        if now >= verify_until {
            return Err(EventDigestError::ExpiredKey);
        }
        if verify_until.as_unix_micros() < required_until.as_unix_micros() {
            return Err(EventDigestError::InsufficientVerificationCoverage);
        }
        if required_until.as_unix_micros() <= now.as_unix_micros() {
            return Err(EventDigestError::InsufficientVerificationCoverage);
        }
        Ok(())
    }

    fn lookup_verifiable_key(
        &self,
        key_id: &EventDigestKeyId,
    ) -> Result<(&EventDigestKeyMaterial, ServerInstant), EventDigestError> {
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
            .ok_or(EventDigestError::UnknownKey)?;
        Ok((&retained.material, retained.verify_until))
    }
}

impl fmt::Debug for EventDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventDigest")
            .field("key_ring", &self.key_ring)
            .field("clock", &"ServerClock")
            .finish()
    }
}

/// Bounded crypto/configuration failures without identifiers or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EventDigestError {
    #[error("event digest configuration is invalid")]
    InvalidConfiguration,
    #[error("persisted event digest is malformed")]
    MalformedDigest,
    #[error("persisted event digest key identifier is malformed")]
    MalformedKeyId,
    #[error("event digest version is unsupported")]
    UnsupportedVersion,
    #[error("persisted event digest key identifier is unknown")]
    UnknownKey,
    #[error("event digest key has expired")]
    ExpiredKey,
    #[error("key purpose is not event digest")]
    WrongPurpose,
    #[error("event digest key coverage is insufficient")]
    InsufficientVerificationCoverage,
    #[error("event digest payload does not match")]
    PayloadMismatch,
}

fn require_event_digest_purpose(material: &EventDigestKeyMaterial) -> Result<(), EventDigestError> {
    if material.purpose().as_str() != EVENT_DIGEST_PURPOSE {
        return Err(EventDigestError::WrongPurpose);
    }
    Ok(())
}

fn sign_payload(
    material: &EventDigestKeyMaterial,
    payload: &CanonicalEventPayload,
) -> Result<[u8; EVENT_DIGEST_BYTES], EventDigestError> {
    require_event_digest_purpose(material)?;
    let message = encode_payload(payload, material.encoding_version())?;
    let mut mac = HmacSha256::new_from_slice(&material.secret)
        .map_err(|_| EventDigestError::InvalidConfiguration)?;
    mac.update(&message);
    Ok(mac.finalize().into_bytes().into())
}

fn validate_material(
    purpose: &EventDigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<(), EventDigestError> {
    if purpose.as_str().is_empty()
        || encoding_version != EVENT_DIGEST_ENCODING_VERSION
        || !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len())
    {
        return Err(EventDigestError::InvalidConfiguration);
    }
    Ok(())
}

fn derive_key_id(
    purpose: &EventDigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<EventDigestKeyId, EventDigestError> {
    let purpose_bytes = purpose.as_str().as_bytes();
    let purpose_len =
        u16::try_from(purpose_bytes.len()).map_err(|_| EventDigestError::InvalidConfiguration)?;
    let mut hasher = Sha256::new();
    hasher.update(KEY_ID_DOMAIN_SEPARATOR);
    hasher.update(purpose_len.to_be_bytes());
    hasher.update(purpose_bytes);
    hasher.update([encoding_version]);
    hasher.update(secret);
    let encoded = URL_SAFE_NO_PAD.encode(hasher.finalize());
    EventDigestKeyId::from_derived(encoded)
}

impl EventDigestKeyId {
    fn from_derived(encoded: String) -> Result<Self, EventDigestError> {
        if !is_canonical_key_id_grammar(&encoded) {
            return Err(EventDigestError::InvalidConfiguration);
        }
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded.as_bytes())
            .map_err(|_| EventDigestError::InvalidConfiguration)?;
        if decoded.len() != EVENT_DIGEST_BYTES {
            return Err(EventDigestError::InvalidConfiguration);
        }
        let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
        if reencoded.as_bytes() != encoded.as_bytes() {
            return Err(EventDigestError::InvalidConfiguration);
        }
        Ok(Self(encoded.into_boxed_str()))
    }
}

fn parse_persisted_key_id(value: String) -> Result<EventDigestKeyId, EventDigestError> {
    if !is_canonical_key_id_grammar(&value) {
        return Err(EventDigestError::MalformedKeyId);
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .map_err(|_| EventDigestError::MalformedKeyId)?;
    if decoded.len() != EVENT_DIGEST_BYTES {
        return Err(EventDigestError::MalformedKeyId);
    }
    let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
    if reencoded.as_bytes() != value.as_bytes() {
        return Err(EventDigestError::MalformedKeyId);
    }
    Ok(EventDigestKeyId(value.into_boxed_str()))
}

fn is_canonical_key_id_grammar(value: &str) -> bool {
    value.len() == EVENT_DIGEST_KEY_ID_CHARS
        && value.bytes().all(|byte| {
            matches!(
                byte,
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'
            )
        })
}

fn ensure_deduplication_verification_horizon(
    sign_until: ServerInstant,
    verify_until: ServerInstant,
) -> Result<(), EventDigestError> {
    let required = sign_until
        .as_unix_micros()
        .checked_add(EVENT_DEDUPLICATION_PERIOD_MICROS)
        .ok_or(EventDigestError::InvalidConfiguration)?;
    if verify_until.as_unix_micros() < required {
        return Err(EventDigestError::InvalidConfiguration);
    }
    Ok(())
}

fn validate_body(
    body: &CanonicalEventBody,
    operation_id: Option<OperationId>,
    experiment: Option<&CanonicalExperimentContext>,
) -> Result<(), EventDigestError> {
    match body {
        CanonicalEventBody::OnboardingStarted
        | CanonicalEventBody::ValidationError { .. }
        | CanonicalEventBody::OnboardingCompleted { .. }
        | CanonicalEventBody::OnboardingExited { .. }
        | CanonicalEventBody::SynchronizationFailed { .. } => {
            if operation_id.is_none() {
                return Err(EventDigestError::InvalidConfiguration);
            }
        }
        CanonicalEventBody::ExperimentVariantRendered { .. } => {
            if operation_id.is_none() || experiment.is_none() {
                return Err(EventDigestError::InvalidConfiguration);
            }
        }
        CanonicalEventBody::SafeFallbackRendered { .. } => {}
    }
    if let CanonicalEventBody::ValidationError { issue_codes, .. } = body {
        if issue_codes.is_empty() || issue_codes.len() > MAXIMUM_VALIDATION_ISSUES {
            return Err(EventDigestError::InvalidConfiguration);
        }
        let mut seen = issue_codes.clone();
        seen.sort();
        seen.dedup();
        if seen.len() != issue_codes.len() {
            return Err(EventDigestError::InvalidConfiguration);
        }
    }
    if let CanonicalEventBody::SynchronizationFailed { attempt_number, .. } = body
        && *attempt_number == 0
    {
        return Err(EventDigestError::InvalidConfiguration);
    }
    Ok(())
}

fn encode_payload(
    payload: &CanonicalEventPayload,
    encoding_version: u8,
) -> Result<Vec<u8>, EventDigestError> {
    if encoding_version != EVENT_DIGEST_ENCODING_VERSION {
        return Err(EventDigestError::UnsupportedVersion);
    }
    let mut encoded = Vec::new();
    encoded.extend_from_slice(DOMAIN_SEPARATOR);
    encoded.push(encoding_version);
    write_len_prefixed(&mut encoded, payload.event_type().as_str().as_bytes())?;
    write_len_prefixed(
        &mut encoded,
        payload.envelope.schema_version.as_str().as_bytes(),
    )?;
    encoded.extend_from_slice(&payload.envelope.occurred_at.as_unix_micros().to_be_bytes());
    encoded.extend_from_slice(&payload.envelope.session_id.as_bytes());
    write_len_prefixed(&mut encoded, payload.envelope.platform.as_str().as_bytes())?;
    write_len_prefixed(
        &mut encoded,
        payload.envelope.application_version.as_bytes(),
    )?;
    encoded.extend_from_slice(&payload.envelope.document_id.as_bytes());
    encoded.extend_from_slice(&payload.envelope.correlation_id.as_bytes());
    write_optional_uuid(
        &mut encoded,
        payload.operation_id.map(OperationId::as_bytes),
    );
    write_optional_experiment(&mut encoded, payload.experiment.as_ref())?;
    encode_body(&mut encoded, &payload.body)?;
    Ok(encoded)
}

fn encode_body(encoded: &mut Vec<u8>, body: &CanonicalEventBody) -> Result<(), EventDigestError> {
    match body {
        CanonicalEventBody::OnboardingStarted => {
            write_len_prefixed(encoded, b"first_interactive_content_operable")?;
        }
        CanonicalEventBody::ExperimentVariantRendered { timing, anchor_id } => {
            match timing {
                CanonicalTimingEvidence::Elapsed { milliseconds } => {
                    encoded.push(0x00);
                    encoded.extend_from_slice(&milliseconds.to_be_bytes());
                }
                CanonicalTimingEvidence::ClockDiscontinuity => {
                    encoded.push(0x01);
                }
            }
            encoded.extend_from_slice(&anchor_id.as_bytes());
        }
        CanonicalEventBody::ValidationError {
            prevented_action,
            issue_codes,
        } => {
            write_len_prefixed(encoded, prevented_action.as_str().as_bytes())?;
            let mut codes = issue_codes.clone();
            codes.sort();
            let count =
                u16::try_from(codes.len()).map_err(|_| EventDigestError::InvalidConfiguration)?;
            encoded.extend_from_slice(&count.to_be_bytes());
            for code in codes {
                write_len_prefixed(encoded, code.as_str().as_bytes())?;
            }
        }
        CanonicalEventBody::OnboardingCompleted {
            language_set_id,
            language_set_version,
        } => {
            encoded.extend_from_slice(&language_set_id.as_bytes());
            encoded.extend_from_slice(&language_set_version.to_be_bytes());
            write_len_prefixed(encoded, b"accepted_first_language_set")?;
        }
        CanonicalEventBody::OnboardingExited { reason } => {
            write_len_prefixed(encoded, reason.as_str().as_bytes())?;
        }
        CanonicalEventBody::SafeFallbackRendered {
            reason,
            failed_section_id,
        } => {
            write_len_prefixed(encoded, reason.as_str().as_bytes())?;
            write_len_prefixed(encoded, b"local_fallback_operable")?;
            match failed_section_id {
                None => encoded.push(OPTIONAL_ABSENT),
                Some(section) => {
                    encoded.push(OPTIONAL_PRESENT);
                    write_len_prefixed(encoded, section.as_str().as_bytes())?;
                }
            }
        }
        CanonicalEventBody::SynchronizationFailed {
            result_code,
            retryable,
            attempt_number,
        } => {
            write_len_prefixed(encoded, result_code.as_str().as_bytes())?;
            encoded.push(u8::from(*retryable));
            encoded.push(*attempt_number);
        }
    }
    Ok(())
}

fn write_optional_experiment(
    encoded: &mut Vec<u8>,
    experiment: Option<&CanonicalExperimentContext>,
) -> Result<(), EventDigestError> {
    match experiment {
        None => {
            encoded.push(OPTIONAL_ABSENT);
            Ok(())
        }
        Some(context) => {
            encoded.push(OPTIONAL_PRESENT);
            write_len_prefixed(
                encoded,
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID.as_bytes(),
            )?;
            encoded
                .extend_from_slice(&LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION.to_be_bytes());
            encoded.extend_from_slice(&context.assignment_id.as_bytes());
            write_len_prefixed(encoded, context.variant.as_str().as_bytes())
        }
    }
}

fn write_optional_uuid(encoded: &mut Vec<u8>, value: Option<[u8; 16]>) {
    match value {
        None => encoded.push(OPTIONAL_ABSENT),
        Some(bytes) => {
            encoded.push(OPTIONAL_PRESENT);
            encoded.extend_from_slice(&bytes);
        }
    }
}

fn write_len_prefixed(encoded: &mut Vec<u8>, bytes: &[u8]) -> Result<(), EventDigestError> {
    let len = u16::try_from(bytes.len()).map_err(|_| EventDigestError::InvalidConfiguration)?;
    encoded.extend_from_slice(&len.to_be_bytes());
    encoded.extend_from_slice(bytes);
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

    fn secret(seed: u8) -> Vec<u8> {
        let mut bytes = vec![seed; 32];
        bytes[0] = 0x7e;
        bytes
    }

    fn material(seed: u8) -> EventDigestKeyMaterial {
        EventDigestKeyMaterial::new(
            EventDigestKeyPurpose::event_digest(),
            EVENT_DIGEST_ENCODING_VERSION,
            secret(seed),
        )
        .expect("material")
    }

    fn active_key(seed: u8) -> ActiveEventDigestKey {
        ActiveEventDigestKey::new(
            material(seed),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
        )
        .expect("active")
    }

    fn retained_key(seed: u8, sign_until: i64, verify_until: i64) -> RetainedEventDigestKey {
        RetainedEventDigestKey::new(
            material(seed),
            ServerInstant::from_unix_micros(sign_until),
            ServerInstant::from_unix_micros(verify_until),
        )
        .expect("retained")
    }

    fn service(
        active: ActiveEventDigestKey,
        retained: Vec<RetainedEventDigestKey>,
        clock: Arc<ControllableClock>,
    ) -> EventDigest {
        EventDigest::new(
            EventDigestKeyRing::new(active, retained).expect("ring"),
            clock,
        )
    }

    fn schema() -> SchemaVersion {
        SchemaVersion::new("1").expect("schema")
    }

    fn envelope() -> CanonicalEventEnvelope {
        CanonicalEventEnvelope::new(
            schema(),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OnboardingSessionId::from_bytes(uuid_bytes(0x11)),
            ClientPlatform::Web,
            "1.0.0",
            ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
            CorrelationId::from_bytes(uuid_bytes(0x31)),
        )
        .expect("envelope")
    }

    fn operation() -> OperationId {
        OperationId::from_bytes(uuid_bytes(0x41))
    }

    fn experiment() -> CanonicalExperimentContext {
        CanonicalExperimentContext::new(
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
            ExperimentAssignmentVariant::Compact,
        )
    }

    fn started_payload() -> CanonicalEventPayload {
        CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingStarted,
        )
        .expect("started")
    }

    fn deadline() -> ServerInstant {
        EventDigest::deduplication_until(ServerInstant::from_unix_micros(NOW_MICROS))
            .expect("deadline")
    }

    fn canonical_unknown_key_id() -> String {
        URL_SAFE_NO_PAD.encode([0xab_u8; 32])
    }

    #[test]
    fn event_digest_is_exactly_32_bytes_and_persists_version() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let stored = service(active_key(0x11), Vec::new(), clock)
            .create(&started_payload(), deadline())
            .expect("create");
        assert_eq!(stored.digest_bytes().len(), EVENT_DIGEST_BYTES);
        assert_eq!(
            stored.digest_format_version(),
            EVENT_DIGEST_ENCODING_VERSION
        );
        assert_eq!(stored.hash_rule_version(), EVENT_DIGEST_HASH_RULE_VERSION);
        assert_eq!(stored.key_id().as_str().len(), EVENT_DIGEST_KEY_ID_CHARS);
    }

    #[test]
    fn event_digest_same_payload_is_deterministic() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x12), Vec::new(), clock);
        let body = started_payload();
        let first = digest.create(&body, deadline()).expect("first");
        let second = digest.create(&body, deadline()).expect("second");
        assert_eq!(first, second);
    }

    #[test]
    fn event_digest_version_1_fixed_vector_is_stable() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let artifact = service(active_key(0x42), Vec::new(), clock)
            .create(&started_payload(), deadline())
            .expect("create");
        let expected = [
            0xf6, 0x6e, 0x87, 0xdd, 0xc7, 0x54, 0xa5, 0x62, 0x1e, 0xeb, 0xea, 0x3d, 0x3c, 0x4e,
            0xb7, 0x8f, 0xdd, 0x59, 0x8e, 0xc4, 0xef, 0xbd, 0x65, 0x25, 0x57, 0x5e, 0xf8, 0x0a,
            0xd3, 0xf6, 0xc6, 0xbf,
        ];
        assert_eq!(artifact.digest_bytes(), &expected);
    }

    #[test]
    fn event_digest_detects_exact_retry_versus_changed_payload() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x13), Vec::new(), clock);
        let original = started_payload();
        let stored = digest.create(&original, deadline()).expect("create");
        assert_eq!(
            digest.detect_retry(&stored, &original, deadline()),
            Ok(EventRetryDetection::ExactRetry)
        );
        let changed_envelope = CanonicalEventEnvelope::new(
            schema(),
            ServerInstant::from_unix_micros(NOW_MICROS + 1),
            OnboardingSessionId::from_bytes(uuid_bytes(0x11)),
            ClientPlatform::Web,
            "1.0.0",
            ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
            CorrelationId::from_bytes(uuid_bytes(0x31)),
        )
        .expect("changed envelope");
        let changed = CanonicalEventPayload::new(
            changed_envelope,
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingStarted,
        )
        .expect("changed");
        assert_eq!(
            digest.detect_retry(&stored, &changed, deadline()),
            Ok(EventRetryDetection::ChangedPayload)
        );
    }

    #[test]
    fn event_digest_event_type_change_is_changed_payload() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x14), Vec::new(), clock);
        let started = started_payload();
        let stored = digest.create(&started, deadline()).expect("create");
        let exited = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingExited {
                reason: OnboardingExitReason::UserSelectedExit,
            },
        )
        .expect("exited");
        assert_eq!(
            digest.detect_retry(&stored, &exited, deadline()),
            Ok(EventRetryDetection::ChangedPayload)
        );
    }

    #[test]
    fn event_digest_session_and_document_changes_change_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x15), Vec::new(), clock);
        let left = digest.create(&started_payload(), deadline()).unwrap();
        let other_session = CanonicalEventEnvelope::new(
            schema(),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OnboardingSessionId::from_bytes(uuid_bytes(0x99)),
            ClientPlatform::Web,
            "1.0.0",
            ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
            CorrelationId::from_bytes(uuid_bytes(0x31)),
        )
        .unwrap();
        let right = CanonicalEventPayload::new(
            other_session,
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingStarted,
        )
        .unwrap();
        assert_ne!(
            left.digest_bytes(),
            digest.create(&right, deadline()).unwrap().digest_bytes()
        );
    }

    #[test]
    fn event_digest_platform_and_application_version_participate() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x16), Vec::new(), clock);
        let ios = CanonicalEventEnvelope::new(
            schema(),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OnboardingSessionId::from_bytes(uuid_bytes(0x11)),
            ClientPlatform::Ios,
            "1.0.0",
            ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
            CorrelationId::from_bytes(uuid_bytes(0x31)),
        )
        .unwrap();
        let ios_payload = CanonicalEventPayload::new(
            ios,
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingStarted,
        )
        .unwrap();
        assert_ne!(
            digest
                .create(&started_payload(), deadline())
                .unwrap()
                .digest_bytes(),
            digest
                .create(&ios_payload, deadline())
                .unwrap()
                .digest_bytes()
        );
    }

    #[test]
    fn event_digest_variant_rendered_elapsed_change_is_changed_payload() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x17), Vec::new(), clock);
        let anchor = TimingAnchorId::from_bytes(uuid_bytes(0x61));
        let left_body = CanonicalEventBody::ExperimentVariantRendered {
            timing: CanonicalTimingEvidence::Elapsed { milliseconds: 10 },
            anchor_id: anchor,
        };
        let right_body = CanonicalEventBody::ExperimentVariantRendered {
            timing: CanonicalTimingEvidence::Elapsed { milliseconds: 11 },
            anchor_id: anchor,
        };
        let left = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            Some(experiment()),
            left_body,
        )
        .unwrap();
        let right = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            Some(experiment()),
            right_body,
        )
        .unwrap();
        let stored = digest.create(&left, deadline()).unwrap();
        assert_eq!(
            digest.detect_retry(&stored, &right, deadline()),
            Ok(EventRetryDetection::ChangedPayload)
        );
    }

    #[test]
    fn event_digest_clock_discontinuity_is_distinct_from_elapsed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x19), Vec::new(), clock);
        let anchor = TimingAnchorId::from_bytes(uuid_bytes(0x61));
        let elapsed = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            Some(experiment()),
            CanonicalEventBody::ExperimentVariantRendered {
                timing: CanonicalTimingEvidence::Elapsed { milliseconds: 0 },
                anchor_id: anchor,
            },
        )
        .unwrap();
        let discontinuity = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            Some(experiment()),
            CanonicalEventBody::ExperimentVariantRendered {
                timing: CanonicalTimingEvidence::ClockDiscontinuity,
                anchor_id: anchor,
            },
        )
        .unwrap();
        let stored = digest.create(&elapsed, deadline()).unwrap();
        assert_eq!(
            digest.detect_retry(&stored, &discontinuity, deadline()),
            Ok(EventRetryDetection::ChangedPayload)
        );
    }

    #[test]
    fn event_digest_validation_issue_order_does_not_change_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x18), Vec::new(), clock);
        let left = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            None,
            CanonicalEventBody::ValidationError {
                prevented_action: ValidationPreventedAction::Advance,
                issue_codes: vec![
                    ValidationIssueCode::TargetLanguageRequired,
                    ValidationIssueCode::NativeLanguageRequired,
                ],
            },
        )
        .unwrap();
        let right = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            None,
            CanonicalEventBody::ValidationError {
                prevented_action: ValidationPreventedAction::Advance,
                issue_codes: vec![
                    ValidationIssueCode::NativeLanguageRequired,
                    ValidationIssueCode::TargetLanguageRequired,
                ],
            },
        )
        .unwrap();
        assert_eq!(
            digest.create(&left, deadline()).unwrap().digest_bytes(),
            digest.create(&right, deadline()).unwrap().digest_bytes()
        );
    }

    #[test]
    fn event_digest_active_key_creates_and_verifies() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x21), Vec::new(), clock);
        let body = started_payload();
        let stored = digest.create(&body, deadline()).unwrap();
        digest.verify(&stored, &body, deadline()).unwrap();
    }

    #[test]
    fn event_digest_retained_key_verifies_after_rotation() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let predecessor = active_key(0x22);
        let original_verify_until = predecessor.verify_until();
        let old = service(predecessor.clone(), Vec::new(), clock.clone());
        let body = started_payload();
        let stored = old.create(&body, deadline()).unwrap();
        let rotated_ring = EventDigestKeyRing::new(predecessor, Vec::new())
            .expect("ring")
            .rotate(active_key(0x23))
            .expect("rotate");
        assert_eq!(
            rotated_ring.retained()[0].verify_until(),
            original_verify_until
        );
        let rotated = EventDigest::new(rotated_ring, clock);
        rotated.verify(&stored, &body, deadline()).unwrap();
        let created = rotated.create(&body, deadline()).unwrap();
        assert_ne!(created.key_id().as_str(), stored.key_id().as_str());
    }

    #[test]
    fn event_digest_unknown_key_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x24), Vec::new(), clock);
        let body = started_payload();
        let stored = digest.create(&body, deadline()).unwrap();
        let forged = StoredEventDigest::from_persisted(
            stored.digest_bytes(),
            canonical_unknown_key_id(),
            EVENT_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            digest.verify(&forged, &body, deadline()),
            Err(EventDigestError::UnknownKey)
        );
    }

    #[test]
    fn event_digest_wrong_purpose_material_is_rejected() {
        let other = EventDigestKeyPurpose::new("profile-operation-digest".to_owned()).unwrap();
        let material =
            EventDigestKeyMaterial::new(other, EVENT_DIGEST_ENCODING_VERSION, secret(0x25))
                .unwrap();
        assert_eq!(
            ActiveEventDigestKey::new(
                material,
                ServerInstant::from_unix_micros(NOW_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
            ),
            Err(EventDigestError::WrongPurpose)
        );
    }

    #[test]
    fn event_digest_wrong_key_id_fails_as_payload_mismatch() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let k1 = active_key(0x26);
        let digest = service(k1, Vec::new(), clock.clone());
        let body = started_payload();
        let stored = digest.create(&body, deadline()).unwrap();
        let k2 = active_key(0x27);
        let rotated = service(
            k2.clone(),
            vec![retained_key(
                0x26,
                NOW_MICROS + 30 * DAY_MICROS,
                NOW_MICROS + 130 * DAY_MICROS,
            )],
            clock,
        );
        let wrong_id = StoredEventDigest::from_persisted(
            stored.digest_bytes(),
            k2.key_id().as_str().to_owned(),
            EVENT_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            rotated.verify(&wrong_id, &body, deadline()),
            Err(EventDigestError::PayloadMismatch)
        );
    }

    #[test]
    fn event_digest_same_key_id_with_different_secret_is_rejected() {
        let original = material(0x28);
        assert_eq!(
            EventDigestKeyMaterial::from_expected_key_id(
                original.key_id().clone(),
                EventDigestKeyPurpose::event_digest(),
                EVENT_DIGEST_ENCODING_VERSION,
                secret(0x29),
            ),
            Err(EventDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn event_digest_expired_retained_key_fails_closed_at_boundary() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let predecessor = active_key(0x2a);
        let boundary = predecessor.verify_until().as_unix_micros();
        let old = service(predecessor.clone(), Vec::new(), clock.clone());
        let body = started_payload();
        let stored = old.create(&body, deadline()).unwrap();
        let rotated = EventDigest::new(
            EventDigestKeyRing::new(predecessor, Vec::new())
                .expect("ring")
                .rotate(active_key(0x2b))
                .expect("rotate"),
            clock.clone(),
        );
        let required = ServerInstant::from_unix_micros(boundary);
        clock.set(boundary - 1);
        rotated.verify(&stored, &body, required).unwrap();
        clock.set(boundary);
        assert_eq!(
            rotated.verify(&stored, &body, required),
            Err(EventDigestError::ExpiredKey)
        );
    }

    #[test]
    fn event_digest_active_key_must_cover_ninety_day_horizon() {
        assert_eq!(
            ActiveEventDigestKey::new(
                material(0x30),
                ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
                ServerInstant::from_unix_micros(
                    NOW_MICROS + 30 * DAY_MICROS + EVENT_DEDUPLICATION_PERIOD_MICROS - 1
                ),
            ),
            Err(EventDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn event_digest_create_rejects_deadline_equal_to_now() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x31), Vec::new(), clock);
        assert_eq!(
            digest.create(
                &started_payload(),
                ServerInstant::from_unix_micros(NOW_MICROS)
            ),
            Err(EventDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn event_digest_verification_uses_hmac_verify_slice() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x32), Vec::new(), clock);
        let body = started_payload();
        let stored = digest.create(&body, deadline()).unwrap();
        let mut mangled = *stored.digest_bytes();
        mangled[0] ^= 0xff;
        let forged = StoredEventDigest::from_persisted(
            &mangled,
            stored.key_id().as_str().to_owned(),
            EVENT_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            digest.verify(&forged, &body, deadline()),
            Err(EventDigestError::PayloadMismatch)
        );
    }

    #[test]
    fn event_digest_unsupported_version_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x33), Vec::new(), clock);
        let stored = digest.create(&started_payload(), deadline()).unwrap();
        assert_eq!(
            StoredEventDigest::from_persisted(
                stored.digest_bytes(),
                stored.key_id().as_str().to_owned(),
                2,
            ),
            Err(EventDigestError::UnsupportedVersion)
        );
    }

    #[test]
    fn event_digest_malformed_digest_length_fails_closed() {
        assert_eq!(
            StoredEventDigest::from_persisted(
                &[0_u8; 31],
                canonical_unknown_key_id(),
                EVENT_DIGEST_ENCODING_VERSION,
            ),
            Err(EventDigestError::MalformedDigest)
        );
    }

    #[test]
    fn event_digest_variant_rendered_requires_operation_and_experiment() {
        assert_eq!(
            CanonicalEventPayload::new(
                envelope(),
                None,
                Some(experiment()),
                CanonicalEventBody::ExperimentVariantRendered {
                    timing: CanonicalTimingEvidence::Elapsed { milliseconds: 1 },
                    anchor_id: TimingAnchorId::from_bytes(uuid_bytes(0x61)),
                },
            ),
            Err(EventDigestError::InvalidConfiguration)
        );
        assert_eq!(
            CanonicalEventPayload::new(
                envelope(),
                Some(operation()),
                None,
                CanonicalEventBody::ExperimentVariantRendered {
                    timing: CanonicalTimingEvidence::Elapsed { milliseconds: 1 },
                    anchor_id: TimingAnchorId::from_bytes(uuid_bytes(0x61)),
                },
            ),
            Err(EventDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn event_digest_started_requires_operation_id() {
        assert_eq!(
            CanonicalEventPayload::new(
                envelope(),
                None,
                None,
                CanonicalEventBody::OnboardingStarted,
            ),
            Err(EventDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn event_digest_domain_and_version_separation_participate() {
        let encoded = encode_payload(&started_payload(), EVENT_DIGEST_ENCODING_VERSION).unwrap();
        assert!(encoded.starts_with(DOMAIN_SEPARATOR));
        assert_eq!(
            encoded[DOMAIN_SEPARATOR.len()],
            EVENT_DIGEST_ENCODING_VERSION
        );
        assert_eq!(
            encode_payload(&started_payload(), 2),
            Err(EventDigestError::UnsupportedVersion)
        );
    }

    #[test]
    fn event_digest_debug_redacts_secrets_and_identifiers() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x34), Vec::new(), clock);
        let body = started_payload();
        let stored = digest.create(&body, deadline()).unwrap();
        let rendered = format!("{digest:?} {body:?} {stored:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.to_ascii_lowercase().contains("7e343434"));
        assert!(!rendered.contains(&format!("{:02x?}", stored.digest_bytes())));
    }

    #[test]
    fn event_digest_persisted_key_id_rejects_padding() {
        let padded = format!("{}=", URL_SAFE_NO_PAD.encode([0x11_u8; 32]));
        assert_eq!(
            EventDigestKeyId::new(padded),
            Err(EventDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn event_digest_coverage_api_rejects_currently_expired_key() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let verify_until = NOW_MICROS + 100 * DAY_MICROS;
        let active = ActiveEventDigestKey::new(
            material(0x35),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
            ServerInstant::from_unix_micros(verify_until),
        )
        .unwrap();
        let key_id = active.key_id().clone();
        let digest = service(active, Vec::new(), clock.clone());
        clock.set(verify_until);
        let required = ServerInstant::from_unix_micros(verify_until - DAY_MICROS);
        assert_eq!(
            digest.ensure_key_is_verifiable_through(&key_id, required),
            Err(EventDigestError::ExpiredKey)
        );
    }

    #[test]
    fn event_digest_remaining_bodies_and_accessors_participate() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x36), Vec::new(), clock);
        let active = digest.key_ring.active();
        assert!(active.sign_from().as_unix_micros() < active.sign_until().as_unix_micros());
        let _ = digest.key_ring.retained();
        let completed = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            None,
            CanonicalEventBody::OnboardingCompleted {
                language_set_id: LanguageSetId::from_bytes(uuid_bytes(0x71)),
                language_set_version: 1,
            },
        )
        .unwrap();
        assert!(completed.operation_id().is_some());
        assert!(completed.experiment().is_none());
        assert_eq!(completed.envelope().schema_version().as_str(), "1");
        assert_eq!(
            completed.envelope().occurred_at(),
            ServerInstant::from_unix_micros(NOW_MICROS)
        );
        assert_eq!(
            completed.envelope().session_id(),
            OnboardingSessionId::from_bytes(uuid_bytes(0x11))
        );
        assert_eq!(completed.envelope().platform(), ClientPlatform::Web);
        assert_eq!(
            completed.envelope().document_id(),
            ScreenDocumentId::from_bytes(uuid_bytes(0x21))
        );
        assert_eq!(
            completed.envelope().correlation_id(),
            CorrelationId::from_bytes(uuid_bytes(0x31))
        );
        assert_eq!(
            completed.envelope().application_version(),
            envelope().application_version()
        );
        let fallback = CanonicalEventPayload::new(
            envelope(),
            None,
            None,
            CanonicalEventBody::SafeFallbackRendered {
                reason: SafeFallbackReason::DocumentExpired,
                failed_section_id: Some(SemanticId::new("role_explanation").unwrap()),
            },
        )
        .unwrap();
        let sync = CanonicalEventPayload::new(
            envelope(),
            Some(operation()),
            Some(experiment()),
            CanonicalEventBody::SynchronizationFailed {
                result_code: SynchronizationFailureCode::OperationExpired,
                retryable: true,
                attempt_number: 2,
            },
        )
        .unwrap();
        assert_eq!(
            sync.experiment().unwrap().variant(),
            ExperimentAssignmentVariant::Compact
        );
        assert_eq!(
            sync.experiment().unwrap().assignment_id(),
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x51))
        );
        match sync.body() {
            CanonicalEventBody::SynchronizationFailed { retryable, .. } => {
                assert!(*retryable);
            }
            other => panic!("unexpected body {other:?}"),
        }
        let started = digest.create(&started_payload(), deadline()).unwrap();
        assert_eq!(
            digest.detect_retry(&started, &completed, deadline()),
            Ok(EventRetryDetection::ChangedPayload)
        );
        assert_ne!(
            digest.create(&fallback, deadline()).unwrap().digest_bytes(),
            digest.create(&sync, deadline()).unwrap().digest_bytes()
        );
        assert!(!EventType::OnboardingCompleted.as_str().is_empty());
        assert!(!ValidationPreventedAction::Save.as_str().is_empty());
        assert!(
            !OnboardingExitReason::UserClosedOnboarding
                .as_str()
                .is_empty()
        );
        assert!(!OnboardingExitReason::UserNavigatedAway.as_str().is_empty());
        assert!(
            !SafeFallbackReason::UnsupportedRequiredComponent
                .as_str()
                .is_empty()
        );
        assert!(
            !SafeFallbackReason::UnsupportedRequiredAction
                .as_str()
                .is_empty()
        );
        assert!(!SafeFallbackReason::DocumentIncompatible.as_str().is_empty());
        assert!(
            !SafeFallbackReason::CachedDocumentInvalid
                .as_str()
                .is_empty()
        );
        for code in [
            ValidationIssueCode::LearningLanguageRequired,
            ValidationIssueCode::NativeLanguageIsTarget,
            ValidationIssueCode::TargetLanguageLimitExceeded,
            ValidationIssueCode::DuplicateTargetLanguage,
            ValidationIssueCode::UnsupportedLanguage,
            ValidationIssueCode::WritingSystemRequired,
        ] {
            assert!(!code.as_str().is_empty());
        }
        for code in [
            SynchronizationFailureCode::AuthenticationRequired,
            SynchronizationFailureCode::TokenExpired,
            SynchronizationFailureCode::InvalidToken,
            SynchronizationFailureCode::IdentityNotMappable,
            SynchronizationFailureCode::ConsentRequired,
            SynchronizationFailureCode::AccountDisabled,
            SynchronizationFailureCode::AccountDeleted,
            SynchronizationFailureCode::AccountAccessUnavailable,
            SynchronizationFailureCode::EligibilityUnavailable,
            SynchronizationFailureCode::ResourceNotFound,
            SynchronizationFailureCode::LanguageSetVersionConflict,
            SynchronizationFailureCode::OperationIdentifierReused,
            SynchronizationFailureCode::InputLimitExceeded,
            SynchronizationFailureCode::NativeLanguageRequired,
            SynchronizationFailureCode::LearningLanguageRequired,
            SynchronizationFailureCode::NativeLanguageIsTarget,
            SynchronizationFailureCode::TargetLanguageRequired,
            SynchronizationFailureCode::TargetLanguageLimitExceeded,
            SynchronizationFailureCode::DuplicateTargetLanguage,
            SynchronizationFailureCode::UnsupportedLanguage,
            SynchronizationFailureCode::WritingSystemRequired,
            SynchronizationFailureCode::RateLimitExceeded,
            SynchronizationFailureCode::AuthenticationUnavailable,
        ] {
            assert!(!code.as_str().is_empty());
        }
        let retained = retained_key(
            0x37,
            NOW_MICROS + 30 * DAY_MICROS,
            NOW_MICROS + 130 * DAY_MICROS,
        );
        assert_eq!(
            retained.sign_until().as_unix_micros(),
            NOW_MICROS + 30 * DAY_MICROS
        );
    }
}
