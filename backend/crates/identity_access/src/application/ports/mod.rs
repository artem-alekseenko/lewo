//! Application ports for `identity_access`.
//!
//! Provider-neutral ports are defined here; infrastructure types never enter their
//! signatures.

pub mod external_token_verifier;

pub use external_token_verifier::{
    ExternalIdentity, ExternalIssuer, ExternalSubject, ExternalTokenVerificationError,
    ExternalTokenVerifier, MAX_EXTERNAL_ISSUER_CHARS, MAX_EXTERNAL_SUBJECT_CHARS,
    MAX_SECRET_BEARER_TOKEN_BYTES, SecretBearerToken, SecretBearerTokenError,
    VerifiedExternalPrincipal, VerifiedTrustedClaims,
};
