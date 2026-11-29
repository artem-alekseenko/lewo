//! Versioned keyed principal digest (research Storage and digest; FR-009, FR-016, SC-004).
//!
//! Canonical version-1 HMAC message:
//!
//! ```text
//! "lewo.account-policy.principal-key\0"   fixed domain separator
//! 0x01                                    encoding version
//! purpose_len                             u32 big-endian
//! purpose                                 UTF-8 "account-policy-principal-key"
//! issuer_len                              u32 big-endian
//! issuer                                  original UTF-8 bytes (not normalized)
//! subject_len                             u32 big-endian
//! subject                                 original UTF-8 bytes (not normalized)
//! ```
//!
//! The signing key is HMAC-SHA-256 of the domain separator and encoding version
//! under protected operation-digest material (purpose-separated derivation). The
//! stored form is `ap1:` plus lowercase hex of the 32-byte HMAC, matching the
//! T004 `principal_key` CHECK. Debug never contains secret bytes, the derived
//! key, issuer, subject, email, or token material.

use crate::application::PolicyError;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::fmt;

type HmacSha256 = Hmac<Sha256>;

const DOMAIN_SEPARATOR: &[u8] = b"lewo.account-policy.principal-key\0";
const PRINCIPAL_KEY_PURPOSE: &[u8] = b"account-policy-principal-key";
const ENCODING_VERSION: u8 = 1;
const STORED_VERSION_PREFIX: &str = "ap1:";
const MINIMUM_HMAC_KEY_BYTES: usize = 32;
const MAXIMUM_HMAC_KEY_BYTES: usize = 64;
const MAXIMUM_ISSUER_BYTES: usize = 512;
const MAXIMUM_SUBJECT_CHARS: usize = 128;

/// Purpose-separated length-framed issuer/subject encoder. Debug never prints keys.
#[derive(Clone)]
pub(crate) struct PrincipalDigest {
    derived_key: Vec<u8>,
}

impl PrincipalDigest {
    pub fn new(secret: Vec<u8>) -> Result<Self, PolicyError> {
        if !(MINIMUM_HMAC_KEY_BYTES..=MAXIMUM_HMAC_KEY_BYTES).contains(&secret.len()) {
            return Err(PolicyError::Unavailable);
        }
        let mut derive =
            HmacSha256::new_from_slice(&secret).map_err(|_| PolicyError::Unavailable)?;
        derive.update(DOMAIN_SEPARATOR);
        derive.update(&[ENCODING_VERSION]);
        Ok(Self {
            derived_key: derive.finalize().into_bytes().to_vec(),
        })
    }

    pub fn key(&self, issuer: &str, subject: &str) -> Result<String, PolicyError> {
        validate_identity(issuer, subject)?;
        let message = encode_binding(issuer.as_bytes(), subject.as_bytes())?;
        let mut mac =
            HmacSha256::new_from_slice(&self.derived_key).map_err(|_| PolicyError::Unavailable)?;
        mac.update(&message);
        Ok(format!(
            "{STORED_VERSION_PREFIX}{}",
            hex::encode(mac.finalize().into_bytes())
        ))
    }
}

impl fmt::Debug for PrincipalDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrincipalDigest")
            .field("derived_key", &"REDACTED")
            .field("encoding_version", &ENCODING_VERSION)
            .finish()
    }
}

fn validate_identity(issuer: &str, subject: &str) -> Result<(), PolicyError> {
    if issuer.is_empty()
        || issuer.len() > MAXIMUM_ISSUER_BYTES
        || subject.is_empty()
        || subject.chars().count() > MAXIMUM_SUBJECT_CHARS
        || issuer.chars().chain(subject.chars()).any(char::is_control)
    {
        return Err(PolicyError::InvalidRequest);
    }
    Ok(())
}

fn encode_len(len: usize) -> Result<[u8; 4], PolicyError> {
    u32::try_from(len)
        .map(u32::to_be_bytes)
        .map_err(|_| PolicyError::InvalidRequest)
}

fn encode_binding(issuer: &[u8], subject: &[u8]) -> Result<Vec<u8>, PolicyError> {
    let purpose_len = encode_len(PRINCIPAL_KEY_PURPOSE.len())?;
    let issuer_len = encode_len(issuer.len())?;
    let subject_len = encode_len(subject.len())?;
    let mut encoded = Vec::with_capacity(
        DOMAIN_SEPARATOR.len()
            + 1
            + purpose_len.len()
            + PRINCIPAL_KEY_PURPOSE.len()
            + issuer_len.len()
            + issuer.len()
            + subject_len.len()
            + subject.len(),
    );
    encoded.extend_from_slice(DOMAIN_SEPARATOR);
    encoded.push(ENCODING_VERSION);
    encoded.extend_from_slice(&purpose_len);
    encoded.extend_from_slice(PRINCIPAL_KEY_PURPOSE);
    encoded.extend_from_slice(&issuer_len);
    encoded.extend_from_slice(issuer);
    encoded.extend_from_slice(&subject_len);
    encoded.extend_from_slice(subject);
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET_A: [u8; 32] = [0x5a; 32];
    const SECRET_B: [u8; 32] = [0xa5; 32];
    const ISSUER: &str = "https://securetoken.google.com/lewo-prod";
    const SUBJECT: &str = "private-uid";
    const EMAIL: &str = "owner@example.test";

    fn digest_a() -> PrincipalDigest {
        PrincipalDigest::new(SECRET_A.to_vec()).unwrap()
    }

    fn stored_hmac(secret: &[u8], issuer: &str, subject: &str) -> String {
        let encoder = PrincipalDigest::new(secret.to_vec()).unwrap();
        encoder.key(issuer, subject).unwrap()
    }

    #[test]
    fn digest_is_versioned_keyed_and_unambiguous() {
        let a = digest_a();
        let b = PrincipalDigest::new(SECRET_B.to_vec()).unwrap();
        let key = a.key(ISSUER, SUBJECT).unwrap();
        assert_eq!(key.len(), 68);
        assert!(key.starts_with(STORED_VERSION_PREFIX));
        assert!(
            key[STORED_VERSION_PREFIX.len()..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(!key.contains(SUBJECT));
        assert!(!key.contains(ISSUER));
        assert!(!key.contains(EMAIL));
        assert_ne!(key, b.key(ISSUER, SUBJECT).unwrap());
        assert_ne!(a.key("ab", "c").unwrap(), a.key("a", "bc").unwrap());
    }

    #[test]
    fn stored_form_matches_schema_check() {
        let key = digest_a().key(ISSUER, SUBJECT).unwrap();
        let valid = key.starts_with("ap1:")
            && key.len() == 68
            && key.as_bytes()[4..]
                .iter()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        assert!(valid, "{key}");
    }

    #[test]
    fn same_inputs_are_deterministic() {
        assert_eq!(
            stored_hmac(&SECRET_A, ISSUER, SUBJECT),
            stored_hmac(&SECRET_A, ISSUER, SUBJECT)
        );
    }

    #[test]
    fn purpose_and_version_participate_in_the_mac() {
        let encoder = digest_a();
        let actual = encoder.key(ISSUER, SUBJECT).unwrap();
        let message = encode_binding(ISSUER.as_bytes(), SUBJECT.as_bytes()).unwrap();
        assert!(message.starts_with(DOMAIN_SEPARATOR));
        assert_eq!(message[DOMAIN_SEPARATOR.len()], ENCODING_VERSION);
        assert!(
            message
                .windows(PRINCIPAL_KEY_PURPOSE.len())
                .any(|window| window == PRINCIPAL_KEY_PURPOSE)
        );

        let mut without_purpose = Vec::from(DOMAIN_SEPARATOR);
        without_purpose.push(ENCODING_VERSION);
        without_purpose.extend_from_slice(&encode_len(ISSUER.len()).unwrap());
        without_purpose.extend_from_slice(ISSUER.as_bytes());
        without_purpose.extend_from_slice(&encode_len(SUBJECT.len()).unwrap());
        without_purpose.extend_from_slice(SUBJECT.as_bytes());
        let mut mac = HmacSha256::new_from_slice(&encoder.derived_key).unwrap();
        mac.update(&without_purpose);
        let omitted_purpose = format!(
            "{STORED_VERSION_PREFIX}{}",
            hex::encode(mac.finalize().into_bytes())
        );
        assert_ne!(actual, omitted_purpose);
    }

    #[test]
    fn secret_length_fails_closed() {
        assert!(matches!(
            PrincipalDigest::new(vec![0x5a; 31]),
            Err(PolicyError::Unavailable)
        ));
        assert!(matches!(
            PrincipalDigest::new(vec![0x5a; 65]),
            Err(PolicyError::Unavailable)
        ));
        assert!(PrincipalDigest::new(vec![0x5a; 32]).is_ok());
        assert!(PrincipalDigest::new(vec![0x5a; 64]).is_ok());
    }

    #[test]
    fn identity_bounds_fail_closed_without_echoing_input() {
        let encoder = digest_a();
        let oversize_issuer = "i".repeat(MAXIMUM_ISSUER_BYTES + 1);
        let oversize_subject = "s".repeat(MAXIMUM_SUBJECT_CHARS + 1);
        for (issuer, subject) in [
            ("", SUBJECT),
            (ISSUER, ""),
            (oversize_issuer.as_str(), SUBJECT),
            (ISSUER, oversize_subject.as_str()),
            ("iss\nuer", SUBJECT),
            (ISSUER, "uid\u{0000}"),
            (ISSUER, "uid with\temail"),
        ] {
            let error = encoder.key(issuer, subject).unwrap_err();
            assert!(matches!(error, PolicyError::InvalidRequest));
            let rendered = format!("{error:?} {error}");
            assert!(!rendered.contains(issuer) || issuer.is_empty());
            assert!(!rendered.contains(subject) || subject.is_empty());
            assert!(!rendered.contains(SUBJECT));
            assert!(!rendered.contains(EMAIL));
        }
    }

    #[test]
    fn debug_redacts_secrets_derived_key_and_identity() {
        let encoder = digest_a();
        let key = encoder.key(ISSUER, SUBJECT).unwrap();
        let rendered = format!("{encoder:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(ISSUER));
        assert!(!rendered.contains(EMAIL));
        assert!(!rendered.to_ascii_lowercase().contains("5a5a5a"));
        assert!(!rendered.contains(&hex::encode(&encoder.derived_key)));
        assert!(!rendered.contains(&key));
        assert!(!rendered.contains(&hex::encode(SECRET_A)));
    }
}
