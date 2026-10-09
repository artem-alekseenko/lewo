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

/// Explicitly allowlisted provider-neutral trusted claims (FR-002).
///
/// The only additional signed claim retained after verification is the
/// `email_verified` boolean. A missing claim is treated as `false`. Email
/// addresses and other profile claims are never stored on this type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifiedTrustedClaims {
    email_verified: bool,
}

impl VerifiedTrustedClaims {
    /// Allowlisted verified-email boolean. Missing signed claims are `false`.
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
    /// Record the allowlisted verified-email boolean from a signed token.
    pub(crate) fn with_verified_email(mut self, verified: bool) -> Self {
        self.trusted_claims.email_verified = verified;
        self
    }

    /// Construct a verified principal. Trusted claims start unverified (`false`)
    /// until the Firebase adapter allowlists the signed `email_verified` boolean.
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

    /// Non-production constructor for the account-policy producer tests.
    ///
    /// Production callers must obtain this value from token verification. The only
    /// extra allowlisted claim is `email_verified` (FR-002).
    #[cfg(feature = "firebase-test-support")]
    #[must_use]
    pub fn synthetic_for_tests(
        external_identity: ExternalIdentity,
        authenticated_at: ServerInstant,
        issued_at: ServerInstant,
        email_verified: bool,
    ) -> Self {
        Self::from_verified(external_identity, authenticated_at, issued_at)
            .with_verified_email(email_verified)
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

#[cfg(test)]
mod tests {
    use super::*;
    use shared_kernel::ServerInstant;

    #[test]
    fn missing_verified_email_claim_defaults_to_false() {
        assert!(!VerifiedTrustedClaims::default().email_verified());
        assert_eq!(
            format!("{:?}", VerifiedTrustedClaims::default()),
            "VerifiedTrustedClaims { email_verified: false }"
        );
    }

    #[test]
    fn verified_principal_debug_exposes_only_the_allowlisted_boolean() {
        let identity = ExternalIdentity::from_verified(
            "https://securetoken.google.com/test-project".to_owned(),
            "subject-001".to_owned(),
        )
        .expect("bounded synthetic identity");
        let principal = VerifiedExternalPrincipal::from_verified(
            identity,
            ServerInstant::from_unix_micros(1_800_000_000_000_000),
            ServerInstant::from_unix_micros(1_800_000_000_000_000),
        )
        .with_verified_email(true);
        let debug = format!("{principal:?}");
        assert!(principal.trusted_claims().email_verified());
        assert!(debug.contains("email_verified: true"));
        assert!(!debug.contains("email:"));
        assert!(!debug.contains("disclosed-email@example.invalid"));
    }

    #[cfg(feature = "firebase-test-support")]
    #[test]
    fn synthetic_for_tests_sets_only_the_allowlisted_email_verified_boolean() {
        let identity = ExternalIdentity::synthetic_for_tests(
            "https://securetoken.google.com/test-project".to_owned(),
            "subject-001".to_owned(),
        )
        .expect("bounded synthetic identity");
        let at = ServerInstant::from_unix_micros(1_800_000_000_000_000);
        let verified =
            VerifiedExternalPrincipal::synthetic_for_tests(identity.clone(), at, at, true);
        let unverified = VerifiedExternalPrincipal::synthetic_for_tests(identity, at, at, false);
        assert!(verified.trusted_claims().email_verified());
        assert!(!unverified.trusted_claims().email_verified());
        let debug = format!("{verified:?}");
        assert!(debug.contains("email_verified: true"));
        assert!(!debug.contains("email:"));
        assert!(!debug.contains("disclosed-email@example.invalid"));
    }
}
