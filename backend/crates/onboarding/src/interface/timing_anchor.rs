//! Module-owned construction of timing-anchor issuers without exposing crypto internals.

use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};

use super::onboarding_runtime::OnboardingRuntimeError;
use crate::application::ports::{TimingAnchorIssuer, TimingAnchorVerifier};
use crate::infrastructure::crypto::timing_anchor::{
    ActiveTimingAnchorKey, TIMING_ANCHOR_ENCODING_VERSION, TimingAnchor, TimingAnchorKeyMaterial,
    TimingAnchorKeyPurpose, TimingAnchorKeyRing,
};

const MICROS_PER_SECOND: i64 = 1_000_000;
const DAY_MICROS: i64 = 86_400 * MICROS_PER_SECOND;
const NINE_DAY_MICROS: i64 = 9 * DAY_MICROS;
const ACTIVE_SIGN_WINDOW_MICROS: i64 = 30 * DAY_MICROS;

/// Construct a production timing-anchor issuer from HMAC secret bytes and a server clock.
pub fn timing_anchor_issuer_from_secret(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<Arc<dyn TimingAnchorIssuer>, OnboardingRuntimeError> {
    Ok(Arc::new(timing_anchor_from_secret(secret, clock)?))
}

/// Construct a production timing-anchor verifier from HMAC secret bytes and a server clock.
pub fn timing_anchor_verifier_from_secret(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<Arc<dyn TimingAnchorVerifier>, OnboardingRuntimeError> {
    Ok(Arc::new(timing_anchor_from_secret(secret, clock)?))
}

/// Fail closed unless purpose-separated timing-anchor HMAC material can form a signing ring.
pub fn validate_timing_anchor_key_material(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<(), OnboardingRuntimeError> {
    timing_anchor_from_secret(secret, clock).map(|_| ())
}

fn timing_anchor_from_secret(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<TimingAnchor, OnboardingRuntimeError> {
    let now_micros = clock.now().as_unix_micros();
    let sign_from = ServerInstant::from_unix_micros(
        now_micros
            .checked_sub(DAY_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let sign_until = ServerInstant::from_unix_micros(
        now_micros
            .checked_add(ACTIVE_SIGN_WINDOW_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let verify_until = ServerInstant::from_unix_micros(
        sign_until
            .as_unix_micros()
            .checked_add(NINE_DAY_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let material = TimingAnchorKeyMaterial::new(
        TimingAnchorKeyPurpose::timing_anchor(),
        TIMING_ANCHOR_ENCODING_VERSION,
        secret,
    )
    .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    let active = ActiveTimingAnchorKey::new(material, sign_from, sign_until, verify_until)
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    let ring = TimingAnchorKeyRing::new(active, Vec::new())
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    Ok(TimingAnchor::new(ring, clock))
}
