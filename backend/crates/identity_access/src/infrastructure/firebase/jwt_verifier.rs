//! Strict local Firebase RS256 token verification.
//!
//! Network refresh and cache concurrency belong to `certificate_cache`, not this module.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, Validation, decode, decode_header};
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use shared_kernel::{ServerClock, ServerInstant};

use crate::application::ports::{
    ExternalIdentity, ExternalTokenVerificationError, ExternalTokenVerifier,
    MAX_EXTERNAL_SUBJECT_CHARS, MAX_SECRET_BEARER_TOKEN_BYTES, SecretBearerToken,
    VerifiedExternalPrincipal,
};
use crate::interface::firebase_verifier::FirebaseVerifierBuildError;

use super::certificate_cache::{FirebaseSigningKeySource, SigningKeyResolutionError};

const MAX_PROTECTED_HEADER_SEGMENT_BYTES: usize = 4 * 1024;
const MAX_PAYLOAD_SEGMENT_BYTES: usize = 12 * 1024;
const MAX_KEY_ID_BYTES: usize = 128;
const MICROS_PER_SECOND: i64 = 1_000_000;
const PROTECTED_HEADER_SECURITY_FIELDS: &[&str] = &["alg", "kid"];
const PAYLOAD_SECURITY_FIELDS: &[&str] = &[
    "iss",
    "aud",
    "sub",
    "exp",
    "iat",
    "auth_time",
    "nbf",
    "email_verified",
];

pub(super) struct FirebaseJwtVerifier {
    project_id: Box<str>,
    issuer: Box<str>,
    signing_keys: Arc<dyn FirebaseSigningKeySource>,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl FirebaseJwtVerifier {
    pub(super) fn new(
        project_id: &str,
        issuer: &str,
        signing_keys: Arc<dyn FirebaseSigningKeySource>,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Result<Self, FirebaseVerifierBuildError> {
        if project_id.is_empty() || issuer.is_empty() {
            return Err(FirebaseVerifierBuildError::InvalidSettings);
        }
        Ok(Self {
            project_id: project_id.into(),
            issuer: issuer.into(),
            signing_keys,
            clock,
        })
    }

    async fn verify_bounded(
        &self,
        token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        let token_bytes = token.expose_to_verifier();
        if token_bytes.len() > MAX_SECRET_BEARER_TOKEN_BYTES {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }

        let mut segments = token_bytes.split(|byte| *byte == b'.');
        let protected_header = segments
            .next()
            .ok_or(ExternalTokenVerificationError::InvalidCredential)?;
        let payload = segments
            .next()
            .ok_or(ExternalTokenVerificationError::InvalidCredential)?;
        let signature = segments
            .next()
            .ok_or(ExternalTokenVerificationError::InvalidCredential)?;
        if segments.next().is_some()
            || protected_header.is_empty()
            || payload.is_empty()
            || signature.is_empty()
            || protected_header.len() > MAX_PROTECTED_HEADER_SEGMENT_BYTES
            || payload.len() > MAX_PAYLOAD_SEGMENT_BYTES
        {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }

        reject_duplicate_security_fields(protected_header, PROTECTED_HEADER_SECURITY_FIELDS)?;
        reject_duplicate_security_fields(payload, PAYLOAD_SECURITY_FIELDS)?;

        let header = decode_header(token_bytes)
            .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;
        if header.alg != Algorithm::RS256 {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }
        let key_id = header
            .kid
            .as_deref()
            .filter(|key_id| {
                !key_id.is_empty()
                    && key_id.len() <= MAX_KEY_ID_BYTES
                    && !key_id
                        .bytes()
                        .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
            })
            .ok_or(ExternalTokenVerificationError::InvalidCredential)?;

        let resolved_key =
            self.signing_keys
                .resolve_key(key_id)
                .await
                .map_err(|error| match error {
                    SigningKeyResolutionError::UnknownKey => {
                        ExternalTokenVerificationError::InvalidCredential
                    }
                    SigningKeyResolutionError::Unavailable => {
                        ExternalTokenVerificationError::Unavailable
                    }
                })?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.algorithms = vec![Algorithm::RS256];
        validation.leeway = 0;
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.set_required_spec_claims(&["iss", "aud", "sub", "exp", "iat", "auth_time"]);
        validation.set_issuer(&[self.issuer.as_ref()]);
        validation.set_audience(&[self.project_id.as_ref()]);

        // `jsonwebtoken::decode` verifies the signature before deserializing and validating
        // claims. No claim value is used before this call succeeds.
        let token_data =
            decode::<FirebaseClaims>(token_bytes, resolved_key.decoding_key(), &validation)
                .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;

        self.validate_verified_claims(token_data.claims)
    }

    fn validate_verified_claims(
        &self,
        claims: FirebaseClaims,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        if claims.iss != self.issuer.as_ref() || claims.aud != self.project_id.as_ref() {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }
        if claims.sub.is_empty() || claims.sub.chars().count() > MAX_EXTERNAL_SUBJECT_CHARS {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }

        let now_micros = self.clock.now().as_unix_micros();
        let now_seconds = u64::try_from(now_micros.div_euclid(MICROS_PER_SECOND))
            .map_err(|_| ExternalTokenVerificationError::Unavailable)?;
        if claims.iat > now_seconds
            || claims.auth_time > now_seconds
            || claims
                .nbf
                .value
                .is_some_and(|not_before| not_before > now_seconds)
        {
            return Err(ExternalTokenVerificationError::InvalidCredential);
        }

        let issued_at = server_instant_from_seconds(claims.iat)?;
        let authenticated_at = server_instant_from_seconds(claims.auth_time)?;
        let external_identity = ExternalIdentity::from_verified(claims.iss, claims.sub)
            .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;

        // Expiry is classified only after signature and all other required trust claims
        // have passed, keeping the public expired result cryptographically meaningful.
        if claims.exp <= now_seconds {
            return Err(ExternalTokenVerificationError::ExpiredCredential);
        }

        Ok(
            VerifiedExternalPrincipal::from_verified(
                external_identity,
                authenticated_at,
                issued_at,
            )
            .with_verified_email(claims.email_verified),
        )
    }
}

fn reject_duplicate_security_fields(
    encoded_segment: &[u8],
    security_fields: &'static [&'static str],
) -> Result<(), ExternalTokenVerificationError> {
    let json = URL_SAFE_NO_PAD
        .decode(encoded_segment)
        .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;
    let mut deserializer = serde_json::Deserializer::from_slice(&json);
    (&mut deserializer)
        .deserialize_map(SecurityFieldVisitor { security_fields })
        .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;
    deserializer
        .end()
        .map_err(|_| ExternalTokenVerificationError::InvalidCredential)
}

struct SecurityFieldVisitor {
    security_fields: &'static [&'static str],
}

impl<'de> Visitor<'de> for SecurityFieldVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JWT JSON object without duplicate security fields")
    }

    fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
    where
        M: MapAccess<'de>,
    {
        let mut seen = 0_u16;
        while let Some(field) = access.next_key::<String>()? {
            if let Some(index) = self
                .security_fields
                .iter()
                .position(|candidate| *candidate == field)
            {
                let bit = 1_u16 << index;
                if seen & bit != 0 {
                    return Err(serde::de::Error::custom(
                        "duplicate JWT security-sensitive field",
                    ));
                }
                seen |= bit;
            }
            access.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
}

#[async_trait]
impl ExternalTokenVerifier for FirebaseJwtVerifier {
    async fn verify(
        &self,
        token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        self.verify_bounded(token).await
    }
}

impl fmt::Debug for FirebaseJwtVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseJwtVerifier")
            .field("project_id", &"REDACTED")
            .field("issuer", &"REDACTED")
            .field("signing_keys", &self.signing_keys)
            .field("clock", &"ServerClock")
            .finish()
    }
}

/// Allowlisted ID-token claims after signature verification.
///
/// `email` and other Firebase profile claims are intentionally absent so they
/// cannot be retained or disclosed (FR-002). Missing `email_verified` is `false`.
#[derive(Deserialize)]
struct FirebaseClaims {
    #[serde(default)]
    email_verified: bool,
    iss: String,
    aud: String,
    sub: String,
    exp: u64,
    iat: u64,
    auth_time: u64,
    #[serde(default, deserialize_with = "deserialize_optional_numeric_date")]
    nbf: OptionalNumericDate,
}

#[derive(Default)]
struct OptionalNumericDate {
    value: Option<u64>,
}

fn deserialize_optional_numeric_date<'de, D>(
    deserializer: D,
) -> Result<OptionalNumericDate, D::Error>
where
    D: Deserializer<'de>,
{
    u64::deserialize(deserializer).map(|value| OptionalNumericDate { value: Some(value) })
}

fn server_instant_from_seconds(
    seconds: u64,
) -> Result<ServerInstant, ExternalTokenVerificationError> {
    let micros = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| seconds.checked_mul(MICROS_PER_SECOND))
        .ok_or(ExternalTokenVerificationError::InvalidCredential)?;
    Ok(ServerInstant::from_unix_micros(micros))
}
