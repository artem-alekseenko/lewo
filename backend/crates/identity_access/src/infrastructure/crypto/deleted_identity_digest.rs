//! Deleted-identity non-rebinding digest.
//!
//! Version 1 uses this stable byte layout:
//!
//! ```text
//! "lewo.identity-access.deleted-identity-digest\0"  (fixed domain separator)
//! 0x01                                                (encoding version)
//! issuer_len                                          (u32, big endian)
//! issuer                                              (original UTF-8 bytes)
//! subject_len                                         (u32, big endian)
//! subject                                             (original UTF-8 bytes)
//! ```
//!
//! The resulting stored value is HMAC-SHA-256. Issuer and subject are neither
//! normalized nor retained by this module.

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest as _, Sha256};
use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use crate::application::ports::ExternalIdentity;

type HmacSha256 = Hmac<Sha256>;

const DOMAIN_SEPARATOR: &[u8] = b"lewo.identity-access.deleted-identity-digest\0";
const KEY_ID_DOMAIN_SEPARATOR: &[u8] = b"lewo.identity-access.deleted-identity-digest-key-id\0";
const DELETED_IDENTITY_PURPOSE: &str = "deleted-identity-non-rebinding";
pub const DELETED_IDENTITY_DIGEST_ENCODING_VERSION: u8 = 1;
pub const DELETED_IDENTITY_DIGEST_BYTES: usize = 32;
const MINIMUM_HMAC_KEY_BYTES: usize = 32;
const MAXIMUM_HMAC_KEY_BYTES: usize = 64;
const MAXIMUM_KEY_ID_CHARS: usize = 64;
#[cfg(feature = "phase10-test-support")]
const MAXIMUM_PURPOSE_CHARS: usize = 64;
const MAXIMUM_RETAINED_KEYS: usize = 31;

/// Bounded purpose tag cryptographically bound into a key identifier.
///
/// This remains generic so `identity_access` does not model key families owned
/// by other modules.
#[derive(Clone, PartialEq, Eq)]
pub struct DigestKeyPurpose(Box<str>);

impl DigestKeyPurpose {
    #[cfg(feature = "phase10-test-support")]
    pub fn new(value: String) -> Result<Self, DeletedIdentityDigestError> {
        if value.is_empty()
            || value.chars().count() > MAXIMUM_PURPOSE_CHARS
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn deleted_identity() -> Self {
        Self(DELETED_IDENTITY_PURPOSE.into())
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
    pub fn new(value: String) -> Result<Self, DeletedIdentityDigestError> {
        if value.is_empty()
            || value.chars().count() > MAXIMUM_KEY_ID_CHARS
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
        }
        Ok(Self(value.into_boxed_str()))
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
    ) -> Result<Self, DeletedIdentityDigestError> {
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
    /// This constructor is intended for configuration containing a persisted
    /// expected key ID. Reusing an old ID with different bytes is rejected.
    #[cfg(feature = "phase10-test-support")]
    pub fn from_expected_key_id(
        expected_key_id: DigestKeyId,
        purpose: DigestKeyPurpose,
        encoding_version: u8,
        secret: Vec<u8>,
    ) -> Result<Self, DeletedIdentityDigestError> {
        validate_material(&purpose, encoding_version, &secret)?;
        let derived_key_id = derive_key_id(&purpose, encoding_version, &secret)?;
        if expected_key_id != derived_key_id {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
        }
        if !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len()) {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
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

/// The only key permitted to create new tombstone digests.
#[derive(Clone, PartialEq, Eq)]
pub struct ActiveDeletedIdentityKey(DigestKeyMaterial);

impl ActiveDeletedIdentityKey {
    pub fn new(material: DigestKeyMaterial) -> Result<Self, DeletedIdentityDigestError> {
        require_deleted_identity_purpose(&material)?;
        Ok(Self(material))
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        self.0.key_id()
    }
}

impl fmt::Debug for ActiveDeletedIdentityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveDeletedIdentityKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.0.encoding_version())
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Prior key accepted only for verification until a server-controlled instant.
#[derive(Clone, PartialEq, Eq)]
pub struct RetainedDeletedIdentityKey {
    material: DigestKeyMaterial,
    verify_until: ServerInstant,
}

impl RetainedDeletedIdentityKey {
    #[cfg(feature = "phase10-test-support")]
    pub fn new(
        material: DigestKeyMaterial,
        verify_until: ServerInstant,
    ) -> Result<Self, DeletedIdentityDigestError> {
        require_deleted_identity_purpose(&material)?;
        Ok(Self {
            material,
            verify_until,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        self.material.key_id()
    }

    #[cfg(feature = "phase10-test-support")]
    #[must_use]
    pub const fn verify_until(&self) -> ServerInstant {
        self.verify_until
    }
}

impl fmt::Debug for RetainedDeletedIdentityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetainedDeletedIdentityKey")
            .field("key_id", self.key_id())
            .field("encoding_version", &self.material.encoding_version())
            .field("verify_until", &self.verify_until)
            .field("secret", &"REDACTED")
            .finish()
    }
}

/// Validated active/retained key family.
#[derive(Clone, PartialEq, Eq)]
pub struct DeletedIdentityKeyRing {
    active: ActiveDeletedIdentityKey,
    retained: Vec<RetainedDeletedIdentityKey>,
}

impl DeletedIdentityKeyRing {
    pub fn new(
        active: ActiveDeletedIdentityKey,
        retained: Vec<RetainedDeletedIdentityKey>,
    ) -> Result<Self, DeletedIdentityDigestError> {
        if retained.len() > MAXIMUM_RETAINED_KEYS {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
        }
        if retained.iter().any(|key| key.key_id() == active.key_id()) {
            return Err(DeletedIdentityDigestError::InvalidConfiguration);
        }
        for (index, key) in retained.iter().enumerate() {
            if retained[..index]
                .iter()
                .any(|other| other.key_id() == key.key_id())
            {
                return Err(DeletedIdentityDigestError::InvalidConfiguration);
            }
        }
        Ok(Self { active, retained })
    }
}

impl fmt::Debug for DeletedIdentityKeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeletedIdentityKeyRing")
            .field("active_key_id", self.active.key_id())
            .field("retained_key_count", &self.retained.len())
            .field("key_material", &"REDACTED")
            .finish()
    }
}

/// Persistable digest artifact. Debug output never contains digest bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredDeletedIdentityDigest {
    digest: [u8; DELETED_IDENTITY_DIGEST_BYTES],
    key_id: DigestKeyId,
}

impl StoredDeletedIdentityDigest {
    pub fn from_persisted(
        digest: &[u8],
        key_id: String,
    ) -> Result<Self, DeletedIdentityDigestError> {
        let digest: [u8; DELETED_IDENTITY_DIGEST_BYTES] = digest
            .try_into()
            .map_err(|_| DeletedIdentityDigestError::MalformedDigest)?;
        Ok(Self {
            digest,
            key_id: DigestKeyId::new(key_id)?,
        })
    }

    #[must_use]
    pub const fn digest_bytes(&self) -> &[u8; DELETED_IDENTITY_DIGEST_BYTES] {
        &self.digest
    }

    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        &self.key_id
    }
}

impl fmt::Debug for StoredDeletedIdentityDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredDeletedIdentityDigest")
            .field("digest", &"REDACTED")
            .field("digest_bytes", &DELETED_IDENTITY_DIGEST_BYTES)
            .field("key_id", &self.key_id)
            .finish()
    }
}

/// One bounded digest/key candidate used by rotated-key lookup.
#[derive(Clone, PartialEq, Eq)]
pub struct DeletedIdentityDigestCandidate {
    digest: [u8; DELETED_IDENTITY_DIGEST_BYTES],
    key_id: DigestKeyId,
}

impl DeletedIdentityDigestCandidate {
    #[must_use]
    pub const fn digest_bytes(&self) -> &[u8; DELETED_IDENTITY_DIGEST_BYTES] {
        &self.digest
    }

    #[cfg(feature = "phase10-test-support")]
    #[must_use]
    pub fn key_id(&self) -> &DigestKeyId {
        &self.key_id
    }
}

impl fmt::Debug for DeletedIdentityDigestCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeletedIdentityDigestCandidate")
            .field("digest", &"REDACTED")
            .field("key_id", &self.key_id)
            .finish()
    }
}

/// HMAC service bound to a server-controlled clock.
#[derive(Clone)]
pub struct DeletedIdentityDigest {
    key_ring: DeletedIdentityKeyRing,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl DeletedIdentityDigest {
    #[must_use]
    pub fn new(
        key_ring: DeletedIdentityKeyRing,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Self {
        Self { key_ring, clock }
    }

    /// Create a stored artifact with the active key only.
    pub fn create(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<StoredDeletedIdentityDigest, DeletedIdentityDigestError> {
        let digest = sign_identity(&self.key_ring.active.0, external_identity)?;
        Ok(StoredDeletedIdentityDigest {
            digest,
            key_id: self.key_ring.active.key_id().clone(),
        })
    }

    /// Compute active and currently valid retained candidates for bounded SQL lookup.
    pub fn lookup_candidates(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<Vec<DeletedIdentityDigestCandidate>, DeletedIdentityDigestError> {
        let now = self.clock.now();
        self.lookup_candidates_at(external_identity, now)
    }

    /// Return non-secret key identifiers accepted for verification at `now`.
    ///
    /// The repository uses this bounded metadata view for request-time database
    /// coverage checks. Secret material never leaves this crypto component.
    pub(crate) fn verifiable_key_ids_at(&self, now: ServerInstant) -> Vec<String> {
        let mut key_ids = Vec::with_capacity(1 + self.key_ring.retained.len());
        key_ids.push(self.key_ring.active.key_id().as_str().to_owned());
        for key in &self.key_ring.retained {
            if now < key.verify_until {
                key_ids.push(key.key_id().as_str().to_owned());
            }
        }
        key_ids
    }

    pub(crate) fn lookup_candidates_at(
        &self,
        external_identity: &ExternalIdentity,
        now: ServerInstant,
    ) -> Result<Vec<DeletedIdentityDigestCandidate>, DeletedIdentityDigestError> {
        let mut candidates = Vec::with_capacity(1 + self.key_ring.retained.len());
        candidates.push(candidate_for(&self.key_ring.active.0, external_identity)?);
        for key in &self.key_ring.retained {
            if now < key.verify_until {
                candidates.push(candidate_for(&key.material, external_identity)?);
            }
        }
        Ok(candidates)
    }

    /// Cryptographically verify a persisted digest and exact identity binding.
    pub fn verify(
        &self,
        stored: &StoredDeletedIdentityDigest,
        external_identity: &ExternalIdentity,
    ) -> Result<(), DeletedIdentityDigestError> {
        let material = self.verification_material(stored.key_id())?;
        let message = encode_identity(external_identity, material.encoding_version())?;
        let mut mac = HmacSha256::new_from_slice(&material.secret)
            .map_err(|_| DeletedIdentityDigestError::InvalidConfiguration)?;
        mac.update(&message);
        mac.verify_slice(&stored.digest)
            .map_err(|_| DeletedIdentityDigestError::BindingMismatch)
    }

    /// Fail closed unless a key can verify through the persisted protection boundary.
    pub fn ensure_key_is_verifiable_through(
        &self,
        key_id: &str,
        required_until: ServerInstant,
    ) -> Result<(), DeletedIdentityDigestError> {
        let key_id = DigestKeyId::new(key_id.to_owned())?;
        if self.key_ring.active.key_id() == &key_id {
            return Ok(());
        }
        let retained = self
            .key_ring
            .retained
            .iter()
            .find(|key| key.key_id() == &key_id)
            .ok_or(DeletedIdentityDigestError::UnknownKeyId)?;
        if retained.verify_until < required_until {
            return Err(DeletedIdentityDigestError::ExpiredRetainedKey);
        }
        Ok(())
    }

    #[must_use]
    pub(crate) fn now(&self) -> ServerInstant {
        self.clock.now()
    }

    fn verification_material(
        &self,
        key_id: &DigestKeyId,
    ) -> Result<&DigestKeyMaterial, DeletedIdentityDigestError> {
        if self.key_ring.active.key_id() == key_id {
            return Ok(&self.key_ring.active.0);
        }
        let retained = self
            .key_ring
            .retained
            .iter()
            .find(|key| key.key_id() == key_id)
            .ok_or(DeletedIdentityDigestError::UnknownKeyId)?;
        if self.clock.now() >= retained.verify_until {
            return Err(DeletedIdentityDigestError::ExpiredRetainedKey);
        }
        Ok(&retained.material)
    }
}

impl fmt::Debug for DeletedIdentityDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeletedIdentityDigest")
            .field("key_ring", &self.key_ring)
            .field("clock", &"ServerClock")
            .finish()
    }
}

/// Bounded crypto/configuration failures without identity or key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeletedIdentityDigestError {
    #[error("deleted-identity digest configuration is invalid")]
    InvalidConfiguration,
    #[error("key purpose is not deleted-identity digest")]
    WrongPurpose,
    #[error("persisted digest key identifier is unknown")]
    UnknownKeyId,
    #[error("retained digest key has expired")]
    ExpiredRetainedKey,
    #[error("persisted digest is malformed")]
    MalformedDigest,
    #[error("deleted-identity binding does not match")]
    BindingMismatch,
}

fn require_deleted_identity_purpose(
    material: &DigestKeyMaterial,
) -> Result<(), DeletedIdentityDigestError> {
    if material.purpose().as_str() != DELETED_IDENTITY_PURPOSE {
        return Err(DeletedIdentityDigestError::WrongPurpose);
    }
    Ok(())
}

fn candidate_for(
    material: &DigestKeyMaterial,
    external_identity: &ExternalIdentity,
) -> Result<DeletedIdentityDigestCandidate, DeletedIdentityDigestError> {
    Ok(DeletedIdentityDigestCandidate {
        digest: sign_identity(material, external_identity)?,
        key_id: material.key_id.clone(),
    })
}

fn sign_identity(
    material: &DigestKeyMaterial,
    external_identity: &ExternalIdentity,
) -> Result<[u8; DELETED_IDENTITY_DIGEST_BYTES], DeletedIdentityDigestError> {
    require_deleted_identity_purpose(material)?;
    let message = encode_identity(external_identity, material.encoding_version())?;
    let mut mac = HmacSha256::new_from_slice(&material.secret)
        .map_err(|_| DeletedIdentityDigestError::InvalidConfiguration)?;
    mac.update(&message);
    Ok(mac.finalize().into_bytes().into())
}

fn validate_material(
    purpose: &DigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<(), DeletedIdentityDigestError> {
    if purpose.as_str().is_empty()
        || encoding_version != DELETED_IDENTITY_DIGEST_ENCODING_VERSION
        || !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len())
    {
        return Err(DeletedIdentityDigestError::InvalidConfiguration);
    }
    Ok(())
}

fn derive_key_id(
    purpose: &DigestKeyPurpose,
    encoding_version: u8,
    secret: &[u8],
) -> Result<DigestKeyId, DeletedIdentityDigestError> {
    let purpose_bytes = purpose.as_str().as_bytes();
    let purpose_len = u16::try_from(purpose_bytes.len())
        .map_err(|_| DeletedIdentityDigestError::InvalidConfiguration)?;
    let mut hasher = Sha256::new();
    hasher.update(KEY_ID_DOMAIN_SEPARATOR);
    hasher.update(purpose_len.to_be_bytes());
    hasher.update(purpose_bytes);
    hasher.update([encoding_version]);
    hasher.update(secret);
    DigestKeyId::new(URL_SAFE_NO_PAD.encode(hasher.finalize()))
}

fn encode_identity(
    external_identity: &ExternalIdentity,
    encoding_version: u8,
) -> Result<Vec<u8>, DeletedIdentityDigestError> {
    if encoding_version != DELETED_IDENTITY_DIGEST_ENCODING_VERSION {
        return Err(DeletedIdentityDigestError::InvalidConfiguration);
    }
    let issuer = external_identity.issuer().as_str().as_bytes();
    let subject = external_identity.subject().as_str().as_bytes();
    let issuer_len = u32::try_from(issuer.len())
        .map_err(|_| DeletedIdentityDigestError::InvalidConfiguration)?;
    let subject_len = u32::try_from(subject.len())
        .map_err(|_| DeletedIdentityDigestError::InvalidConfiguration)?;
    let mut encoded =
        Vec::with_capacity(DOMAIN_SEPARATOR.len() + 1 + 4 + issuer.len() + 4 + subject.len());
    encoded.extend_from_slice(DOMAIN_SEPARATOR);
    encoded.push(encoding_version);
    encoded.extend_from_slice(&issuer_len.to_be_bytes());
    encoded.extend_from_slice(issuer);
    encoded.extend_from_slice(&subject_len.to_be_bytes());
    encoded.extend_from_slice(subject);
    Ok(encoded)
}
