//! T168 event-digest key-family crypto acceptance (FR-EXP-010/011).
//!
//! Git-bound target: `backend/crates/lewo_tests/tests/onboarding_event_digest_crypto.rs`.
//! Quickstart/Cargo filter: leaf names begin with `onboarding_event_idempotency_`.
//!
//! Covers rotation, expired-key, wrong-purpose, wrong-key-ID, and changed-payload
//! detection for the event key family only. Neighboring key families
//! (profile-operation, deleted-identity, timing-anchor) are used only as rejected
//! foreign purposes. HTTP event idempotency remains T165; T158 persists the same
//! HMAC artifacts this suite verifies.
//!
//! Infrastructure crypto is crate-private (`pub(crate)`). This suite compiles the exact
//! T157 source, matching the T158 repository seam, so the tests exercise the same
//! HMAC layout the event repository persists.

use std::sync::Arc;

use anyhow::Result;
use base64::Engine as _;
use onboarding::application::ClientPlatform;
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId,
};
use shared_kernel::ServerInstant;
use test_support::ControllableClock;

mod application {
    pub(crate) use onboarding::application::ClientPlatform;
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::{
            ExperimentAssignmentId, ExperimentAssignmentVariant,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
        };
    }
}

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::{
            CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId,
            SemanticId,
        };
    }
}

/// `event_digest.rs` imports `super::timing_anchor::TimingAnchorId`.
/// Stub only the identifier the event-digest encoding needs; do not compile the
/// timing-anchor key family into this suite.
mod timing_anchor {
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct TimingAnchorId([u8; 16]);

    impl TimingAnchorId {
        #[must_use]
        pub const fn from_bytes(bytes: [u8; 16]) -> Self {
            Self(bytes)
        }

        #[must_use]
        pub const fn as_bytes(self) -> [u8; 16] {
            self.0
        }
    }
}

#[path = "../../onboarding/src/infrastructure/crypto/event_digest.rs"]
#[allow(dead_code)] // Exact T157 source; this suite exercises the key-ring/verify surface.
mod event_digest;

use event_digest::{
    ActiveEventDigestKey, CanonicalEventBody, CanonicalEventEnvelope, CanonicalEventPayload,
    EVENT_DIGEST_ENCODING_VERSION, EventDigest, EventDigestError, EventDigestKeyId,
    EventDigestKeyMaterial, EventDigestKeyPurpose, EventDigestKeyRing, EventRetryDetection,
    RetainedEventDigestKey, StoredEventDigest,
};

const NOW_MICROS: i64 = 1_700_000_000_000_000;
const DAY_MICROS: i64 = 86_400_000_000;

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn secret(seed: u8) -> Vec<u8> {
    let mut bytes = vec![seed; 32];
    bytes[0] = 0x7e;
    bytes
}

fn material(seed: u8) -> EventDigestKeyMaterial {
    EventDigestKeyMaterial::new(
        EventDigestKeyPurpose::event_digest(),
        EVENT_DIGEST_ENCODING_VERSION,
        secret(seed),
    )
    .expect("event-digest material")
}

fn active_key(seed: u8) -> ActiveEventDigestKey {
    ActiveEventDigestKey::new(
        material(seed),
        ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
    )
    .expect("active event-digest key")
}

fn retained_key(seed: u8, sign_until: i64, verify_until: i64) -> RetainedEventDigestKey {
    RetainedEventDigestKey::new(
        material(seed),
        ServerInstant::from_unix_micros(sign_until),
        ServerInstant::from_unix_micros(verify_until),
    )
    .expect("retained event-digest key")
}

fn service(
    active: ActiveEventDigestKey,
    retained: Vec<RetainedEventDigestKey>,
    clock: Arc<ControllableClock>,
) -> EventDigest {
    from_ring(
        EventDigestKeyRing::new(active, retained).expect("event-digest key ring"),
        clock,
    )
}

fn from_ring(ring: EventDigestKeyRing, clock: Arc<ControllableClock>) -> EventDigest {
    EventDigest::new(ring, clock)
}

fn schema() -> SchemaVersion {
    SchemaVersion::new("1").expect("schema")
}

fn envelope() -> CanonicalEventEnvelope {
    CanonicalEventEnvelope::new(
        schema(),
        ServerInstant::from_unix_micros(NOW_MICROS),
        OnboardingSessionId::from_bytes(uuid_bytes(0x11)),
        ClientPlatform::Web,
        "1.0.0",
        ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
        CorrelationId::from_bytes(uuid_bytes(0x31)),
    )
    .expect("envelope")
}

fn started_payload() -> CanonicalEventPayload {
    CanonicalEventPayload::new(
        envelope(),
        Some(OperationId::from_bytes(uuid_bytes(0x41))),
        None,
        CanonicalEventBody::OnboardingStarted,
    )
    .expect("started")
}

fn deadline() -> ServerInstant {
    EventDigest::deduplication_until(ServerInstant::from_unix_micros(NOW_MICROS)).expect("deadline")
}

fn canonical_unknown_key_id() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0xab_u8; 32])
}

#[test]
fn onboarding_event_idempotency_rotated_retained_event_digest_key_still_verifies() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let predecessor = active_key(0x21);
    let original_verify_until = predecessor.verify_until();
    let old_key_id = predecessor.key_id().as_str().to_owned();
    let original = service(predecessor.clone(), Vec::new(), Arc::clone(&clock));
    let body = started_payload();
    let stored = original.create(&body, deadline())?;

    let new_active = active_key(0x22);
    let new_key_id = new_active.key_id().as_str().to_owned();
    let rotated_ring = EventDigestKeyRing::new(predecessor, Vec::new())?.rotate(new_active)?;
    assert_eq!(
        rotated_ring.retained()[0].verify_until(),
        original_verify_until
    );
    let rotated = from_ring(rotated_ring, Arc::clone(&clock));
    rotated.verify(&stored, &body, deadline())?;
    assert_eq!(
        rotated.detect_retry(&stored, &body, deadline())?,
        EventRetryDetection::ExactRetry
    );

    let created_after_rotation = rotated.create(&body, deadline())?;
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
fn onboarding_event_idempotency_expired_key_fails_closed_at_verify_boundary() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let predecessor = active_key(0x23);
    let boundary = predecessor.verify_until().as_unix_micros();
    let original = service(predecessor.clone(), Vec::new(), Arc::clone(&clock));
    let body = started_payload();
    let stored = original.create(&body, deadline())?;
    let rotated = from_ring(
        EventDigestKeyRing::new(predecessor, Vec::new())?.rotate(active_key(0x24))?,
        Arc::clone(&clock),
    );
    let required = ServerInstant::from_unix_micros(boundary);

    clock.set_unix_micros(boundary - 1);
    rotated.verify(&stored, &body, required)?;
    clock.set_unix_micros(boundary);
    assert_eq!(
        rotated.verify(&stored, &body, required),
        Err(EventDigestError::ExpiredKey)
    );
    assert_eq!(
        rotated.detect_retry(&stored, &body, required),
        Err(EventDigestError::ExpiredKey),
        "expired keys must fail closed, not classify as a payload change"
    );
    Ok(())
}

#[test]
fn onboarding_event_idempotency_wrong_purpose_key_cannot_join_event_digest_ring() -> Result<()> {
    let profile = EventDigestKeyPurpose::new("profile-operation-digest".to_owned())?;
    let profile_material =
        EventDigestKeyMaterial::new(profile, EVENT_DIGEST_ENCODING_VERSION, secret(0x25))?;
    assert_ne!(
        profile_material.purpose().as_str(),
        EventDigestKeyPurpose::event_digest().as_str()
    );
    assert_eq!(
        ActiveEventDigestKey::new(
            profile_material.clone(),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
        ),
        Err(EventDigestError::WrongPurpose)
    );
    assert_eq!(
        RetainedEventDigestKey::new(
            profile_material,
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
        ),
        Err(EventDigestError::WrongPurpose)
    );

    let timing = EventDigestKeyPurpose::new("timing-anchor".to_owned())?;
    let timing_material =
        EventDigestKeyMaterial::new(timing, EVENT_DIGEST_ENCODING_VERSION, secret(0x26))?;
    assert_eq!(
        ActiveEventDigestKey::new(
            timing_material,
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
        ),
        Err(EventDigestError::WrongPurpose)
    );

    let deleted = EventDigestKeyPurpose::new("deleted-identity-non-rebinding".to_owned())?;
    let deleted_material =
        EventDigestKeyMaterial::new(deleted, EVENT_DIGEST_ENCODING_VERSION, secret(0x27))?;
    assert_eq!(
        ActiveEventDigestKey::new(
            deleted_material,
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 130 * DAY_MICROS),
        ),
        Err(EventDigestError::WrongPurpose)
    );
    Ok(())
}

#[test]
fn onboarding_event_idempotency_wrong_key_id_fails_closed() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let original = service(active_key(0x28), Vec::new(), Arc::clone(&clock));
    let body = started_payload();
    let stored = original.create(&body, deadline())?;

    let unknown = EventDigestKeyId::new(canonical_unknown_key_id())?;
    let forged_unknown = StoredEventDigest::from_persisted(
        stored.digest_bytes(),
        unknown.as_str().to_owned(),
        EVENT_DIGEST_ENCODING_VERSION,
    )?;
    assert_eq!(
        original.verify(&forged_unknown, &body, deadline()),
        Err(EventDigestError::UnknownKey)
    );
    assert_eq!(
        original.detect_retry(&forged_unknown, &body, deadline()),
        Err(EventDigestError::UnknownKey),
        "unknown key IDs must fail closed, not classify as a payload change"
    );

    let other_active = active_key(0x29);
    let other_id = other_active.key_id().as_str().to_owned();
    let rotated = service(
        other_active,
        vec![retained_key(
            0x28,
            NOW_MICROS + 30 * DAY_MICROS,
            NOW_MICROS + 130 * DAY_MICROS,
        )],
        clock,
    );
    let swapped = StoredEventDigest::from_persisted(
        stored.digest_bytes(),
        other_id,
        EVENT_DIGEST_ENCODING_VERSION,
    )?;
    assert_eq!(
        rotated.verify(&swapped, &body, deadline()),
        Err(EventDigestError::PayloadMismatch)
    );

    let persisted = material(0x28).key_id().clone();
    assert_eq!(
        EventDigestKeyMaterial::from_expected_key_id(
            persisted,
            EventDigestKeyPurpose::event_digest(),
            EVENT_DIGEST_ENCODING_VERSION,
            secret(0x2a),
        ),
        Err(EventDigestError::InvalidConfiguration)
    );
    Ok(())
}

#[test]
fn onboarding_event_idempotency_changed_canonical_payload_is_detected() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x2b), Vec::new(), clock);
    let original = started_payload();
    let stored = digest.create(&original, deadline())?;
    assert_eq!(
        digest.detect_retry(&stored, &original, deadline())?,
        EventRetryDetection::ExactRetry
    );
    digest.verify(&stored, &original, deadline())?;

    let changed_envelope = CanonicalEventEnvelope::new(
        schema(),
        ServerInstant::from_unix_micros(NOW_MICROS + 1),
        OnboardingSessionId::from_bytes(uuid_bytes(0x11)),
        ClientPlatform::Web,
        "1.0.0",
        ScreenDocumentId::from_bytes(uuid_bytes(0x21)),
        CorrelationId::from_bytes(uuid_bytes(0x31)),
    )?;
    let changed = CanonicalEventPayload::new(
        changed_envelope,
        Some(OperationId::from_bytes(uuid_bytes(0x41))),
        None,
        CanonicalEventBody::OnboardingStarted,
    )?;
    assert_eq!(
        digest.verify(&stored, &changed, deadline()),
        Err(EventDigestError::PayloadMismatch)
    );
    assert_eq!(
        digest.detect_retry(&stored, &changed, deadline())?,
        EventRetryDetection::ChangedPayload
    );

    let type_changed = CanonicalEventPayload::new(
        envelope(),
        Some(OperationId::from_bytes(uuid_bytes(0x41))),
        None,
        CanonicalEventBody::OnboardingExited {
            reason: event_digest::OnboardingExitReason::UserSelectedExit,
        },
    )?;
    assert_eq!(
        digest.detect_retry(&stored, &type_changed, deadline())?,
        EventRetryDetection::ChangedPayload
    );
    Ok(())
}
