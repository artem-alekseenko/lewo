//! Test-only JWT/HMAC material helpers.
//!
//! Does not duplicate dependency-probe private keys into new locations.

use crate::fixtures::{FixtureLoader, probe_fixtures_root};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Deterministic HMAC key for test digests (not for production).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TestHmacKey {
    bytes: [u8; 32],
    key_id: String,
}

impl TestHmacKey {
    #[must_use]
    pub fn from_seed(seed: u8) -> Self {
        let mut bytes = [0_u8; 32];
        bytes[0] = 0x7e;
        bytes[1] = b't';
        bytes[2] = b'e';
        bytes[3] = b's';
        bytes[4] = b't';
        bytes[31] = seed;
        Self {
            bytes,
            key_id: format!("test-hmac-{seed:02x}"),
        }
    }

    #[must_use]
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }

    /// Compute HMAC-SHA-256 over `message`, returning lowercase hex.
    pub fn sign_hex(&self, message: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.bytes).expect("HMAC accepts 32-byte key");
        mac.update(message);
        hex::encode(mac.finalize().into_bytes())
    }
}

/// Load the probe JWT public PEM from the approved fixture root (read-only).
///
/// Private keys are intentionally not re-hosted under `test_support`.
pub fn load_probe_jwt_public_pem() -> Result<String, crate::fixtures::FixtureError> {
    let loader = FixtureLoader::from_repo_root()?;
    loader.read_text(probe_fixtures_root(), "jwt/public.pem")
}
