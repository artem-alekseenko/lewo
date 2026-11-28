//! T156 timing-anchor key-family crypto acceptance (FR-EXP-016, RISK-016).
//!
//! Git-bound target: `backend/crates/lewo_tests/tests/experiment_assignment_timing_anchor_crypto.rs`.
//! Quickstart/Cargo filter: leaf names begin with `experiment_assignment_`.
//!
//! Covers rotation, expired-key, wrong-purpose, wrong-key-ID, binding mismatch, and
//! online/offline bound classification for the timing-anchor key family only.
//! Neighboring key families (profile-operation, deleted-identity) are used only as
//! rejected foreign purposes. HTTP assignment delivery remains T155; exposure
//! ingestion remains T166.
//!
//! Infrastructure crypto is crate-private (`pub(crate)`). This suite compiles the exact
//! T153 source so the tests exercise the same HS256 ring the issuer adapter uses.

use std::sync::Arc;

use anyhow::Result;
use base64::Engine as _;
use jsonwebtoken::{EncodingKey, decode_header};
use onboarding::application::ports::{
    ExperimentAssignmentId, ExperimentAssignmentVariant, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, SchemaVersion, ScreenDocumentId,
};
use serde_json::Value;
use shared_kernel::{AccountBindingId, ServerInstant};
use test_support::ControllableClock;

mod application {
    pub(crate) mod ports {
        pub(crate) use onboarding::application::ports::{
            ExperimentAssignmentId, ExperimentAssignmentVariant, IssueTimingAnchorCommand,
            IssueTimingAnchorError, IssuedScreenTimingAnchor,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion, TimingAnchorDiagnostic, TimingAnchorIssuer,
            TimingAnchorVerifier, TimingAnchorVerifyOutcome, VerifyTimingAnchorCommand,
            VerifyTimingAnchorError,
        };
    }
}

mod domain {
    pub(crate) mod screen_document {
        pub(crate) use onboarding::domain::screen_document::{
            CorrelationId, OnboardingSessionId, SchemaVersion, ScreenDocumentId,
        };
    }
}

#[path = "../../onboarding/src/infrastructure/crypto/timing_anchor.rs"]
#[allow(dead_code)] // Exact T153 source; this suite exercises the key-ring/verify surface.
mod timing_anchor;

use timing_anchor::{
    ActiveTimingAnchorKey, ExposureTiming, RetainedTimingAnchorKey, TIMING_ANCHOR_ENCODING_VERSION,
    TimingAnchor, TimingAnchorBindings, TimingAnchorError, TimingAnchorIssueRequest,
    TimingAnchorKeyMaterial, TimingAnchorKeyPurpose, TimingAnchorKeyRing, TimingDiagnosticReason,
};

const NOW_MICROS: i64 = 1_700_000_000_000_000;
const DAY_MICROS: i64 = 86_400_000_000;
const MICROS_PER_SECOND: i64 = 1_000_000;
const THIRTY_SECONDS_MICROS: i64 = 30 * MICROS_PER_SECOND;

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn binding(seed: u8) -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("synthetic binding")
}

fn secret(seed: u8) -> Vec<u8> {
    let mut bytes = vec![seed; 32];
    bytes[0] = 0x7e;
    bytes
}

fn material(seed: u8) -> TimingAnchorKeyMaterial {
    TimingAnchorKeyMaterial::new(
        TimingAnchorKeyPurpose::timing_anchor(),
        TIMING_ANCHOR_ENCODING_VERSION,
        secret(seed),
    )
    .expect("timing-anchor material")
}

fn active_key(seed: u8) -> ActiveTimingAnchorKey {
    ActiveTimingAnchorKey::new(
        material(seed),
        ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
    )
    .expect("active timing-anchor key")
}

fn service(
    active: ActiveTimingAnchorKey,
    retained: Vec<RetainedTimingAnchorKey>,
    clock: Arc<ControllableClock>,
) -> TimingAnchor {
    from_ring(
        TimingAnchorKeyRing::new(active, retained).expect("timing-anchor key ring"),
        clock,
    )
}

fn from_ring(ring: TimingAnchorKeyRing, clock: Arc<ControllableClock>) -> TimingAnchor {
    TimingAnchor::new(ring, clock)
}

fn schema() -> SchemaVersion {
    SchemaVersion::new("1").expect("schema")
}

fn issue_request() -> TimingAnchorIssueRequest {
    TimingAnchorIssueRequest::new(
        ScreenDocumentId::from_bytes(uuid_bytes(0x11)),
        binding(0x21),
        OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
        CorrelationId::from_bytes(uuid_bytes(0x41)),
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
        ExperimentAssignmentVariant::Compact,
        LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion,
        ServerInstant::from_unix_micros(NOW_MICROS),
        ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
        schema(),
        1,
    )
}

fn canonical_unknown_key_id() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0xab_u8; 32])
}

fn unsigned_claims_json(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("payload");
    let json = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.as_bytes())
        .expect("payload b64");
    serde_json::from_slice(&json).expect("claims")
}

fn mismatched_document_bindings() -> TimingAnchorBindings {
    TimingAnchorBindings::new(
        ScreenDocumentId::from_bytes(uuid_bytes(0x99)),
        binding(0x21),
        OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
        CorrelationId::from_bytes(uuid_bytes(0x41)),
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
        ExperimentAssignmentVariant::Compact,
        ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
        schema(),
        1,
    )
}

#[test]
fn experiment_assignment_rotated_retained_timing_anchor_key_still_verifies() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let predecessor = active_key(0x13);
    let original_verify_until = predecessor.verify_until();
    let old_key_id = predecessor.key_id().as_str().to_owned();
    let old = service(predecessor.clone(), Vec::new(), Arc::clone(&clock));
    let request = issue_request();
    let issued = old.issue(&request)?;

    let new_active = active_key(0x14);
    let new_key_id = new_active.key_id().as_str().to_owned();
    let rotated_ring = TimingAnchorKeyRing::new(predecessor, Vec::new())?.rotate(new_active)?;
    assert_eq!(
        rotated_ring.retained()[0].verify_until(),
        original_verify_until
    );
    let rotated = from_ring(rotated_ring, clock);
    rotated.verify(issued.token(), &request.bindings())?;

    let created_after_rotation = rotated.issue(&request)?;
    assert_eq!(created_after_rotation.key_id().as_str(), new_key_id);
    assert_ne!(created_after_rotation.key_id().as_str(), old_key_id);
    assert_eq!(issued.key_id().as_str(), old_key_id);
    Ok(())
}

#[test]
fn experiment_assignment_expired_key_fails_closed_at_verify_boundary() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let predecessor = active_key(0x15);
    let boundary = predecessor.verify_until().as_unix_micros();
    let old = service(predecessor.clone(), Vec::new(), Arc::clone(&clock));
    let request = issue_request();
    let issued = old.issue(&request)?;
    let rotated = from_ring(
        TimingAnchorKeyRing::new(predecessor, Vec::new())?.rotate(active_key(0x16))?,
        Arc::clone(&clock),
    );

    clock.set_unix_micros(boundary - 1);
    rotated.verify(issued.token(), &request.bindings())?;
    clock.set_unix_micros(boundary);
    assert_eq!(
        rotated.verify(issued.token(), &request.bindings()),
        Err(TimingAnchorError::ExpiredKey)
    );
    Ok(())
}

#[test]
fn experiment_assignment_wrong_purpose_key_cannot_join_timing_anchor_ring() -> Result<()> {
    let profile = TimingAnchorKeyPurpose::new("profile-operation-digest".to_owned())?;
    let profile_material =
        TimingAnchorKeyMaterial::new(profile, TIMING_ANCHOR_ENCODING_VERSION, secret(0x17))?;
    assert_ne!(
        profile_material.purpose().as_str(),
        TimingAnchorKeyPurpose::timing_anchor().as_str()
    );
    assert_eq!(
        ActiveTimingAnchorKey::new(
            profile_material.clone(),
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(TimingAnchorError::WrongPurpose)
    );
    assert_eq!(
        RetainedTimingAnchorKey::new(
            profile_material,
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(TimingAnchorError::WrongPurpose)
    );

    let deleted = TimingAnchorKeyPurpose::new("deleted-identity-digest".to_owned())?;
    let deleted_material =
        TimingAnchorKeyMaterial::new(deleted, TIMING_ANCHOR_ENCODING_VERSION, secret(0x18))?;
    assert_eq!(
        ActiveTimingAnchorKey::new(
            deleted_material,
            ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 30 * DAY_MICROS),
            ServerInstant::from_unix_micros(NOW_MICROS + 40 * DAY_MICROS),
        ),
        Err(TimingAnchorError::WrongPurpose)
    );

    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x19), Vec::new(), clock);
    let request = issue_request();
    let issued = digest.issue(&request)?;
    let header = decode_header(issued.token())?;
    let mut claims = unsigned_claims_json(issued.token());
    claims["pur"] = Value::String("profile-operation-digest".to_owned());
    let key = EncodingKey::from_secret(&secret(0x19))?;
    let forged = jsonwebtoken::encode(&header, &claims, &key)?;
    assert_eq!(
        digest.verify(&forged, &request.bindings()),
        Err(TimingAnchorError::WrongPurpose)
    );
    Ok(())
}

#[test]
fn experiment_assignment_wrong_key_id_fails_closed() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let original = service(active_key(0x1a), Vec::new(), Arc::clone(&clock));
    let request = issue_request();
    let issued = original.issue(&request)?;

    let mut header = decode_header(issued.token())?;
    header.kid = Some(canonical_unknown_key_id());
    let claims = unsigned_claims_json(issued.token());
    let key = EncodingKey::from_secret(&secret(0x1a))?;
    let forged = jsonwebtoken::encode(&header, &claims, &key)?;
    assert_eq!(
        original.verify(&forged, &request.bindings()),
        Err(TimingAnchorError::UnknownKey)
    );

    let original_material = material(0x1a);
    assert_eq!(
        TimingAnchorKeyMaterial::from_expected_key_id(
            original_material.key_id().clone(),
            TimingAnchorKeyPurpose::timing_anchor(),
            TIMING_ANCHOR_ENCODING_VERSION,
            secret(0x1b),
        ),
        Err(TimingAnchorError::InvalidConfiguration)
    );
    Ok(())
}

#[test]
fn experiment_assignment_binding_mismatch_fails_closed() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x1c), Vec::new(), clock);
    let request = issue_request();
    let issued = digest.issue(&request)?;

    assert_eq!(
        digest.verify(issued.token(), &mismatched_document_bindings()),
        Err(TimingAnchorError::BindingMismatch)
    );

    let user = TimingAnchorBindings::new(
        ScreenDocumentId::from_bytes(uuid_bytes(0x11)),
        binding(0x22),
        OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
        CorrelationId::from_bytes(uuid_bytes(0x41)),
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
        ExperimentAssignmentVariant::Compact,
        ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
        schema(),
        1,
    );
    assert_eq!(
        digest.verify(issued.token(), &user),
        Err(TimingAnchorError::BindingMismatch)
    );

    let variant = TimingAnchorBindings::new(
        ScreenDocumentId::from_bytes(uuid_bytes(0x11)),
        binding(0x21),
        OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
        CorrelationId::from_bytes(uuid_bytes(0x41)),
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
        ExperimentAssignmentVariant::Guided,
        ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS),
        schema(),
        1,
    );
    assert_eq!(
        digest.verify(issued.token(), &variant),
        Err(TimingAnchorError::BindingMismatch)
    );

    let expiry = TimingAnchorBindings::new(
        ScreenDocumentId::from_bytes(uuid_bytes(0x11)),
        binding(0x21),
        OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
        CorrelationId::from_bytes(uuid_bytes(0x41)),
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51)),
        ExperimentAssignmentVariant::Compact,
        ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS - 1),
        schema(),
        1,
    );
    assert_eq!(
        digest.verify(issued.token(), &expiry),
        Err(TimingAnchorError::BindingMismatch)
    );
    Ok(())
}

#[test]
fn experiment_assignment_online_received_uses_received_at() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x1d), Vec::new(), clock);
    let request = issue_request();
    let issued = digest.issue(&request)?;
    let received = ServerInstant::from_unix_micros(NOW_MICROS + 1_500_000);
    let classified =
        digest.verify_and_classify(issued.token(), &request.bindings(), 0, received)?;
    assert_eq!(
        classified,
        ExposureTiming::OnlineReceived {
            canonical_at: received
        }
    );

    let online_upper = ServerInstant::from_unix_micros(NOW_MICROS + THIRTY_SECONDS_MICROS);
    assert_eq!(
        digest.verify_and_classify(issued.token(), &request.bindings(), 0, online_upper)?,
        ExposureTiming::OnlineReceived {
            canonical_at: online_upper
        }
    );
    let online_lower = ServerInstant::from_unix_micros(NOW_MICROS);
    let elapsed_two_seconds_ms = 2_000_u32;
    assert_eq!(
        digest.verify_and_classify(
            issued.token(),
            &request.bindings(),
            elapsed_two_seconds_ms,
            online_lower
        )?,
        ExposureTiming::OnlineReceived {
            canonical_at: online_lower
        }
    );
    Ok(())
}

#[test]
fn experiment_assignment_offline_anchored_uses_candidate_not_receipt() -> Result<()> {
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let digest = service(active_key(0x1e), Vec::new(), clock);
    let request = issue_request();
    let issued = digest.issue(&request)?;
    let elapsed_ms = 60_000_u32;
    let received = ServerInstant::from_unix_micros(NOW_MICROS + DAY_MICROS + MICROS_PER_SECOND);
    let classified =
        digest.verify_and_classify(issued.token(), &request.bindings(), elapsed_ms, received)?;
    let candidate = ServerInstant::from_unix_micros(NOW_MICROS + 60_000 * 1_000);
    assert_eq!(
        classified,
        ExposureTiming::OfflineAnchored {
            canonical_at: candidate
        }
    );
    assert_ne!(candidate, received);

    let just_outside_online =
        ServerInstant::from_unix_micros(NOW_MICROS + THIRTY_SECONDS_MICROS + 1);
    let outside_online =
        digest.verify_and_classify(issued.token(), &request.bindings(), 0, just_outside_online)?;
    assert_eq!(
        outside_online,
        ExposureTiming::OfflineAnchored {
            canonical_at: ServerInstant::from_unix_micros(NOW_MICROS)
        }
    );

    let future_received = ServerInstant::from_unix_micros(NOW_MICROS);
    assert_eq!(
        digest.verify_and_classify(issued.token(), &request.bindings(), 5_000, future_received)?,
        ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::DerivedTimeInFuture
        }
    );

    let retry_received = ServerInstant::from_unix_micros(NOW_MICROS + 8 * DAY_MICROS - 1);
    assert_eq!(
        digest.verify_and_classify(issued.token(), &request.bindings(), 0, retry_received)?,
        ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::RetryWindowExceeded
        }
    );

    let expired_received = ServerInstant::from_unix_micros(NOW_MICROS + 8 * DAY_MICROS);
    assert_eq!(
        digest.verify_and_classify(issued.token(), &request.bindings(), 0, expired_received)?,
        ExposureTiming::Diagnostic {
            reason: TimingDiagnosticReason::ExpiredEvidence
        }
    );
    Ok(())
}
