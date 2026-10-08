//! Provider-neutral verification boundary for externally issued bearer credentials.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

// Canonical external-identity value objects now live in the domain layer; these
// re-exports preserve the accepted `application::ports` public surface.
#[cfg(feature = "firebase-test-support")]
pub use crate::domain::external_identity::SyntheticExternalIdentityError;
pub use crate::domain::external_identity::{
    ExternalIdentity, ExternalIssuer, ExternalSubject, MAX_EXTERNAL_ISSUER_CHARS,
    MAX_EXTERNAL_SUBJECT_CHARS,
};

/// Maximum accepted bearer-token representation (FR-SEC-002).
pub const MAX_SECRET_BEARER_TOKEN_BYTES: usize = 16 * 1024;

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

/// Explicitly allowlisted provider-neutral trusted claims.
///
/// The accepted Phase 9 design currently allowlists no additional claims beyond the
/// authentication and issued times represented directly on the principal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifiedTrustedClaims {
    email_verified: bool,
}

impl VerifiedTrustedClaims {
    #[must_use]
    pub const fn email_verified(&self) -> bool {
        self.email_verified
    }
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
    pub(crate) fn with_verified_email(mut self, verified: bool) -> Self {
        self.trusted_claims.email_verified = verified;
        self
    }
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
