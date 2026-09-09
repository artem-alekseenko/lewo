//! Exact-bearer test verifier for non-production guided e2e (T222).
//!
//! Production composition must not construct this type (RV-SEC-010). The guided
//! process selects it only through an explicit `LEWO_GUIDED_AUTH_COMPOSITION=test`
//! request; the default Firebase verifier path is unchanged and still performs
//! ADR-0004 RS256/certificate verification.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ServerClock;
use thiserror::Error;

use crate::application::ports::{
    ExternalIdentity, ExternalTokenVerificationError, ExternalTokenVerifier, SecretBearerToken,
    SecretBearerTokenError, VerifiedExternalPrincipal,
};

/// Bounded construction failure. Messages never echo bearer or identity values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExactBearerTestVerifierError {
    #[error("exact-bearer test verifier settings are invalid")]
    InvalidSettings,
}

/// Maps one caller-supplied synthetic bearer to one verified issuer/subject pair.
pub struct ExactBearerTestVerifier {
    expected: Box<str>,
    identity: ExternalIdentity,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl ExactBearerTestVerifier {
    /// Construct a fail-closed exact-match verifier.
    ///
    /// The bearer must satisfy the same size/character rules as production
    /// [`SecretBearerToken`]. Issuer and subject must be non-empty verified
    /// identity values. This adapter does not fetch certificates or skip
    /// signature checks on the production Firebase verifier.
    pub fn new(
        expected_bearer: String,
        issuer: String,
        subject: String,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Result<Self, ExactBearerTestVerifierError> {
        SecretBearerToken::new(expected_bearer.clone()).map_err(map_token_error)?;
        let identity = ExternalIdentity::from_verified(issuer, subject)
            .map_err(|_| ExactBearerTestVerifierError::InvalidSettings)?;
        Ok(Self {
            expected: expected_bearer.into_boxed_str(),
            identity,
            clock,
        })
    }

    /// Exact issuer/subject this verifier emits for a matching bearer.
    #[must_use]
    pub fn external_identity(&self) -> &ExternalIdentity {
        &self.identity
    }
}

impl fmt::Debug for ExactBearerTestVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExactBearerTestVerifier")
            .field("expected_bearer", &"REDACTED")
            .field("identity", &self.identity)
            .field("clock", &"ServerClock")
            .finish()
    }
}

#[async_trait]
impl ExternalTokenVerifier for ExactBearerTestVerifier {
    async fn verify(
        &self,
        token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        if token.expose_to_verifier() != self.expected.as_bytes() {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }
        let at = self.clock.now();
        Ok(VerifiedExternalPrincipal::from_verified(
            self.identity.clone(),
            at,
            at,
        ))
    }
}

fn map_token_error(error: SecretBearerTokenError) -> ExactBearerTestVerifierError {
    match error {
        SecretBearerTokenError::Empty
        | SecretBearerTokenError::ForbiddenCharacter
        | SecretBearerTokenError::TooLarge => ExactBearerTestVerifierError::InvalidSettings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared_kernel::ServerInstant;

    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    fn clock() -> Arc<dyn ServerClock + Send + Sync> {
        Arc::new(FixedClock(ServerInstant::from_unix_micros(
            1_800_000_000_000_000,
        )))
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("current-thread runtime")
    }

    #[test]
    fn matching_bearer_yields_verified_principal() {
        let verifier = ExactBearerTestVerifier::new(
            "fake-id-token".to_owned(),
            "https://securetoken.google.com/demo-project".to_owned(),
            "e2e-onboarding-online".to_owned(),
            clock(),
        )
        .expect("valid test verifier");
        let token = SecretBearerToken::new("fake-id-token".to_owned()).expect("token");
        let principal = runtime().block_on(verifier.verify(&token)).expect("match");
        assert_eq!(
            principal.external_identity().issuer().as_str(),
            "https://securetoken.google.com/demo-project"
        );
        assert_eq!(
            principal.external_identity().subject().as_str(),
            "e2e-onboarding-online"
        );
        assert_eq!(
            verifier.external_identity().issuer().as_str(),
            "https://securetoken.google.com/demo-project"
        );
        assert_eq!(
            verifier.external_identity().subject().as_str(),
            "e2e-onboarding-online"
        );
        let display = format!("{verifier:?}");
        assert!(!display.contains("fake-id-token"));
        assert!(!display.contains("e2e-onboarding-online"));
    }

    #[test]
    fn mismatched_bearer_is_invalid() {
        let verifier = ExactBearerTestVerifier::new(
            "fake-id-token".to_owned(),
            "https://securetoken.google.com/demo-project".to_owned(),
            "e2e-onboarding-online".to_owned(),
            clock(),
        )
        .expect("valid test verifier");
        let token = SecretBearerToken::new("other-token".to_owned()).expect("token");
        let error = runtime()
            .block_on(verifier.verify(&token))
            .expect_err("mismatch");
        assert_eq!(error, ExternalTokenVerificationError::InvalidCredential);
    }

    #[test]
    fn empty_bearer_is_rejected_at_construction() {
        let error = ExactBearerTestVerifier::new(
            String::new(),
            "https://securetoken.google.com/demo-project".to_owned(),
            "e2e-onboarding-online".to_owned(),
            clock(),
        )
        .expect_err("empty");
        assert_eq!(error, ExactBearerTestVerifierError::InvalidSettings);
    }
}
