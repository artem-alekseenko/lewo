//! Provider-neutral verification boundary for externally issued bearer credentials.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Maximum accepted bearer-token representation (FR-SEC-002).
pub const MAX_SECRET_BEARER_TOKEN_BYTES: usize = 16 * 1024;
/// Bound shared with the accepted identity persistence schema.
pub const MAX_EXTERNAL_ISSUER_CHARS: usize = 512;
/// Firebase UID bound selected by ADR-0004.
pub const MAX_EXTERNAL_SUBJECT_CHARS: usize = 128;

/// A validated bearer credential whose plaintext is never formatted.
#[derive(PartialEq, Eq)]
pub struct SecretBearerToken {
    plaintext: Box<str>,
}

impl SecretBearerToken {
    /// Validate and take ownership of a token without an additional clone.
    pub fn new(plaintext: String) -> Result<Self, SecretBearerTokenError> {
        validate_token_bytes(plaintext.as_bytes())?;
        Ok(Self {
            plaintext: plaintext.into_boxed_str(),
        })
    }

    /// Token bytes are available only to adapters in this crate.
    pub(crate) fn expose_to_verifier(&self) -> &[u8] {
        self.plaintext.as_bytes()
    }
}

impl fmt::Debug for SecretBearerToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBearerToken(REDACTED)")
    }
}

/// Bounded bearer-token validation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SecretBearerTokenError {
    #[error("bearer credential is empty")]
    Empty,
    #[error("bearer credential contains forbidden whitespace or control characters")]
    ForbiddenCharacter,
    #[error("bearer credential exceeds the accepted size")]
    TooLarge,
}

fn validate_token_bytes(bytes: &[u8]) -> Result<(), SecretBearerTokenError> {
    if bytes.is_empty() {
        return Err(SecretBearerTokenError::Empty);
    }
    if bytes.len() > MAX_SECRET_BEARER_TOKEN_BYTES {
        return Err(SecretBearerTokenError::TooLarge);
    }
    if bytes
        .iter()
        .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(SecretBearerTokenError::ForbiddenCharacter);
    }
    Ok(())
}

/// Exact verified external issuer.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalIssuer(Box<str>);

impl ExternalIssuer {
    pub(crate) fn from_verified(value: String) -> Result<Self, ExternalIdentityValueError> {
        validate_identity_value(&value, MAX_EXTERNAL_ISSUER_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    /// Exact provider value; callers must not normalize it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExternalIssuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExternalIssuer(VERIFIED_REDACTED)")
    }
}

/// Exact verified external subject.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalSubject(Box<str>);

impl ExternalSubject {
    pub(crate) fn from_verified(value: String) -> Result<Self, ExternalIdentityValueError> {
        validate_identity_value(&value, MAX_EXTERNAL_SUBJECT_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    /// Exact provider value for the later mapping boundary; never log this value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExternalSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExternalSubject(VERIFIED_REDACTED)")
    }
}

fn validate_identity_value(
    value: &str,
    max_chars: usize,
) -> Result<(), ExternalIdentityValueError> {
    if value.is_empty() {
        return Err(ExternalIdentityValueError::Empty);
    }
    if value.chars().count() > max_chars {
        return Err(ExternalIdentityValueError::TooLong);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum ExternalIdentityValueError {
    #[error("verified identity value is empty")]
    Empty,
    #[error("verified identity value exceeds its accepted bound")]
    TooLong,
}

/// Canonical mapping identity: the exact issuer-subject pair.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalIdentity {
    issuer: ExternalIssuer,
    subject: ExternalSubject,
}

impl ExternalIdentity {
    pub(crate) fn from_verified(
        issuer: String,
        subject: String,
    ) -> Result<Self, ExternalIdentityValueError> {
        Ok(Self {
            issuer: ExternalIssuer::from_verified(issuer)?,
            subject: ExternalSubject::from_verified(subject)?,
        })
    }

    /// Construct a bounded synthetic identity for non-production tests.
    ///
    /// Production callers must obtain this value from [`VerifiedExternalPrincipal`].
    #[cfg(feature = "firebase-test-support")]
    pub fn synthetic_for_tests(
        issuer: String,
        subject: String,
    ) -> Result<Self, SyntheticExternalIdentityError> {
        Self::from_verified(issuer, subject).map_err(|_| SyntheticExternalIdentityError)
    }

    #[must_use]
    pub fn issuer(&self) -> &ExternalIssuer {
        &self.issuer
    }

    #[must_use]
    pub fn subject(&self) -> &ExternalSubject {
        &self.subject
    }
}

/// Invalid synthetic external identity used by the non-production test seam.
#[cfg(feature = "firebase-test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("synthetic external identity is invalid")]
pub struct SyntheticExternalIdentityError;

impl fmt::Debug for ExternalIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalIdentity")
            .field("issuer", &"VERIFIED_REDACTED")
            .field("subject", &"VERIFIED_REDACTED")
            .finish()
    }
}

/// Explicitly allowlisted provider-neutral trusted claims.
///
/// The accepted Phase 9 design currently allowlists no additional claims beyond the
/// authentication and issued times represented directly on the principal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifiedTrustedClaims {
    _sealed: (),
}

/// Fully verified external principal and bounded authentication evidence.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedExternalPrincipal {
    external_identity: ExternalIdentity,
    authenticated_at: ServerInstant,
    issued_at: ServerInstant,
    trusted_claims: VerifiedTrustedClaims,
}

impl VerifiedExternalPrincipal {
    pub(crate) fn from_verified(
        external_identity: ExternalIdentity,
        authenticated_at: ServerInstant,
        issued_at: ServerInstant,
    ) -> Self {
        Self {
            external_identity,
            authenticated_at,
            issued_at,
            trusted_claims: VerifiedTrustedClaims::default(),
        }
    }

    #[must_use]
    pub fn external_identity(&self) -> &ExternalIdentity {
        &self.external_identity
    }

    #[must_use]
    pub const fn authenticated_at(&self) -> ServerInstant {
        self.authenticated_at
    }

    #[must_use]
    pub const fn issued_at(&self) -> ServerInstant {
        self.issued_at
    }

    #[must_use]
    pub const fn trusted_claims(&self) -> &VerifiedTrustedClaims {
        &self.trusted_claims
    }
}

impl fmt::Debug for VerifiedExternalPrincipal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedExternalPrincipal")
            .field("external_identity", &self.external_identity)
            .field("authenticated_at", &self.authenticated_at)
            .field("issued_at", &self.issued_at)
            .field("trusted_claims", &self.trusted_claims)
            .finish()
    }
}

/// Provider-neutral authentication outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExternalTokenVerificationError {
    #[error("external credential has expired")]
    ExpiredCredential,
    #[error("external credential is invalid")]
    InvalidCredential,
    #[error("external authentication trust is unavailable")]
    Unavailable,
}

/// Verifies an externally issued bearer credential without exposing provider types.
#[async_trait]
pub trait ExternalTokenVerifier: Send + Sync + fmt::Debug {
    async fn verify(
        &self,
        token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError>;
}
