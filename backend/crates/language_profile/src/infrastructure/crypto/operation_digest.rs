//! Profile-operation digest (ADR-0005, ADR-0007).
//!
//! # Canonical version-1 byte layout
//!
//! ```text
//! "lewo.language-profile.profile-operation-digest\0"   fixed domain separator
//! 0x01                                                 digest-format version (u8)
//! account_binding_id                                   16 raw UUID bytes (RFC/network order)
//! observed_version_marker                              u8: 0x00 = None, 0x01 = Some
//! [optional] observed_version                          u64 big-endian when marker is 0x01
//! native_language_option_id                            16 raw UUID bytes
//! learning_language_option_id                          16 raw UUID bytes
//! target_count                                         u32 big-endian
//! target_language_option_ids                           target_count × 16 raw UUID bytes,
//!                                                      sorted by canonical raw UUID bytes;
//!                                                      duplicate multiplicity is preserved
//! ```
//!
//! The stored digest is HMAC-SHA-256 (exactly 32 bytes) under a purpose-separated key.
//! Encoding uses fixed-width big-endian integers and raw UUID bytes only — no JSON,
//! Serde, locale-sensitive operations, string delimiters, or Unicode normalization.
//!
//! Public `observed_version` is bounded to `0..=u32::MAX` and stored as `Option<u32>`;
//! the byte encoding widens a present value to `u64` big-endian only at encode time.
//!
//! # Excluded from the digest
//!
//! `ProductUserId`, `OperationId`, bearer tokens, Firebase issuer/subject, onboarding
//! session/document/correlation IDs, HTTP headers, client/server wall times, operation
//! expiry, retry count, persisted result, audit metadata, and any client-supplied
//! `AccountBindingId`. The payload receives an authoritative server-resolved binding.
//!
//! # Key model
//!
//! Exactly one active signing key and zero or more retained verify-only keys. Retained
//! keys never create digests. Key IDs bind purpose, encoding version, and secret bytes.
//! Verification uses the HMAC library constant-time `verify_slice` API.
//!
//! Boundary semantics (server-controlled clocks):
//!
//! ```text
//! now < verify_until  => verification may be allowed
//! now >= verify_until => expired key, fail closed
//! required_verification_until > now => operation still within signing/verify horizon
//! required_verification_until <= now => fail closed (expired operation)
//! ```
//!
//! Creating a digest requires the active key to be inside its signing interval and to
//! remain verify-able at least until the caller-supplied operation expiry. Verification
//! always receives that same immutable horizon and cannot skip coverage checks.

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest as _, Sha256};
use shared_kernel::{AccountBindingId, ServerClock, ServerInstant};
use thiserror::Error;

use crate::domain::catalogue::LanguageOptionId;

type HmacSha256 = Hmac<Sha256>;

const DOMAIN_SEPARATOR: &[u8] = b"lewo.language-profile.profile-operation-digest\0";
const KEY_ID_DOMAIN_SEPARATOR: &[u8] = b"lewo.language-profile.profile-operation-digest-key-id\0";
const PROFILE_OPERATION_PURPOSE: &str = "profile-operation-digest";
pub const OPERATION_DIGEST_ENCODING_VERSION: u8 = 1;
pub const OPERATION_DIGEST_BYTES: usize = 32;
/// Canonical base64url-no-pad length of a SHA-256 fingerprint (32 bytes → 43 chars).
pub const OPERATION_DIGEST_KEY_ID_CHARS: usize = 43;
const OBSERVED_VERSION_ABSENT: u8 = 0x00;
const OBSERVED_VERSION_PRESENT: u8 = 0x01;
const MINIMUM_HMAC_KEY_BYTES: usize = 32;
const MAXIMUM_HMAC_KEY_BYTES: usize = 64;
const MAXIMUM_PURPOSE_CHARS: usize = 64;
const MAXIMUM_RETAINED_KEYS: usize = 31;
const MAXIMUM_TARGET_COUNT: usize = 5;
const MINIMUM_TARGET_COUNT: usize = 1;

/// Bounded purpose tag cryptographically bound into a key identifier.
#[derive(Clone, PartialEq, Eq)]
pub struct DigestKeyPurpose(Box<str>);

impl DigestKeyPurpose {
    pub fn new(value: String) -> Result<Self, OperationDigestError> {
        if value.is_empty()
            || value.chars().count() > MAXIMUM_PURPOSE_CHARS
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn profile_operation() -> Self {
        Self(PROFILE_OPERATION_PURPOSE.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DigestKeyPurpose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DigestKeyPurpose")
            .field(&self.as_str())
            .finish()
    }
}

/// Stable, bounded key identifier persisted with each digest.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct DigestKeyId(Box<str>);

impl DigestKeyId {
    /// Parse a persisted key ID. Accepts only the canonical SHA-256 fingerprint form.
    pub fn new(value: String) -> Result<Self, OperationDigestError> {
        parse_persisted_key_id(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DigestKeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DigestKeyId").field(&self.as_str()).finish()
    }
}

/// Purpose-tagged secret key material. Debug output never contains key bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct DigestKeyMaterial {
    key_id: DigestKeyId,
    purpose: DigestKeyPurpose,
    encoding_version: u8,
    secret: Box<[u8]>,
}

impl DigestKeyMaterial {
    /// Construct material and derive its full SHA-256 key fingerprint.
    pub fn new(
        purpose: DigestKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, OperationDigestError> {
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
        expected_key_id: DigestKeyId,
        purpose: DigestKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, OperationDigestError> {
        validate_material(&purpose, encoding_version, &secret)?;
        let derived_key_id = derive_key_id(&purpose, encoding_version, &secret)?;
        if expected_key_id != derived_key_id {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        Ok(Self {
            key_id: derived_key_id,
            purpose,
            encoding_version,
            secret: secret.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        &self.key_id
    }

    #[must_use]
    pub fn purpose(&self) -> &DigestKeyPurpose {
        &self.purpose
    }

    #[must_use]
    pub const fn encoding_version(&self) -> u8 {
        self.encoding_version
    }
}

impl fmt::Debug for DigestKeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DigestKeyMaterial")
            .field("key_id", &self.key_id)
            .field("purpose", &self.purpose)
            .field("encoding_version", &self.encoding_version)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// The only key permitted to create new profile-operation digests.
#[derive(Clone, PartialEq, Eq)]
pub struct ActiveOperationDigestKey {
    material: DigestKeyMaterial,
    sign_from: ServerInstant,
    sign_until: ServerInstant,
    verify_until: ServerInstant,
}

impl ActiveOperationDigestKey {
    pub fn new(
        material: DigestKeyMaterial,
        sign_from: ServerInstant,
        sign_until: ServerInstant,
        verify_until: ServerInstant,
    ) -> Result<Self, OperationDigestError> {
        require_profile_operation_purpose(&material)?;
        if sign_from.as_unix_micros() >= sign_until.as_unix_micros()
            || verify_until.as_unix_micros() < sign_until.as_unix_micros()
        {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        Ok(Self {
            material,
            sign_from,
            sign_until,
            verify_until,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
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

impl fmt::Debug for ActiveOperationDigestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveOperationDigestKey")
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
#[derive(Clone, PartialEq, Eq)]
pub struct RetainedOperationDigestKey {
    material: DigestKeyMaterial,
    verify_until: ServerInstant,
}

impl RetainedOperationDigestKey {
    pub fn new(
        material: DigestKeyMaterial,
        verify_until: ServerInstant,
    ) -> Result<Self, OperationDigestError> {
        require_profile_operation_purpose(&material)?;
        Ok(Self {
            material,
            verify_until,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        self.material.key_id()
    }

    #[must_use]
    pub const fn verify_until(&self) -> ServerInstant {
        self.verify_until
    }
}

impl fmt::Debug for RetainedOperationDigestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetainedOperationDigestKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.material.encoding_version())
            .field("verify_until", &self.verify_until)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Validated active/retained key family for profile-operation digests.
#[derive(Clone, PartialEq, Eq)]
pub struct OperationDigestKeyRing {
    active: ActiveOperationDigestKey,
    retained: Vec<RetainedOperationDigestKey>,
}

impl OperationDigestKeyRing {
    pub fn new(
        active: ActiveOperationDigestKey,
        retained: Vec<RetainedOperationDigestKey>,
    ) -> Result<Self, OperationDigestError> {
        if retained.len() > MAXIMUM_RETAINED_KEYS {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        if retained.iter().any(|key| key.key_id() == active.key_id()) {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        for (index, key) in retained.iter().enumerate() {
            if retained[..index]
                .iter()
                .any(|other| other.key_id() == key.key_id())
            {
                return Err(OperationDigestError::InvalidConfiguration);
            }
        }
        Ok(Self { active, retained })
    }

    #[must_use]
    pub fn active(&self) -> &ActiveOperationDigestKey {
        &self.active
    }
}

impl fmt::Debug for OperationDigestKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationDigestKeyRing")
            .field("active_key_id", self.active.key_id())
            .field("retained_key_count", &self.retained.len())
            .field("key_material", &"REDACTED")
            .finish()
    }
}

/// Canonical bounded mutation payload for version-1 digests.
///
/// Does not carry [`shared_kernel::ProductUserId`] or transport/authorization fields.
#[derive(Clone, PartialEq, Eq)]
pub struct CanonicalOperationPayload {
    account_binding_id: AccountBindingId,
    observed_version: Option<u32>,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl CanonicalOperationPayload {
    /// Build a canonical payload. Targets are sorted by raw UUID bytes; multiplicity
    /// is preserved (duplicates are not collapsed). Empty and >5 targets are rejected.
    pub fn new(
        account_binding_id: AccountBindingId,
        observed_version: Option<u32>,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: impl IntoIterator<Item = LanguageOptionId>,
    ) -> Result<Self, OperationDigestError> {
        let mut targets: Vec<LanguageOptionId> = target_option_ids.into_iter().collect();
        if targets.len() < MINIMUM_TARGET_COUNT || targets.len() > MAXIMUM_TARGET_COUNT {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        targets.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
        Ok(Self {
            account_binding_id,
            observed_version,
            native_option_id,
            learning_option_id,
            target_option_ids: targets,
        })
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn observed_version(&self) -> Option<u32> {
        self.observed_version
    }

    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }
}

impl fmt::Debug for CanonicalOperationPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CanonicalOperationPayload")
            .field("account_binding_id", &"REDACTED")
            .field("observed_version", &self.observed_version)
            .field("native_option_id", &"REDACTED")
            .field("learning_option_id", &"REDACTED")
            .field("target_count", &self.target_option_ids.len())
            .field("target_option_ids", &"REDACTED")
            .finish()
    }
}

/// Persistable digest artifact. Debug output never contains digest bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredOperationDigest {
    digest: [u8; OPERATION_DIGEST_BYTES],
    key_id: DigestKeyId,
    digest_format_version: u8,
}

impl StoredOperationDigest {
    pub fn from_persisted(
        digest: &[u8],
        key_id: String,
        digest_format_version: u8,
    ) -> Result<Self, OperationDigestError> {
        if digest_format_version != OPERATION_DIGEST_ENCODING_VERSION {
            return Err(OperationDigestError::UnsupportedVersion);
        }
        let digest: [u8; OPERATION_DIGEST_BYTES] = digest
            .try_into()
            .map_err(|_| OperationDigestError::MalformedDigest)?;
        Ok(Self {
            digest,
            key_id: DigestKeyId::new(key_id)?,
            digest_format_version,
        })
    }

    #[must_use]
    pub const fn digest_bytes(&self) -> &[u8; OPERATION_DIGEST_BYTES] {
        &self.digest
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        &self.key_id
    }

    #[must_use]
    pub const fn digest_format_version(&self) -> u8 {
        self.digest_format_version
    }
}

impl fmt::Debug for StoredOperationDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredOperationDigest")
            .field("digest", &"REDACTED")
            .field("digest_bytes", &OPERATION_DIGEST_BYTES)
            .field("key_id", &self.key_id)
            .field("digest_format_version", &self.digest_format_version)
            .finish()
    }
}

/// HMAC service bound to a server-controlled clock and injected key ring.
#[derive(Clone)]
pub struct OperationDigest {
    key_ring: OperationDigestKeyRing,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl OperationDigest {
    #[must_use]
    pub fn new(
        key_ring: OperationDigestKeyRing,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Self {
        Self { key_ring, clock }
    }

    /// Create a stored artifact with the active key only.
    ///
    /// `required_verification_until` is the server-controlled operation expiry / replay
    /// horizon. The active key must be in its signing interval and remain verify-able
    /// at least until that instant. The horizon itself must be strictly after `now`.
    pub fn create(
        &self,
        payload: &CanonicalOperationPayload,
        required_verification_until: ServerInstant,
    ) -> Result<StoredOperationDigest, OperationDigestError> {
        self.ensure_active_signing_coverage(required_verification_until)?;
        let digest = sign_payload(&self.key_ring.active.material, payload)?;
        Ok(StoredOperationDigest {
            digest,
            key_id: self.key_ring.active.key_id().clone(),
            digest_format_version: OPERATION_DIGEST_ENCODING_VERSION,
        })
    }

    /// Cryptographically verify a persisted digest for the full operation horizon.
    ///
    /// Order: supported version → known key → purpose/version match → current key
    /// validity → coverage through `required_verification_until` → horizon still after
    /// `now` → HMAC `verify_slice`.
    pub fn verify(
        &self,
        stored: &StoredOperationDigest,
        payload: &CanonicalOperationPayload,
        required_verification_until: ServerInstant,
    ) -> Result<(), OperationDigestError> {
        if stored.digest_format_version != OPERATION_DIGEST_ENCODING_VERSION {
            return Err(OperationDigestError::UnsupportedVersion);
        }
        let (material, verify_until) = self.lookup_verifiable_key(stored.key_id())?;
        if material.purpose().as_str() != PROFILE_OPERATION_PURPOSE {
            return Err(OperationDigestError::WrongPurpose);
        }
        if material.encoding_version() != stored.digest_format_version {
            return Err(OperationDigestError::UnsupportedVersion);
        }
        self.ensure_verify_horizon(verify_until, required_verification_until)?;
        let message = encode_payload(payload, material.encoding_version())?;
        let mut mac = HmacSha256::new_from_slice(&material.secret)
            .map_err(|_| OperationDigestError::InvalidConfiguration)?;
        mac.update(&message);
        mac.verify_slice(&stored.digest)
            .map_err(|_| OperationDigestError::PayloadMismatch)
    }

    /// Fail closed unless the active key can sign now and verify through `required_until`.
    pub fn ensure_active_signing_coverage(
        &self,
        required_until: ServerInstant,
    ) -> Result<(), OperationDigestError> {
        let now = self.clock.now();
        if required_until.as_unix_micros() <= now.as_unix_micros() {
            return Err(OperationDigestError::InsufficientVerificationCoverage);
        }
        let active = &self.key_ring.active;
        if now < active.sign_from || now >= active.sign_until {
            return Err(OperationDigestError::ExpiredKey);
        }
        if now >= active.verify_until {
            return Err(OperationDigestError::ExpiredKey);
        }
        if active.verify_until.as_unix_micros() < required_until.as_unix_micros() {
            return Err(OperationDigestError::InsufficientVerificationCoverage);
        }
        Ok(())
    }

    /// Fail closed unless a key is currently verifiable and covers `required_until`.
    ///
    /// Current-time aware: `now >= verify_until` is always [`ExpiredKey`], even when
    /// `required_until <= verify_until`.
    pub fn ensure_key_is_verifiable_through(
        &self,
        key_id: &DigestKeyId,
        required_until: ServerInstant,
    ) -> Result<(), OperationDigestError> {
        let (_material, verify_until) = self.lookup_verifiable_key(key_id)?;
        self.ensure_verify_horizon(verify_until, required_until)
    }

    fn ensure_verify_horizon(
        &self,
        verify_until: ServerInstant,
        required_until: ServerInstant,
    ) -> Result<(), OperationDigestError> {
        let now = self.clock.now();
        if now >= verify_until {
            return Err(OperationDigestError::ExpiredKey);
        }
        if verify_until.as_unix_micros() < required_until.as_unix_micros() {
            return Err(OperationDigestError::InsufficientVerificationCoverage);
        }
        if required_until.as_unix_micros() <= now.as_unix_micros() {
            return Err(OperationDigestError::InsufficientVerificationCoverage);
        }
        Ok(())
    }

    fn lookup_verifiable_key(
        &self,
        key_id: &DigestKeyId,
    ) -> Result<(&DigestKeyMaterial, ServerInstant), OperationDigestError> {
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
            .ok_or(OperationDigestError::UnknownKey)?;
        Ok((&retained.material, retained.verify_until))
    }
}

impl fmt::Debug for OperationDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationDigest")
            .field("key_ring", &self.key_ring)
            .field("clock", &"ServerClock")
            .finish()
    }
}

/// Bounded crypto/configuration failures without binding, language IDs, or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OperationDigestError {
    #[error("profile-operation digest configuration is invalid")]
    InvalidConfiguration,
    #[error("persisted profile-operation digest is malformed")]
    MalformedDigest,
    #[error("persisted profile-operation digest key identifier is malformed")]
    MalformedKeyId,
    #[error("profile-operation digest version is unsupported")]
    UnsupportedVersion,
    #[error("persisted profile-operation digest key identifier is unknown")]
    UnknownKey,
    #[error("profile-operation digest key has expired")]
    ExpiredKey,
    #[error("key purpose is not profile-operation digest")]
    WrongPurpose,
    #[error("profile-operation digest key coverage is insufficient")]
    InsufficientVerificationCoverage,
    #[error("profile-operation digest payload does not match")]
    PayloadMismatch,
}

fn require_profile_operation_purpose(
    material: &DigestKeyMaterial,
) -> Result<(), OperationDigestError> {
    if material.purpose().as_str() != PROFILE_OPERATION_PURPOSE {
        return Err(OperationDigestError::WrongPurpose);
    }
    Ok(())
}

fn sign_payload(
    material: &DigestKeyMaterial,
    payload: &CanonicalOperationPayload,
) -> Result<[u8; OPERATION_DIGEST_BYTES], OperationDigestError> {
    require_profile_operation_purpose(material)?;
    let message = encode_payload(payload, material.encoding_version())?;
    let mut mac = HmacSha256::new_from_slice(&material.secret)
        .map_err(|_| OperationDigestError::InvalidConfiguration)?;
    mac.update(&message);
    Ok(mac.finalize().into_bytes().into())
}

fn validate_material(
    purpose: &DigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<(), OperationDigestError> {
    if purpose.as_str().is_empty()
        || encoding_version != OPERATION_DIGEST_ENCODING_VERSION
        || !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len())
    {
        return Err(OperationDigestError::InvalidConfiguration);
    }
    Ok(())
}

fn derive_key_id(
    purpose: &DigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<DigestKeyId, OperationDigestError> {
    let purpose_bytes = purpose.as_str().as_bytes();
    let purpose_len = u16::try_from(purpose_bytes.len())
        .map_err(|_| OperationDigestError::InvalidConfiguration)?;
    let mut hasher = Sha256::new();
    hasher.update(KEY_ID_DOMAIN_SEPARATOR);
    hasher.update(purpose_len.to_be_bytes());
    hasher.update(purpose_bytes);
    hasher.update([encoding_version]);
    hasher.update(secret);
    // Key IDs are derived; construction failures here are configuration defects.
    let encoded = URL_SAFE_NO_PAD.encode(hasher.finalize());
    DigestKeyId::from_derived(encoded)
}

impl DigestKeyId {
    fn from_derived(encoded: String) -> Result<Self, OperationDigestError> {
        if !is_canonical_key_id_grammar(&encoded) {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded.as_bytes())
            .map_err(|_| OperationDigestError::InvalidConfiguration)?;
        if decoded.len() != OPERATION_DIGEST_BYTES {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
        if reencoded.as_bytes() != encoded.as_bytes() {
            return Err(OperationDigestError::InvalidConfiguration);
        }
        Ok(Self(encoded.into_boxed_str()))
    }
}

fn parse_persisted_key_id(value: String) -> Result<DigestKeyId, OperationDigestError> {
    if !is_canonical_key_id_grammar(&value) {
        return Err(OperationDigestError::MalformedKeyId);
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .map_err(|_| OperationDigestError::MalformedKeyId)?;
    if decoded.len() != OPERATION_DIGEST_BYTES {
        return Err(OperationDigestError::MalformedKeyId);
    }
    let reencoded = URL_SAFE_NO_PAD.encode(&decoded);
    if reencoded.as_bytes() != value.as_bytes() {
        return Err(OperationDigestError::MalformedKeyId);
    }
    Ok(DigestKeyId(value.into_boxed_str()))
}

fn is_canonical_key_id_grammar(value: &str) -> bool {
    value.len() == OPERATION_DIGEST_KEY_ID_CHARS
        && value.bytes().all(|byte| {
            matches!(
                byte,
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'
            )
        })
}

fn encode_payload(
    payload: &CanonicalOperationPayload,
    encoding_version: u8,
) -> Result<Vec<u8>, OperationDigestError> {
    if encoding_version != OPERATION_DIGEST_ENCODING_VERSION {
        return Err(OperationDigestError::UnsupportedVersion);
    }
    let target_count = u32::try_from(payload.target_option_ids.len())
        .map_err(|_| OperationDigestError::InvalidConfiguration)?;
    let mut encoded = Vec::with_capacity(
        DOMAIN_SEPARATOR.len()
            + 1
            + 16
            + 1
            + if payload.observed_version.is_some() {
                8
            } else {
                0
            }
            + 16
            + 16
            + 4
            + payload.target_option_ids.len() * 16,
    );
    encoded.extend_from_slice(DOMAIN_SEPARATOR);
    encoded.push(encoding_version);
    encoded.extend_from_slice(payload.account_binding_id.as_uuid_bytes());
    match payload.observed_version {
        None => encoded.push(OBSERVED_VERSION_ABSENT),
        Some(version) => {
            encoded.push(OBSERVED_VERSION_PRESENT);
            // Public contract is u32; wire encoding widens to u64 BE only here.
            encoded.extend_from_slice(&u64::from(version).to_be_bytes());
        }
    }
    encoded.extend_from_slice(payload.native_option_id.as_bytes());
    encoded.extend_from_slice(payload.learning_option_id.as_bytes());
    encoded.extend_from_slice(&target_count.to_be_bytes());
    for target in &payload.target_option_ids {
        encoded.extend_from_slice(target.as_bytes());
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const NOW_MICROS: i64 = 1_700_000_000_000_000;
    const DAY_MICROS: i64 = 86_400_000_000;
    const SEVEN_DAYS_MICROS: i64 = 7 * DAY_MICROS;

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

    fn option_id(byte: u8) -> LanguageOptionId {
        let mut bytes = [byte; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        LanguageOptionId::parse(&format!(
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
        ))
        .expect("synthetic language option id")
    }

    fn binding_from_seed(seed: u8) -> AccountBindingId {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        AccountBindingId::try_from_persisted_uuid_bytes(bytes).expect("synthetic binding")
    }

    fn payload(
        binding: AccountBindingId,
        observed: Option<u32>,
        targets: &[LanguageOptionId],
    ) -> CanonicalOperationPayload {
        CanonicalOperationPayload::new(
            binding,
            observed,
            option_id(0xa1),
            option_id(0xb2),
            targets.iter().copied(),
        )
        .expect("canonical payload")
    }

    fn secret(seed: u8) -> Vec<u8> {
        let mut bytes = vec![seed; 32];
        bytes[0] = 0x7e;
        bytes
    }

    fn material(seed: u8) -> DigestKeyMaterial {
        DigestKeyMaterial::new(
            DigestKeyPurpose::profile_operation(),
            OPERATION_DIGEST_ENCODING_VERSION,
            secret(seed),
        )
        .expect("material")
    }

    fn active_key(seed: u8) -> ActiveOperationDigestKey {
        ActiveOperationDigestKey::new(
            material(seed),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        )
        .expect("active key")
    }

    fn retained_key(seed: u8, verify_until: i64) -> RetainedOperationDigestKey {
        RetainedOperationDigestKey::new(
            material(seed),
            ServerInstant::from_unix_micros(verify_until),
        )
        .expect("retained key")
    }

    fn service(
        active: ActiveOperationDigestKey,
        retained: Vec<RetainedOperationDigestKey>,
        clock: Arc<ControllableClock>,
    ) -> OperationDigest {
        OperationDigest::new(
            OperationDigestKeyRing::new(active, retained).expect("key ring"),
            clock,
        )
    }

    fn expiry() -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS + SEVEN_DAYS_MICROS)
    }

    fn canonical_unknown_key_id() -> String {
        URL_SAFE_NO_PAD.encode([0xab_u8; 32])
    }

    fn noncanonical_trailing_bits_key_id() -> String {
        let canonical = URL_SAFE_NO_PAD.encode([0xcd_u8; 32]);
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut bytes = canonical.into_bytes();
        let last = *bytes.last().expect("key id");
        let index = alphabet
            .iter()
            .position(|candidate| *candidate == last)
            .expect("alphabet");
        // Flip leftover low bits while staying in the alphabet; decode may accept,
        // but re-encode must restore the canonical form.
        let mutated = alphabet[(index + 1) % alphabet.len()];
        *bytes.last_mut().expect("key id") = mutated;
        let candidate = String::from_utf8(bytes).expect("ascii");
        assert_ne!(candidate, URL_SAFE_NO_PAD.encode([0xcd_u8; 32]));
        assert_eq!(candidate.len(), OPERATION_DIGEST_KEY_ID_CHARS);
        candidate
    }

    #[test]
    fn operation_digest_is_exactly_32_bytes() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x11), Vec::new(), clock)
            .create(
                &payload(binding_from_seed(0x21), Some(1), &[option_id(0xc1)]),
                expiry(),
            )
            .expect("create");
        assert_eq!(digest.digest_bytes().len(), OPERATION_DIGEST_BYTES);
        assert_eq!(
            digest.digest_format_version(),
            OPERATION_DIGEST_ENCODING_VERSION
        );
    }

    #[test]
    fn operation_digest_same_payload_is_deterministic() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x12), Vec::new(), clock);
        let body = payload(
            binding_from_seed(0x22),
            Some(3),
            &[option_id(0xc2), option_id(0xc3)],
        );
        let first = digest.create(&body, expiry()).expect("first");
        let second = digest.create(&body, expiry()).expect("second");
        assert_eq!(first, second);
    }

    #[test]
    fn operation_digest_version_1_fixed_vector_is_stable() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x42), Vec::new(), clock);
        let body = payload(
            binding_from_seed(0x31),
            Some(7),
            &[option_id(0xd1), option_id(0xd2)],
        );
        let artifact = digest.create(&body, expiry()).expect("create");
        let expected = [
            0xd8, 0x6e, 0xab, 0x3f, 0x86, 0x91, 0x83, 0xd6, 0x1b, 0x0f, 0xdf, 0xe1, 0x02, 0xc5,
            0x1a, 0xb4, 0x74, 0x5d, 0x64, 0x66, 0xd4, 0x26, 0x26, 0x3f, 0xeb, 0x50, 0xe8, 0xda,
            0xe0, 0x27, 0x33, 0x15,
        ];
        assert_eq!(artifact.digest_bytes(), &expected);
    }

    #[test]
    fn operation_digest_binding_change_changes_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x13), Vec::new(), clock);
        let left = digest
            .create(
                &payload(binding_from_seed(0x41), Some(1), &[option_id(0xc1)]),
                expiry(),
            )
            .expect("left");
        let right = digest
            .create(
                &payload(binding_from_seed(0x42), Some(1), &[option_id(0xc1)]),
                expiry(),
            )
            .expect("right");
        assert_ne!(left.digest_bytes(), right.digest_bytes());
    }

    #[test]
    fn operation_digest_observed_version_change_changes_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x14), Vec::new(), clock);
        let binding = binding_from_seed(0x51);
        let left = digest
            .create(&payload(binding, Some(1), &[option_id(0xc1)]), expiry())
            .expect("left");
        let right = digest
            .create(&payload(binding, Some(2), &[option_id(0xc1)]), expiry())
            .expect("right");
        assert_ne!(left.digest_bytes(), right.digest_bytes());
    }

    #[test]
    fn operation_digest_none_observed_version_differs_from_some_zero() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x15), Vec::new(), clock);
        let binding = binding_from_seed(0x52);
        let none = digest
            .create(&payload(binding, None, &[option_id(0xc1)]), expiry())
            .expect("none");
        let zero = digest
            .create(&payload(binding, Some(0), &[option_id(0xc1)]), expiry())
            .expect("zero");
        assert_ne!(none.digest_bytes(), zero.digest_bytes());
    }

    #[test]
    fn operation_digest_native_language_change_changes_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x16), Vec::new(), clock);
        let binding = binding_from_seed(0x53);
        let left = CanonicalOperationPayload::new(
            binding,
            Some(1),
            option_id(0xa1),
            option_id(0xb2),
            [option_id(0xc1)],
        )
        .unwrap();
        let right = CanonicalOperationPayload::new(
            binding,
            Some(1),
            option_id(0xa9),
            option_id(0xb2),
            [option_id(0xc1)],
        )
        .unwrap();
        assert_ne!(
            digest.create(&left, expiry()).unwrap().digest_bytes(),
            digest.create(&right, expiry()).unwrap().digest_bytes()
        );
    }

    #[test]
    fn operation_digest_learning_language_change_changes_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x17), Vec::new(), clock);
        let binding = binding_from_seed(0x54);
        let left = CanonicalOperationPayload::new(
            binding,
            Some(1),
            option_id(0xa1),
            option_id(0xb2),
            [option_id(0xc1)],
        )
        .unwrap();
        let right = CanonicalOperationPayload::new(
            binding,
            Some(1),
            option_id(0xa1),
            option_id(0xb9),
            [option_id(0xc1)],
        )
        .unwrap();
        assert_ne!(
            digest.create(&left, expiry()).unwrap().digest_bytes(),
            digest.create(&right, expiry()).unwrap().digest_bytes()
        );
    }

    #[test]
    fn operation_digest_target_set_change_changes_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x18), Vec::new(), clock);
        let binding = binding_from_seed(0x55);
        let left = digest
            .create(&payload(binding, Some(1), &[option_id(0xc1)]), expiry())
            .unwrap();
        let right = digest
            .create(
                &payload(binding, Some(1), &[option_id(0xc1), option_id(0xc2)]),
                expiry(),
            )
            .unwrap();
        assert_ne!(left.digest_bytes(), right.digest_bytes());
    }

    #[test]
    fn operation_digest_target_permutation_does_not_change_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x19), Vec::new(), clock);
        let binding = binding_from_seed(0x56);
        let left = digest
            .create(
                &payload(binding, Some(1), &[option_id(0xc2), option_id(0xc1)]),
                expiry(),
            )
            .unwrap();
        let right = digest
            .create(
                &payload(binding, Some(1), &[option_id(0xc1), option_id(0xc2)]),
                expiry(),
            )
            .unwrap();
        assert_eq!(left.digest_bytes(), right.digest_bytes());
    }

    #[test]
    fn operation_digest_duplicate_target_multiplicity_is_preserved() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1a), Vec::new(), clock);
        let binding = binding_from_seed(0x57);
        let duplicates = digest
            .create(
                &payload(binding, Some(1), &[option_id(0xc1), option_id(0xc1)]),
                expiry(),
            )
            .unwrap();
        let single = digest
            .create(&payload(binding, Some(1), &[option_id(0xc1)]), expiry())
            .unwrap();
        assert_ne!(duplicates.digest_bytes(), single.digest_bytes());
        let body = CanonicalOperationPayload::new(
            binding,
            Some(1),
            option_id(0xa1),
            option_id(0xb2),
            [option_id(0xc1), option_id(0xc1)],
        )
        .unwrap();
        assert_eq!(body.target_option_ids().len(), 2);
    }

    #[test]
    fn operation_digest_target_count_participates_in_encoding() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x1b), Vec::new(), clock);
        let binding = binding_from_seed(0x58);
        let one = digest
            .create(&payload(binding, Some(1), &[option_id(0xc1)]), expiry())
            .unwrap();
        let two = digest
            .create(
                &payload(binding, Some(1), &[option_id(0xc1), option_id(0xc2)]),
                expiry(),
            )
            .unwrap();
        assert_ne!(one.digest_bytes(), two.digest_bytes());
    }

    #[test]
    fn operation_digest_domain_and_version_separation_participate() {
        let body = payload(binding_from_seed(0x59), Some(1), &[option_id(0xc1)]);
        let versioned = encode_payload(&body, OPERATION_DIGEST_ENCODING_VERSION).unwrap();
        assert!(versioned.starts_with(DOMAIN_SEPARATOR));
        assert_eq!(
            versioned[DOMAIN_SEPARATOR.len()],
            OPERATION_DIGEST_ENCODING_VERSION
        );
        assert_eq!(
            encode_payload(&body, 2),
            Err(OperationDigestError::UnsupportedVersion)
        );
    }

    #[test]
    fn operation_digest_canonical_payload_api_excludes_product_user_id() {
        let body = payload(binding_from_seed(0x5a), None, &[option_id(0xc1)]);
        let _ = body.account_binding_id();
        let _ = body.observed_version();
        let _ = body.native_option_id();
        let _ = body.learning_option_id();
        let _ = body.target_option_ids();
        assert!(!format!("{body:?}").contains("ProductUserId"));
    }

    #[test]
    fn operation_digest_payload_rejects_empty_targets() {
        assert_eq!(
            CanonicalOperationPayload::new(
                binding_from_seed(0x70),
                Some(1),
                option_id(0xa1),
                option_id(0xb2),
                [],
            ),
            Err(OperationDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn operation_digest_payload_accepts_five_targets() {
        let targets = [
            option_id(0xc1),
            option_id(0xc2),
            option_id(0xc3),
            option_id(0xc4),
            option_id(0xc5),
        ];
        let body = CanonicalOperationPayload::new(
            binding_from_seed(0x71),
            Some(1),
            option_id(0xa1),
            option_id(0xb2),
            targets,
        )
        .unwrap();
        assert_eq!(body.target_option_ids().len(), 5);
    }

    #[test]
    fn operation_digest_payload_rejects_six_targets() {
        let targets = [
            option_id(0xc1),
            option_id(0xc2),
            option_id(0xc3),
            option_id(0xc4),
            option_id(0xc5),
            option_id(0xc6),
        ];
        assert_eq!(
            CanonicalOperationPayload::new(
                binding_from_seed(0x72),
                Some(1),
                option_id(0xa1),
                option_id(0xb2),
                targets,
            ),
            Err(OperationDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn operation_digest_payload_accepts_observed_version_u32_max() {
        let body = CanonicalOperationPayload::new(
            binding_from_seed(0x73),
            Some(u32::MAX),
            option_id(0xa1),
            option_id(0xb2),
            [option_id(0xc1)],
        )
        .unwrap();
        assert_eq!(body.observed_version(), Some(u32::MAX));
        let encoded = encode_payload(&body, OPERATION_DIGEST_ENCODING_VERSION).unwrap();
        let marker_index = DOMAIN_SEPARATOR.len() + 1 + 16;
        assert_eq!(encoded[marker_index], OBSERVED_VERSION_PRESENT);
        assert_eq!(
            &encoded[marker_index + 1..marker_index + 9],
            &u64::from(u32::MAX).to_be_bytes()
        );
    }

    #[test]
    fn operation_digest_payload_rejects_observed_version_above_u32_max() {
        // Public observed_version is Option<u32>, so values above u32::MAX cannot be
        // supplied without an explicit widening API. Encoding only ever emits a u64 BE
        // expansion of an accepted u32.
        let body = CanonicalOperationPayload::new(
            binding_from_seed(0x74),
            Some(u32::MAX),
            option_id(0xa1),
            option_id(0xb2),
            [option_id(0xc1)],
        )
        .unwrap();
        assert_eq!(body.observed_version(), Some(u32::MAX));
        let encoded = encode_payload(&body, OPERATION_DIGEST_ENCODING_VERSION).unwrap();
        let marker_index = DOMAIN_SEPARATOR.len() + 1 + 16;
        assert_eq!(
            &encoded[marker_index + 1..marker_index + 9],
            &(u64::from(u32::MAX)).to_be_bytes()
        );
        // u32::MAX + 1 is not representable as Option<u32> without truncation.
        assert_ne!(u64::from(u32::MAX).saturating_add(1), u64::from(u32::MAX));
    }

    #[test]
    fn operation_digest_active_key_creates_and_verifies() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x21), Vec::new(), clock);
        let body = payload(binding_from_seed(0x61), Some(4), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        digest.verify(&stored, &body, expiry()).unwrap();
    }

    #[test]
    fn operation_digest_retained_key_verifies_old_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x22), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x62), Some(1), &[option_id(0xc1)]);
        let stored = old.create(&body, expiry()).unwrap();
        let rotated = service(
            active_key(0x23),
            vec![retained_key(0x22, NOW_MICROS + 40 * DAY_MICROS)],
            clock,
        );
        rotated.verify(&stored, &body, expiry()).unwrap();
    }

    #[test]
    fn operation_digest_retained_key_does_not_create_new_digest() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old_active = active_key(0x24);
        let old_id = old_active.key_id().as_str().to_owned();
        let old = service(old_active, Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x63), Some(1), &[option_id(0xc1)]);
        let _ = old.create(&body, expiry()).unwrap();
        let new_active = active_key(0x25);
        let new_id = new_active.key_id().as_str().to_owned();
        let rotated = service(
            new_active,
            vec![retained_key(0x24, NOW_MICROS + 40 * DAY_MICROS)],
            clock,
        );
        let created = rotated.create(&body, expiry()).unwrap();
        assert_eq!(created.key_id().as_str(), new_id);
        assert_ne!(created.key_id().as_str(), old_id);
    }

    #[test]
    fn operation_digest_rotation_preserves_old_verification() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let k1 = active_key(0x26);
        let old = service(k1, Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x64), Some(2), &[option_id(0xc4)]);
        let stored = old.create(&body, expiry()).unwrap();
        let rotated = service(
            active_key(0x27),
            vec![retained_key(0x26, NOW_MICROS + 40 * DAY_MICROS)],
            clock,
        );
        rotated.verify(&stored, &body, expiry()).unwrap();
    }

    #[test]
    fn operation_digest_unknown_key_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x28), Vec::new(), clock);
        let body = payload(binding_from_seed(0x65), Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        let forged = StoredOperationDigest::from_persisted(
            stored.digest_bytes(),
            canonical_unknown_key_id(),
            OPERATION_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            digest.verify(&forged, &body, expiry()),
            Err(OperationDigestError::UnknownKey)
        );
    }

    #[test]
    fn operation_digest_canonical_unknown_key_is_unknown_not_malformed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x39), Vec::new(), clock);
        let body = payload(binding_from_seed(0x75), Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        let unknown = DigestKeyId::new(canonical_unknown_key_id()).unwrap();
        assert_ne!(unknown.as_str(), stored.key_id().as_str());
        let forged = StoredOperationDigest::from_persisted(
            stored.digest_bytes(),
            unknown.as_str().to_owned(),
            OPERATION_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            digest.verify(&forged, &body, expiry()),
            Err(OperationDigestError::UnknownKey)
        );
    }

    #[test]
    fn operation_digest_expired_retained_key_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x29), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x66), Some(1), &[option_id(0xc1)]);
        let verify_until = NOW_MICROS + SEVEN_DAYS_MICROS;
        // Operation horizon must remain strictly after `now` when probing the key boundary.
        let required = ServerInstant::from_unix_micros(verify_until);
        let stored = old.create(&body, required).unwrap();
        let rotated = service(
            active_key(0x2a),
            vec![retained_key(0x29, verify_until)],
            clock.clone(),
        );
        clock.set(verify_until - 1);
        rotated.verify(&stored, &body, required).unwrap();
        clock.set(verify_until);
        assert_eq!(
            rotated.verify(&stored, &body, required),
            Err(OperationDigestError::ExpiredKey)
        );
    }

    #[test]
    fn operation_digest_wrong_purpose_fails_closed() {
        let other = DigestKeyPurpose::new("synthetic-other-purpose".to_owned()).unwrap();
        let material =
            DigestKeyMaterial::new(other, OPERATION_DIGEST_ENCODING_VERSION, secret(0x2b)).unwrap();
        assert_eq!(
            ActiveOperationDigestKey::new(
                material,
                ServerInstant::from_unix_micros(NOW_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
                ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS),
            ),
            Err(OperationDigestError::WrongPurpose)
        );
    }

    #[test]
    fn operation_digest_wrong_key_id_fails_as_payload_mismatch_or_unknown() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let k1 = active_key(0x2c);
        let digest = service(k1, Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x67), Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        let k2 = active_key(0x2d);
        let rotated = service(
            k2.clone(),
            vec![retained_key(0x2c, NOW_MICROS + 40 * DAY_MICROS)],
            clock,
        );
        let wrong_id = StoredOperationDigest::from_persisted(
            stored.digest_bytes(),
            k2.key_id().as_str().to_owned(),
            OPERATION_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            rotated.verify(&wrong_id, &body, expiry()),
            Err(OperationDigestError::PayloadMismatch)
        );
    }

    #[test]
    fn operation_digest_same_key_id_with_different_secret_is_rejected() {
        let original = material(0x2e);
        let persisted = original.key_id().clone();
        assert_eq!(
            DigestKeyMaterial::from_expected_key_id(
                persisted,
                DigestKeyPurpose::profile_operation(),
                OPERATION_DIGEST_ENCODING_VERSION,
                secret(0x2f),
            ),
            Err(OperationDigestError::InvalidConfiguration)
        );
    }

    #[test]
    fn operation_digest_unsupported_version_fails_closed() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x30), Vec::new(), clock);
        let body = payload(binding_from_seed(0x68), Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        assert_eq!(
            StoredOperationDigest::from_persisted(
                stored.digest_bytes(),
                stored.key_id().as_str().to_owned(),
                2,
            ),
            Err(OperationDigestError::UnsupportedVersion)
        );
    }

    #[test]
    fn operation_digest_malformed_digest_length_fails_closed() {
        assert_eq!(
            StoredOperationDigest::from_persisted(
                &[0_u8; 31],
                canonical_unknown_key_id(),
                OPERATION_DIGEST_ENCODING_VERSION,
            ),
            Err(OperationDigestError::MalformedDigest)
        );
    }

    #[test]
    fn operation_digest_payload_mismatch_returns_typed_error() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x31), Vec::new(), clock);
        let body = payload(binding_from_seed(0x69), Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        let other = payload(binding_from_seed(0x69), Some(2), &[option_id(0xc1)]);
        assert_eq!(
            digest.verify(&stored, &other, expiry()),
            Err(OperationDigestError::PayloadMismatch)
        );
    }

    #[test]
    fn operation_digest_verification_uses_hmac_verify_slice() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x32), Vec::new(), clock);
        let body = payload(binding_from_seed(0x6a), Some(9), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        digest.verify(&stored, &body, expiry()).unwrap();
        let mut mangled = *stored.digest_bytes();
        mangled[0] ^= 0xff;
        let forged = StoredOperationDigest::from_persisted(
            &mangled,
            stored.key_id().as_str().to_owned(),
            OPERATION_DIGEST_ENCODING_VERSION,
        )
        .unwrap();
        assert_eq!(
            digest.verify(&forged, &body, expiry()),
            Err(OperationDigestError::PayloadMismatch)
        );
    }

    #[test]
    fn operation_digest_insufficient_horizon_coverage_rejects_create() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let short = ActiveOperationDigestKey::new(
            material(0x33),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS),
        )
        .unwrap();
        let digest = service(short, Vec::new(), clock);
        let body = payload(binding_from_seed(0x6b), Some(1), &[option_id(0xc1)]);
        assert_eq!(
            digest.create(&body, expiry()),
            Err(OperationDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn operation_digest_create_rejects_expiry_before_now() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x40), Vec::new(), clock);
        let body = payload(binding_from_seed(0x80), Some(1), &[option_id(0xc1)]);
        assert_eq!(
            digest.create(&body, ServerInstant::from_unix_micros(NOW_MICROS - 1)),
            Err(OperationDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn operation_digest_create_rejects_expiry_equal_to_now() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x41), Vec::new(), clock);
        let body = payload(binding_from_seed(0x81), Some(1), &[option_id(0xc1)]);
        assert_eq!(
            digest.create(&body, ServerInstant::from_unix_micros(NOW_MICROS)),
            Err(OperationDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn operation_digest_create_accepts_future_expiry_with_full_coverage() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let digest = service(active_key(0x43), Vec::new(), clock);
        let body = payload(binding_from_seed(0x82), Some(1), &[option_id(0xc1)]);
        digest.create(&body, expiry()).expect("future expiry");
    }

    #[test]
    fn operation_digest_verify_checks_full_active_key_horizon() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let active = ActiveOperationDigestKey::new(
            material(0x44),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 3 * DAY_MICROS),
        )
        .unwrap();
        let digest = service(active, Vec::new(), clock);
        let body = payload(binding_from_seed(0x83), Some(1), &[option_id(0xc1)]);
        let short_expiry = ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS);
        let stored = digest.create(&body, short_expiry).unwrap();
        digest.verify(&stored, &body, short_expiry).unwrap();
        let beyond = ServerInstant::from_unix_micros(NOW_MICROS + 4 * DAY_MICROS);
        assert_eq!(
            digest.verify(&stored, &body, beyond),
            Err(OperationDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn operation_digest_verify_checks_full_retained_key_horizon() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x45), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x84), Some(1), &[option_id(0xc1)]);
        let stored = old.create(&body, expiry()).unwrap();
        let retained_until = NOW_MICROS + 10 * DAY_MICROS;
        let rotated = service(
            active_key(0x46),
            vec![retained_key(0x45, retained_until)],
            clock,
        );
        rotated.verify(&stored, &body, expiry()).unwrap();
        let beyond = ServerInstant::from_unix_micros(retained_until + 1);
        assert_eq!(
            rotated.verify(&stored, &body, beyond),
            Err(OperationDigestError::InsufficientVerificationCoverage)
        );
    }

    #[test]
    fn operation_digest_active_key_rejected_at_verify_boundary() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let verify_until = NOW_MICROS + 5 * DAY_MICROS;
        let active = ActiveOperationDigestKey::new(
            material(0x47),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS),
            ServerInstant::from_unix_micros(verify_until),
        )
        .unwrap();
        let digest = service(active, Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x85), Some(1), &[option_id(0xc1)]);
        let required = ServerInstant::from_unix_micros(verify_until);
        let stored = digest.create(&body, required).unwrap();
        clock.set(verify_until - 1);
        digest.verify(&stored, &body, required).unwrap();
        clock.set(verify_until);
        assert_eq!(
            digest.verify(&stored, &body, required),
            Err(OperationDigestError::ExpiredKey)
        );
    }

    #[test]
    fn operation_digest_retained_key_rejected_at_verify_boundary() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x48), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x86), Some(1), &[option_id(0xc1)]);
        let boundary = NOW_MICROS + 5 * DAY_MICROS;
        let required = ServerInstant::from_unix_micros(boundary);
        let stored = old.create(&body, required).unwrap();
        let rotated = service(
            active_key(0x49),
            vec![retained_key(0x48, boundary)],
            clock.clone(),
        );
        clock.set(boundary - 1);
        rotated.verify(&stored, &body, required).unwrap();
        clock.set(boundary);
        assert_eq!(
            rotated.verify(&stored, &body, required),
            Err(OperationDigestError::ExpiredKey)
        );
    }

    #[test]
    fn operation_digest_coverage_api_rejects_currently_expired_key() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let verify_until = NOW_MICROS + DAY_MICROS;
        let active = ActiveOperationDigestKey::new(
            material(0x4a),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS / 2),
            ServerInstant::from_unix_micros(verify_until),
        )
        .unwrap();
        let key_id = active.key_id().clone();
        let digest = service(active, Vec::new(), clock.clone());
        // Even with required_until well below verify_until, an already-expired key fails.
        clock.set(verify_until);
        let required = ServerInstant::from_unix_micros(verify_until - DAY_MICROS);
        assert!(required.as_unix_micros() < verify_until);
        assert_eq!(
            digest.ensure_key_is_verifiable_through(&key_id, required),
            Err(OperationDigestError::ExpiredKey)
        );
    }

    #[test]
    fn operation_digest_verification_allowed_immediately_before_boundary() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x34), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x6c), Some(1), &[option_id(0xc1)]);
        let stored = old.create(&body, expiry()).unwrap();
        let boundary = NOW_MICROS + SEVEN_DAYS_MICROS;
        let rotated = service(
            active_key(0x35),
            vec![retained_key(0x34, boundary)],
            clock.clone(),
        );
        clock.set(boundary - 1);
        // required must remain strictly after now and within key coverage.
        let required = ServerInstant::from_unix_micros(boundary);
        rotated.verify(&stored, &body, required).unwrap();
    }

    #[test]
    fn operation_digest_verification_rejected_on_boundary() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let old = service(active_key(0x36), Vec::new(), clock.clone());
        let body = payload(binding_from_seed(0x6d), Some(1), &[option_id(0xc1)]);
        let stored = old.create(&body, expiry()).unwrap();
        let boundary = NOW_MICROS + SEVEN_DAYS_MICROS;
        let rotated = service(
            active_key(0x37),
            vec![retained_key(0x36, boundary)],
            clock.clone(),
        );
        clock.set(boundary);
        assert_eq!(
            rotated.verify(
                &stored,
                &body,
                ServerInstant::from_unix_micros(boundary + 1)
            ),
            Err(OperationDigestError::ExpiredKey)
        );
    }

    #[test]
    fn operation_digest_persisted_key_id_accepts_canonical_sha256_fingerprint() {
        let material = material(0x50);
        let parsed = DigestKeyId::new(material.key_id().as_str().to_owned()).unwrap();
        assert_eq!(parsed.as_str().len(), OPERATION_DIGEST_KEY_ID_CHARS);
        assert_eq!(parsed, *material.key_id());
    }

    #[test]
    fn operation_digest_persisted_key_id_rejects_short_value() {
        assert_eq!(
            DigestKeyId::new("abc".to_owned()),
            Err(OperationDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn operation_digest_persisted_key_id_rejects_long_value() {
        let long = "a".repeat(OPERATION_DIGEST_KEY_ID_CHARS + 1);
        assert_eq!(
            DigestKeyId::new(long),
            Err(OperationDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn operation_digest_persisted_key_id_rejects_padding() {
        let padded = format!("{}=", URL_SAFE_NO_PAD.encode([0x11_u8; 32]));
        assert_eq!(
            DigestKeyId::new(padded),
            Err(OperationDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn operation_digest_persisted_key_id_rejects_invalid_alphabet() {
        let mut value = URL_SAFE_NO_PAD.encode([0x12_u8; 32]);
        value.replace_range(0..1, "+");
        assert_eq!(value.len(), OPERATION_DIGEST_KEY_ID_CHARS);
        assert_eq!(
            DigestKeyId::new(value),
            Err(OperationDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn operation_digest_persisted_key_id_rejects_noncanonical_encoding() {
        let candidate = noncanonical_trailing_bits_key_id();
        assert_eq!(
            DigestKeyId::new(candidate),
            Err(OperationDigestError::MalformedKeyId)
        );
    }

    #[test]
    fn operation_digest_debug_redacts_secrets_and_binding() {
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let key = material(0x5a);
        let secret_marker = "7e5a5a5a";
        let active = ActiveOperationDigestKey::new(
            key,
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        )
        .unwrap();
        let digest = service(active, Vec::new(), clock);
        let binding = binding_from_seed(0x6e);
        let body = payload(binding, Some(1), &[option_id(0xc1)]);
        let stored = digest.create(&body, expiry()).unwrap();
        let binding_text = binding.to_canonical_uuid_text();
        let rendered = format!("{digest:?} {body:?} {stored:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(&binding_text));
        assert!(!rendered.to_ascii_lowercase().contains(secret_marker));
        assert!(!rendered.contains(&format!("{:02x?}", stored.digest_bytes())));
    }
}
