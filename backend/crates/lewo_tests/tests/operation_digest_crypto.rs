//! T118 profile-operation digest crypto acceptance (FR-OFF-002/004/011, ADR-0005, ADR-0007).
//!
//! Git-bound target: `backend/crates/lewo_tests/tests/operation_digest_crypto.rs`.
//! Quickstart/Cargo filter: leaf names begin with `operation_replay_`.
//!
//! Covers rotation, expired-key, wrong-purpose, wrong-key-ID, seven-day key-horizon
//! coverage, and raw `AccountBindingId` byte inclusion for the profile-operation key
//! family only. Neighboring key families (deleted-identity, timing-anchor, Firebase)
//! are used only as rejected foreign purposes. Persistence/replay HTTP behavior remains
//! T114; resurrection remains T115.
//!
//! Infrastructure crypto is crate-private (`pub(crate)` after T101). This suite compiles
//! the exact T096 source, matching the T098 repository seam, so the tests exercise the
//! same HMAC layout the operation repository persists.

use std::sync::Arc;

use anyhow::Result;
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use shared_kernel::{AccountBindingId, ServerInstant};
use test_support::ControllableClock;

mod domain {
    pub(crate) mod catalogue {
        pub(crate) use language_profile::domain::catalogue::LanguageOptionId;
    }
}

#[path = "../../language_profile/src/infrastructure/crypto/operation_digest.rs"]
#[allow(dead_code)] // Exact T096 source; this suite exercises the key-ring/verify surface.
mod operation_digest;

use language_profile::domain::catalogue::LanguageOptionId;
use operation_digest::{
    ActiveOperationDigestKey, CanonicalOperationPayload, DigestKeyId, DigestKeyMaterial,
    DigestKeyPurpose, OPERATION_DIGEST_BYTES, OPERATION_DIGEST_ENCODING_VERSION, OperationDigest,
    OperationDigestError, OperationDigestKeyRing, RetainedOperationDigestKey,
    StoredOperationDigest,
};

const NOW_MICROS: i64 = 1_700_000_000_000_000;
const DAY_MICROS: i64 = 86_400_000_000;
const SEVEN_DAYS_MICROS: i64 = 7 * DAY_MICROS;
const DOMAIN_SEPARATOR: &[u8] = b"lewo.language-profile.profile-operation-digest\0";

fn uuid_v4(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn option_id(seed: u8) -> LanguageOptionId {
    LanguageOptionId::parse(&uuid_text(&uuid_v4(seed))).expect("synthetic language option")
}

fn binding(seed: u8) -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_v4(seed)).expect("synthetic binding")
}

fn secret(seed: u8) -> Vec<u8> {
    let mut bytes = vec![seed; 32];
    bytes[0] = 0x7e;
    bytes
}

fn material(seed: u8) -> DigestKeyMaterial {
    DigestKeyMaterial::new(
        DigestKeyPurpose::profile_operation(),
        OPERATION_DIGEST_ENCODING_VERSION,
        secret(seed),
    )
    .expect("profile-operation material")
}

fn active_key(seed: u8) -> ActiveOperationDigestKey {
    ActiveOperationDigestKey::new(
        material(seed),
        ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
    )
    .expect("active profile-operation key")
}

fn retained_key(seed: u8, verify_until: i64) -> RetainedOperationDigestKey {
    RetainedOperationDigestKey::new(
        material(seed),
        ServerInstant::from_unix_micros(verify_until),
    )
    .expect("retained profile-operation key")
}

fn service(
    active: ActiveOperationDigestKey,
    retained: Vec<RetainedOperationDigestKey>,
    clock: Arc<ControllableClock>,
) -> OperationDigest {
    OperationDigest::new(
        OperationDigestKeyRing::new(active, retained).expect("profile-operation key ring"),
        clock,
    )
}

fn payload(account_binding: AccountBindingId) -> CanonicalOperationPayload {
    CanonicalOperationPayload::new(
        account_binding,
        Some(1),
        option_id(0xa1),
        option_id(0xb2),
        [option_id(0xc1)],
    )
    .expect("canonical payload")
}

fn seven_day_expiry() -> ServerInstant {
    ServerInstant::from_unix_micros(NOW_MICROS + SEVEN_DAYS_MICROS)
}

fn encode_documented_layout(body: &CanonicalOperationPayload) -> Vec<u8> {
    let targets = body.target_option_ids();
    let mut encoded = Vec::with_capacity(
        DOMAIN_SEPARATOR.len() + 1 + 16 + 1 + 8 + 16 + 16 + 4 + targets.len() * 16,
    );
    encoded.extend_from_slice(DOMAIN_SEPARATOR);
    encoded.push(OPERATION_DIGEST_ENCODING_VERSION);
    encoded.extend_from_slice(body.account_binding_id().as_uuid_bytes());
    encoded.push(0x01);
    encoded.extend_from_slice(&u64::from(body.observed_version().expect("observed")).to_be_bytes());
    encoded.extend_from_slice(body.native_option_id().as_bytes());
    encoded.extend_from_slice(body.learning_option_id().as_bytes());
    encoded.extend_from_slice(
        &u32::try_from(targets.len())
            .expect("target count fits u32")
            .to_be_bytes(),
    );
    for target in targets {
        encoded.extend_from_slice(target.as_bytes());
    }
    encoded
}

fn hmac_sha256(secret_bytes: &[u8], message: &[u8]) -> [u8; OPERATION_DIGEST_BYTES] {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret_bytes).expect("hmac key length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

fn canonical_unknown_key_id() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0xab_u8; 32])
}

#[test]
fn operation_replay_rotated_retained_profile_operation_key_still_verifies() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let old_active = active_key(0x21);
    let old_key_id = old_active.key_id().as_str().to_owned();
    let original = service(old_active, Vec::new(), Arc::clone(&clock));
    let body = payload(binding(0x31));
    let stored = original.create(&body, seven_day_expiry())?;

    let new_active = active_key(0x22);
    let new_key_id = new_active.key_id().as_str().to_owned();
    let rotated = service(
        new_active,
        vec![retained_key(0x21, NOW_MICROS + 40 * DAY_MICROS)],
        Arc::clone(&clock),
    );
    rotated.verify(&stored, &body, seven_day_expiry())?;

    let created_after_rotation = rotated.create(&body, seven_day_expiry())?;
    assert_eq!(created_after_rotation.key_id().as_str(), new_key_id);
    assert_ne!(created_after_rotation.key_id().as_str(), old_key_id);
    assert_eq!(stored.key_id().as_str(), old_key_id);
    assert_ne!(
        created_after_rotation.digest_bytes(),
        stored.digest_bytes(),
        "retained keys must not create; new artifacts use the active key"
    );
    Ok(())
}

#[test]
fn operation_replay_expired_key_fails_closed_at_verify_boundary() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let original = service(active_key(0x23), Vec::new(), Arc::clone(&clock));
    let body = payload(binding(0x32));
    let verify_until = NOW_MICROS + SEVEN_DAYS_MICROS;
    let required = ServerInstant::from_unix_micros(verify_until);
    let stored = original.create(&body, required)?;
    let rotated = service(
        active_key(0x24),
        vec![retained_key(0x23, verify_until)],
        Arc::clone(&clock),
    );

    clock.set_unix_micros(verify_until - 1);
    rotated.verify(&stored, &body, required)?;
    clock.set_unix_micros(verify_until);
    assert_eq!(
        rotated.verify(&stored, &body, required),
        Err(OperationDigestError::ExpiredKey)
    );
    Ok(())
}

#[test]
fn operation_replay_wrong_purpose_key_cannot_join_profile_operation_ring() -> Result<()> {
    let foreign = DigestKeyPurpose::new("deleted-identity-digest".to_owned())?;
    let foreign_material =
        DigestKeyMaterial::new(foreign, OPERATION_DIGEST_ENCODING_VERSION, secret(0x25))?;
    assert_ne!(
        foreign_material.purpose().as_str(),
        DigestKeyPurpose::profile_operation().as_str()
    );
    assert_eq!(
        ActiveOperationDigestKey::new(
            foreign_material.clone(),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(OperationDigestError::WrongPurpose)
    );
    assert_eq!(
        RetainedOperationDigestKey::new(
            foreign_material,
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(OperationDigestError::WrongPurpose)
    );

    let timing = DigestKeyPurpose::new("lewo-onboarding-time-anchor".to_owned())?;
    let timing_material =
        DigestKeyMaterial::new(timing, OPERATION_DIGEST_ENCODING_VERSION, secret(0x26))?;
    assert_eq!(
        ActiveOperationDigestKey::new(
            timing_material,
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(OperationDigestError::WrongPurpose)
    );
    Ok(())
}

#[test]
fn operation_replay_wrong_key_id_fails_closed() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let original = service(active_key(0x27), Vec::new(), Arc::clone(&clock));
    let body = payload(binding(0x33));
    let stored = original.create(&body, seven_day_expiry())?;

    let unknown = DigestKeyId::new(canonical_unknown_key_id())?;
    let forged_unknown = StoredOperationDigest::from_persisted(
        stored.digest_bytes(),
        unknown.as_str().to_owned(),
        OPERATION_DIGEST_ENCODING_VERSION,
    )?;
    assert_eq!(
        original.verify(&forged_unknown, &body, seven_day_expiry()),
        Err(OperationDigestError::UnknownKey)
    );

    let other_active = active_key(0x28);
    let other_id = other_active.key_id().as_str().to_owned();
    let rotated = service(
        other_active,
        vec![retained_key(0x27, NOW_MICROS + 40 * DAY_MICROS)],
        clock,
    );
    let swapped = StoredOperationDigest::from_persisted(
        stored.digest_bytes(),
        other_id,
        OPERATION_DIGEST_ENCODING_VERSION,
    )?;
    assert_eq!(
        rotated.verify(&swapped, &body, seven_day_expiry()),
        Err(OperationDigestError::PayloadMismatch)
    );

    let persisted = material(0x27).key_id().clone();
    assert_eq!(
        DigestKeyMaterial::from_expected_key_id(
            persisted,
            DigestKeyPurpose::profile_operation(),
            OPERATION_DIGEST_ENCODING_VERSION,
            secret(0x29),
        ),
        Err(OperationDigestError::InvalidConfiguration)
    );
    Ok(())
}

#[test]
fn operation_replay_key_horizon_must_cover_seven_day_operation_lifetime() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let covering = service(active_key(0x2a), Vec::new(), Arc::clone(&clock));
    let body = payload(binding(0x34));
    let stored = covering.create(&body, seven_day_expiry())?;
    covering.verify(&stored, &body, seven_day_expiry())?;

    let short = ActiveOperationDigestKey::new(
        material(0x2b),
        ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 2 * DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 3 * DAY_MICROS),
    )?;
    let insufficient = service(short, Vec::new(), Arc::clone(&clock));
    assert_eq!(
        insufficient.create(&body, seven_day_expiry()),
        Err(OperationDigestError::InsufficientVerificationCoverage)
    );

    let retained_until = NOW_MICROS + 5 * DAY_MICROS;
    let original = service(active_key(0x2c), Vec::new(), Arc::clone(&clock));
    let issued = original.create(&body, seven_day_expiry())?;
    let rotated = service(
        active_key(0x2d),
        vec![retained_key(0x2c, retained_until)],
        clock,
    );
    assert_eq!(
        rotated.verify(&issued, &body, seven_day_expiry()),
        Err(OperationDigestError::InsufficientVerificationCoverage),
        "a retained key that expires before the seven-day operation lifetime must fail closed"
    );
    Ok(())
}

#[test]
fn operation_replay_binding_bytes_participate_in_canonical_digest() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x2e), Vec::new(), clock);
    let left_binding = binding(0x41);
    let mut right_bytes = *left_binding.as_uuid_bytes();
    right_bytes[15] ^= 0x01;
    right_bytes[6] = (right_bytes[6] & 0x0f) | 0x40;
    right_bytes[8] = (right_bytes[8] & 0x3f) | 0x80;
    let right_binding = AccountBindingId::try_from_persisted_uuid_bytes(right_bytes)
        .expect("flipped binding remains UUIDv4");

    let left_body = payload(left_binding);
    let right_body = payload(right_binding);
    let left = digest.create(&left_body, seven_day_expiry())?;
    let right = digest.create(&right_body, seven_day_expiry())?;
    assert_ne!(left.digest_bytes(), right.digest_bytes());
    digest.verify(&left, &left_body, seven_day_expiry())?;
    assert_eq!(
        digest.verify(&left, &right_body, seven_day_expiry()),
        Err(OperationDigestError::PayloadMismatch)
    );

    let message = encode_documented_layout(&left_body);
    assert!(message.starts_with(DOMAIN_SEPARATOR));
    let binding_offset = DOMAIN_SEPARATOR.len() + 1;
    assert_eq!(
        &message[binding_offset..binding_offset + 16],
        left_binding.as_uuid_bytes(),
        "version-1 layout includes the raw 16-byte AccountBindingId"
    );
    assert_eq!(
        hmac_sha256(&secret(0x2e), &message),
        *left.digest_bytes(),
        "HMAC-SHA-256 over the documented layout must match the stored digest"
    );

    let rendered = format!("{left_body:?}");
    assert!(!rendered.contains(&left_binding.to_canonical_uuid_text()));
    assert!(!rendered.contains("ProductUserId"));
    Ok(())
}
