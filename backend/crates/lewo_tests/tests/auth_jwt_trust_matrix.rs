//! Phase 9 Firebase JWT trust matrix (`auth/jwt-trust-matrix`).
//!
//! All certificate transport is deterministic and in-memory. No test contacts Firebase,
//! Google, or any internet endpoint.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use api_runtime::http::{
    CorrelationIdProvider, ExternalAuthState, MAX_AUTHORIZATION_FIELD_BYTES, RequestCorrelationId,
    require_external_auth,
};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::Request as AxumRequest;
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use axum::middleware;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use identity_access::application::ports::{
    ExternalTokenVerificationError, ExternalTokenVerifier, MAX_SECRET_BEARER_TOKEN_BYTES,
    SecretBearerToken, VerifiedExternalPrincipal,
};
use identity_access::interface::firebase_verifier::test_support::{
    CertificateHttpResponse, CertificateHttpSource, CertificateHttpSourceError,
    FixedCertificateRefreshJitter, ProductionCertificateRedirectPolicy, TestCertificateCachePolicy,
    build_firebase_verifier_with_dependencies, build_firebase_verifier_with_policy,
    production_certificate_transport_evidence,
};
use identity_access::interface::firebase_verifier::{
    FIREBASE_CERTIFICATES_URL, FirebaseVerifierHandle, FirebaseVerifierSettings,
};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Map, Value, json};
use test_support::ControllableClock;
use tokio::sync::Notify;
use tower::ServiceExt;

const FIXTURE_FAMILY: &str = "auth/jwt-trust-matrix";
const PROJECT_ID: &str = "test-project";
const ISSUER: &str = "https://securetoken.google.com/test-project";
const NOW_SECONDS: u64 = 1_800_000_000;
const NOW_MICROS: i64 = 1_800_000_000_000_000;
const KEY_A: &str = "synthetic-key-a";
const KEY_B: &str = "synthetic-key-b";
const FALLBACK_CORRELATION_ID: &str = "00000000-0000-4000-8000-000000000090";
const TEST_PRIVATE_KEY: &str =
    include_str!("../../../dependency-probes/fixtures/jwt/private_pkcs8.pem");
const TEST_CERTIFICATE: &str = include_str!("../../../dependency-probes/fixtures/jwt/cert.pem");
const MAX_PROTECTED_HEADER_SEGMENT_BYTES: usize = 4 * 1024;
const MAX_PAYLOAD_SEGMENT_BYTES: usize = 12 * 1024;
const ATTACKER_JKU: &str = "https://attacker.example.invalid/jwks.json";
const ATTACKER_X5U: &str = "https://attacker.example.invalid/evil-cert.pem";
const DISCLOSED_EMAIL: &str = "disclosed-email@example.invalid";

#[derive(Clone)]
enum FakeReply {
    Response {
        status: u16,
        cache_control: Option<String>,
        age: Option<String>,
        body: Vec<u8>,
    },
    Error(CertificateHttpSourceError),
}

impl FakeReply {
    fn certificates(key_ids: &[&str], max_age_seconds: u64) -> Self {
        let certificates: BTreeMap<_, _> = key_ids
            .iter()
            .map(|key_id| ((*key_id).to_owned(), TEST_CERTIFICATE.to_owned()))
            .collect();
        Self::Response {
            status: 200,
            cache_control: Some(format!("public, max-age={max_age_seconds}")),
            age: Some("0".to_owned()),
            body: serde_json::to_vec(&certificates).expect("serialize synthetic certificates"),
        }
    }

    fn raw(status: u16, cache_control: Option<&str>, age: Option<&str>, body: Vec<u8>) -> Self {
        Self::Response {
            status,
            cache_control: cache_control.map(str::to_owned),
            age: age.map(str::to_owned),
            body,
        }
    }
}

struct FakeCertificateSource {
    reply: Mutex<FakeReply>,
    requests: AtomicUsize,
    block_next: AtomicBool,
    started: Notify,
    release: Notify,
}

impl FakeCertificateSource {
    fn new(reply: FakeReply) -> Self {
        Self {
            reply: Mutex::new(reply),
            requests: AtomicUsize::new(0),
            block_next: AtomicBool::new(false),
            started: Notify::new(),
            release: Notify::new(),
        }
    }

    fn set_reply(&self, reply: FakeReply) {
        *self.reply.lock().expect("fake reply lock") = reply;
    }

    fn request_count(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    fn block_next_request(&self) {
        self.block_next.store(true, Ordering::SeqCst);
    }

    async fn wait_until_requested(&self) {
        self.started.notified().await;
    }

    fn release_request(&self) {
        self.release.notify_one();
    }
}

impl fmt::Debug for FakeCertificateSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeCertificateSource")
            .field("request_count", &self.request_count())
            .field("reply", &"REDACTED")
            .finish()
    }
}

#[async_trait]
impl CertificateHttpSource for FakeCertificateSource {
    async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        if self.block_next.swap(false, Ordering::SeqCst) {
            self.started.notify_one();
            self.release.notified().await;
        }
        match self.reply.lock().expect("fake reply lock").clone() {
            FakeReply::Response {
                status,
                cache_control,
                age,
                body,
            } => Ok(CertificateHttpResponse::new(
                status,
                cache_control,
                age,
                body,
            )),
            FakeReply::Error(error) => Err(error),
        }
    }
}

struct Harness {
    verifier: Arc<FirebaseVerifierHandle>,
    source: Arc<FakeCertificateSource>,
    clock: Arc<ControllableClock>,
}

impl Harness {
    fn new(reply: FakeReply) -> Self {
        Self::with_jitter(reply, 0)
    }

    fn with_jitter(reply: FakeReply, jitter_basis_points: i16) -> Self {
        let source = Arc::new(FakeCertificateSource::new(reply));
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let settings = FirebaseVerifierSettings::new(
            PROJECT_ID.to_owned(),
            ISSUER.to_owned(),
            FIREBASE_CERTIFICATES_URL.to_owned(),
        )
        .expect("valid synthetic Firebase settings");
        let jitter = Arc::new(
            FixedCertificateRefreshJitter::new(jitter_basis_points)
                .expect("bounded deterministic jitter"),
        );
        let verifier = build_firebase_verifier_with_dependencies(
            settings,
            source.clone(),
            clock.clone(),
            jitter,
        )
        .expect("construct verifier");
        Self {
            verifier,
            source,
            clock,
        }
    }

    fn with_policy(
        reply: FakeReply,
        jitter_basis_points: i16,
        policy: TestCertificateCachePolicy,
    ) -> Self {
        let source = Arc::new(FakeCertificateSource::new(reply));
        let clock = Arc::new(ControllableClock::new(NOW_MICROS));
        let settings = FirebaseVerifierSettings::new(
            PROJECT_ID.to_owned(),
            ISSUER.to_owned(),
            FIREBASE_CERTIFICATES_URL.to_owned(),
        )
        .expect("valid synthetic Firebase settings");
        let jitter = Arc::new(
            FixedCertificateRefreshJitter::new(jitter_basis_points)
                .expect("bounded deterministic jitter"),
        );
        let verifier = build_firebase_verifier_with_policy(
            settings,
            source.clone(),
            clock.clone(),
            jitter,
            policy,
        )
        .expect("construct verifier");
        Self {
            verifier,
            source,
            clock,
        }
    }

    async fn verify(
        &self,
        token: String,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        let secret = SecretBearerToken::new(token)
            .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;
        self.verifier.verify(&secret).await
    }
}

fn base_claims() -> Value {
    json!({
        "iss": ISSUER,
        "aud": PROJECT_ID,
        "sub": "Case-Sensitive_Subject-001",
        "exp": NOW_SECONDS + 3_600,
        "iat": NOW_SECONDS,
        "auth_time": NOW_SECONDS - 30,
        "nbf": NOW_SECONDS - 60
    })
}

fn rs256_token(key_id: &str, claims: &Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(key_id.to_owned());
    let key =
        EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY.as_bytes()).expect("synthetic private key");
    encode(&header, claims, &key).expect("encode synthetic RS256 token")
}

fn raw_signed_token(header_json: &[u8], payload_json: &[u8]) -> String {
    let header = URL_SAFE_NO_PAD.encode(header_json);
    let payload = URL_SAFE_NO_PAD.encode(payload_json);
    let message = format!("{header}.{payload}");
    let key =
        EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY.as_bytes()).expect("synthetic private key");
    let signature = jsonwebtoken::crypto::sign(message.as_bytes(), &key, Algorithm::RS256)
        .expect("sign synthetic compact token");
    format!("{message}.{signature}")
}

fn rs256_token_with_extra_header_fields(
    key_id: &str,
    claims: &Value,
    extra_fields: &str,
) -> String {
    let header = format!(r#"{{"alg":"RS256","typ":"JWT","kid":"{key_id}",{extra_fields}}}"#);
    raw_signed_token(
        header.as_bytes(),
        &serde_json::to_vec(claims).expect("claims JSON"),
    )
}

fn craft_encoded_segment(
    build_json: impl Fn(usize) -> Vec<u8>,
    target_encoded_len: usize,
) -> String {
    let mut pad_len = 0_usize;
    loop {
        let encoded = URL_SAFE_NO_PAD.encode(build_json(pad_len));
        match encoded.len().cmp(&target_encoded_len) {
            std::cmp::Ordering::Equal => return encoded,
            std::cmp::Ordering::Less => pad_len += 1,
            std::cmp::Ordering::Greater => {
                pad_len += 1;
                assert!(
                    pad_len <= 65_536,
                    "could not reach encoded segment length {target_encoded_len}"
                );
            }
        }
    }
}

fn craft_valid_header_json(pad_len: usize) -> Vec<u8> {
    format!(
        r#"{{"alg":"RS256","typ":"JWT","kid":"{KEY_A}","_pad":"{}"}}"#,
        "a".repeat(pad_len)
    )
    .into_bytes()
}

fn craft_valid_payload_json(pad_len: usize) -> Vec<u8> {
    format!(
        r#"{{"iss":"{ISSUER}","aud":"{PROJECT_ID}","sub":"Case-Sensitive_Subject-001","exp":{},"iat":{},"auth_time":{},"nbf":{},"_pad":"{}"}}"#,
        NOW_SECONDS + 3_600,
        NOW_SECONDS,
        NOW_SECONDS - 30,
        NOW_SECONDS - 60,
        "b".repeat(pad_len)
    )
    .into_bytes()
}

fn compact_token_with_encoded_segments(
    header_encoded_len: usize,
    payload_encoded_len: usize,
) -> String {
    let header = craft_encoded_segment(craft_valid_header_json, header_encoded_len);
    let payload = craft_encoded_segment(craft_valid_payload_json, payload_encoded_len);
    let message = format!("{header}.{payload}");
    let key =
        EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY.as_bytes()).expect("synthetic private key");
    let signature = jsonwebtoken::crypto::sign(message.as_bytes(), &key, Algorithm::RS256)
        .expect("sign bounded compact token");
    format!("{message}.{signature}")
}

fn oversized_encoded_segment(len: usize) -> String {
    assert!(len > 0, "oversized encoded segment must be non-empty");
    "A".repeat(len)
}

fn compact_token_with_oversized_encoded_header(header_encoded_len: usize) -> String {
    let header = oversized_encoded_segment(header_encoded_len);
    let payload = URL_SAFE_NO_PAD.encode(craft_valid_payload_json(0));
    format!("{header}.{payload}.invalidsignature")
}

fn compact_token_with_oversized_encoded_payload(payload_encoded_len: usize) -> String {
    let header = URL_SAFE_NO_PAD.encode(craft_valid_header_json(0));
    let payload = oversized_encoded_segment(payload_encoded_len);
    format!("{header}.{payload}.invalidsignature")
}

fn assert_no_attacker_urls_in_diagnostics(
    harness: &Harness,
    error: ExternalTokenVerificationError,
    forbidden: &[&str],
) {
    let diagnostics = format!("{:?} {error:?}", harness.verifier);
    for marker in forbidden {
        assert!(
            !diagnostics.contains(marker),
            "diagnostics leaked token-controlled URL or trust input: {marker:?}"
        );
    }
}

fn claims_with(mutator: impl FnOnce(&mut Map<String, Value>)) -> Value {
    let mut claims = base_claims();
    mutator(claims.as_object_mut().expect("claims object"));
    claims
}

fn raw_claims_with_duplicate(duplicate_field: &str) -> Vec<u8> {
    let fields = [
        ("iss", json!(ISSUER)),
        ("aud", json!(PROJECT_ID)),
        ("sub", json!("Case-Sensitive_Subject-001")),
        ("exp", json!(NOW_SECONDS + 3_600)),
        ("iat", json!(NOW_SECONDS)),
        ("auth_time", json!(NOW_SECONDS - 30)),
        ("nbf", json!(NOW_SECONDS - 60)),
        ("email_verified", json!(false)),
    ];
    let mut members = Vec::new();
    for (field, value) in fields {
        members.push(format!("\"{field}\":{value}"));
        if field == duplicate_field {
            members.push(format!("\"{field}\":{value}"));
        }
    }
    format!("{{{}}}", members.join(",")).into_bytes()
}

fn assert_error(
    result: Result<VerifiedExternalPrincipal, ExternalTokenVerificationError>,
    expected: ExternalTokenVerificationError,
    label: &str,
) {
    assert_eq!(result.expect_err(label), expected, "{label}");
}

#[test]
fn auth_firebase_settings_accept_only_the_exact_certificate_endpoint() {
    FirebaseVerifierSettings::new(
        PROJECT_ID.to_owned(),
        ISSUER.to_owned(),
        FIREBASE_CERTIFICATES_URL.to_owned(),
    )
    .expect("the exact ADR-0004 endpoint is accepted");

    for rejected in [
        "https://certificates.example.invalid/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com/robot/v1/metadata/x509/other",
        "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com?x=1",
        "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com#fragment",
        "https://user@www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://user:password@www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com:443/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com:8443/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
    ] {
        assert!(
            FirebaseVerifierSettings::new(
                PROJECT_ID.to_owned(),
                ISSUER.to_owned(),
                rejected.to_owned(),
            )
            .is_err(),
            "rejected certificate origin: {rejected}"
        );
    }
}

#[test]
fn auth_injected_certificate_constructor_is_non_default_test_only() -> Result<()> {
    let repo = test_support::FixtureLoader::from_repo_root()?
        .repo_root()
        .to_path_buf();
    let interface = std::fs::read_to_string(
        repo.join("backend/crates/identity_access/src/interface/firebase_verifier.rs"),
    )?;
    assert!(interface.contains("#[cfg(feature = \"firebase-test-support\")]"));
    assert!(interface.contains("pub mod test_support"));
    assert!(
        !interface
            .split("#[cfg(feature = \"firebase-test-support\")]")
            .next()
            .expect("production section")
            .contains("pub fn build_firebase_verifier_with_dependencies")
    );

    let identity_manifest =
        std::fs::read_to_string(repo.join("backend/crates/identity_access/Cargo.toml"))?;
    assert!(identity_manifest.contains("default = []"));
    assert!(identity_manifest.contains("firebase-test-support = []"));

    let test_manifest = std::fs::read_to_string(repo.join("backend/crates/lewo_tests/Cargo.toml"))?;
    assert!(test_manifest.contains("\"firebase-test-support\""));
    for relative in [
        "backend/crates/api_runtime/Cargo.toml",
        "backend/crates/shared_kernel/Cargo.toml",
        "backend/crates/language_profile/Cargo.toml",
        "backend/crates/onboarding/Cargo.toml",
    ] {
        let production_manifest = std::fs::read_to_string(repo.join(relative))?;
        assert!(
            !production_manifest.contains("firebase-test-support"),
            "normal production consumer enabled the test seam: {relative}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn auth_valid_firebase_rs256_token_is_accepted() {
    assert_eq!(FIXTURE_FAMILY, "auth/jwt-trust-matrix");
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let principal = harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("valid token");
    assert_eq!(principal.external_identity().issuer().as_str(), ISSUER);
    assert_eq!(
        principal.external_identity().subject().as_str(),
        "Case-Sensitive_Subject-001"
    );
    assert_eq!(harness.source.request_count(), 1);
}

#[tokio::test]
async fn auth_valid_token_preserves_exact_principal_and_authentication_evidence() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let claims = claims_with(|claims| {
        claims.insert(
            "sub".to_owned(),
            Value::String(" Subject With Exact Case ".to_owned()),
        );
    });
    let principal = harness
        .verify(rs256_token(KEY_A, &claims))
        .await
        .expect("valid exact-value token");
    assert_eq!(principal.external_identity().issuer().as_str(), ISSUER);
    assert_eq!(
        principal.external_identity().subject().as_str(),
        " Subject With Exact Case "
    );
    assert_eq!(
        principal.issued_at().as_unix_micros(),
        i64::try_from(NOW_SECONDS).expect("bounded now") * 1_000_000
    );
    assert_eq!(
        principal.authenticated_at().as_unix_micros(),
        i64::try_from(NOW_SECONDS - 30).expect("bounded auth time") * 1_000_000
    );
    assert!(
        !principal.trusted_claims().email_verified(),
        "missing email_verified claim must default to false"
    );
}

#[tokio::test]
async fn auth_allowlists_verified_email_boolean_without_email_disclosure() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));

    let missing = harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("missing email_verified defaults to false");
    assert!(!missing.trusted_claims().email_verified());
    assert!(
        !format!("{missing:?}").contains(DISCLOSED_EMAIL),
        "principal diagnostics must not invent an email address"
    );

    let verified_claims = claims_with(|claims| {
        claims.insert("email_verified".to_owned(), json!(true));
        claims.insert(
            "email".to_owned(),
            Value::String(DISCLOSED_EMAIL.to_owned()),
        );
        claims.insert(
            "user_id".to_owned(),
            Value::String("must-not-replace-subject".to_owned()),
        );
    });
    let verified = harness
        .verify(rs256_token(KEY_A, &verified_claims))
        .await
        .expect("signed email_verified true is allowlisted");
    assert!(verified.trusted_claims().email_verified());
    assert_eq!(
        verified.external_identity().subject().as_str(),
        "Case-Sensitive_Subject-001"
    );
    let verified_debug = format!("{:?} {verified:?}", harness.verifier);
    assert!(
        !verified_debug.contains(DISCLOSED_EMAIL),
        "email addresses must not leak through verified principal or verifier diagnostics"
    );
    assert!(
        !verified_debug.contains("must-not-replace-subject"),
        "non-allowlisted profile claims must not be retained"
    );

    let unverified_claims = claims_with(|claims| {
        claims.insert("email_verified".to_owned(), json!(false));
        claims.insert(
            "email".to_owned(),
            Value::String(DISCLOSED_EMAIL.to_owned()),
        );
    });
    let unverified = harness
        .verify(rs256_token(KEY_A, &unverified_claims))
        .await
        .expect("signed email_verified false is allowlisted");
    assert!(!unverified.trusted_claims().email_verified());
    assert!(
        !format!("{unverified:?}").contains(DISCLOSED_EMAIL),
        "unverified tokens must still omit email addresses"
    );
}

#[tokio::test]
async fn auth_rejects_non_boolean_email_verified_claim() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let claims = claims_with(|claims| {
        claims.insert("email_verified".to_owned(), json!("true"));
        claims.insert(
            "email".to_owned(),
            Value::String(DISCLOSED_EMAIL.to_owned()),
        );
    });
    let error = harness
        .verify(rs256_token(KEY_A, &claims))
        .await
        .expect_err("non-boolean email_verified is invalid");
    assert_eq!(error, ExternalTokenVerificationError::InvalidCredential);
    assert!(
        !format!("{:?} {error:?}", harness.verifier).contains(DISCLOSED_EMAIL),
        "invalid email_verified diagnostics must not disclose email"
    );
}

#[tokio::test]
async fn auth_fresh_certificate_cache_avoids_refetch_and_unknown_keys_are_network_silent() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("first token");
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("cached token");
    assert_error(
        harness
            .verify(rs256_token("arbitrary-unknown", &base_claims()))
            .await,
        ExternalTokenVerificationError::InvalidCredential,
        "fresh unknown key",
    );
    assert_eq!(
        harness.source.request_count(),
        1,
        "fresh cache hits and arbitrary unknown key IDs perform zero additional requests"
    );
}

#[tokio::test]
async fn auth_unknown_kid_before_refresh_boundary_is_invalid_and_network_silent() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime fresh certificate cache");
    assert_eq!(harness.source.request_count(), 1);

    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "unknown key before scheduled refresh",
    );
    assert_eq!(
        harness.source.request_count(),
        1,
        "fresh unknown key performs zero certificate requests"
    );
}

#[tokio::test]
async fn auth_rejects_malformed_compact_jwt_structure_matrix() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let cases = [
        ("fewer segments", "not-a-jwt"),
        ("more segments", "a.b.c.d"),
        ("empty header", ".b.c"),
        ("empty payload", "a..c"),
        ("empty signature", "a.b."),
        ("invalid base64url", "@@@.e30.abc"),
        ("malformed header JSON", "bm90LWpzb24.e30.abc"),
    ];
    for (label, token) in cases {
        assert_error(
            harness.verify(token.to_owned()).await,
            ExternalTokenVerificationError::InvalidCredential,
            label,
        );
    }
    assert_eq!(
        harness.source.request_count(),
        0,
        "structurally malformed tokens are rejected before certificate retrieval"
    );
}

#[tokio::test]
async fn auth_rejects_malformed_claims_json_during_bounded_preverification_parsing() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let header = format!(r#"{{"alg":"RS256","typ":"JWT","kid":"{KEY_A}"}}"#);
    let token = raw_signed_token(header.as_bytes(), b"{not-json");
    assert_error(
        harness.verify(token).await,
        ExternalTokenVerificationError::InvalidCredential,
        "malformed signed claims",
    );
    assert_eq!(harness.source.request_count(), 0);
}

#[tokio::test]
async fn auth_rejects_algorithm_and_key_identifier_matrix() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let payload = serde_json::to_vec(&base_claims()).expect("claims JSON");
    let oversized_key = "k".repeat(129);
    let raw_cases = [
        ("missing kid", r#"{"alg":"RS256","typ":"JWT"}"#.to_owned()),
        (
            "null kid",
            r#"{"alg":"RS256","typ":"JWT","kid":null}"#.to_owned(),
        ),
        (
            "empty kid",
            r#"{"alg":"RS256","typ":"JWT","kid":""}"#.to_owned(),
        ),
        (
            "non-string kid",
            r#"{"alg":"RS256","typ":"JWT","kid":7}"#.to_owned(),
        ),
        (
            "oversized kid",
            format!(r#"{{"alg":"RS256","typ":"JWT","kid":"{oversized_key}"}}"#),
        ),
        (
            "alg none",
            format!(r#"{{"alg":"none","typ":"JWT","kid":"{KEY_A}"}}"#),
        ),
        (
            "non-RS256 algorithm",
            format!(r#"{{"alg":"ES256","typ":"JWT","kid":"{KEY_A}"}}"#),
        ),
    ];
    for (label, header) in raw_cases {
        assert_error(
            harness
                .verify(raw_signed_token(header.as_bytes(), &payload))
                .await,
            ExternalTokenVerificationError::InvalidCredential,
            label,
        );
    }

    let mut hs_header = Header::new(Algorithm::HS256);
    hs_header.kid = Some(KEY_A.to_owned());
    let hs_key = EncodingKey::from_secret(b"synthetic-hmac-secret").expect("fixture key");
    let hs_token = encode(&hs_header, &base_claims(), &hs_key).expect("HS256 token");
    assert_error(
        harness.verify(hs_token).await,
        ExternalTokenVerificationError::InvalidCredential,
        "HS256",
    );
    assert_eq!(harness.source.request_count(), 0);
}

#[tokio::test]
async fn auth_rejects_duplicate_security_sensitive_jwt_fields() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let payload = serde_json::to_vec(&base_claims()).expect("claims JSON");
    for (field, header) in [
        (
            "alg",
            format!(r#"{{"alg":"RS256","alg":"RS256","typ":"JWT","kid":"{KEY_A}"}}"#),
        ),
        (
            "kid",
            format!(r#"{{"alg":"RS256","typ":"JWT","kid":"{KEY_A}","kid":"{KEY_A}"}}"#),
        ),
    ] {
        assert_error(
            harness
                .verify(raw_signed_token(header.as_bytes(), &payload))
                .await,
            ExternalTokenVerificationError::InvalidCredential,
            field,
        );
    }

    let header = format!(r#"{{"alg":"RS256","typ":"JWT","kid":"{KEY_A}"}}"#);
    for field in [
        "iss",
        "aud",
        "sub",
        "exp",
        "iat",
        "auth_time",
        "nbf",
        "email_verified",
    ] {
        assert_error(
            harness
                .verify(raw_signed_token(
                    header.as_bytes(),
                    &raw_claims_with_duplicate(field),
                ))
                .await,
            ExternalTokenVerificationError::InvalidCredential,
            field,
        );
    }
    assert_eq!(
        harness.source.request_count(),
        0,
        "duplicates are rejected by bounded parsing before key retrieval"
    );
}

#[tokio::test]
async fn auth_rejects_issuer_audience_and_subject_matrix() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let cases = [
        (
            "wrong audience",
            claims_with(|claims| {
                claims.insert("aud".to_owned(), Value::String("other-project".to_owned()));
            }),
        ),
        (
            "audience array",
            claims_with(|claims| {
                claims.insert("aud".to_owned(), json!([PROJECT_ID]));
            }),
        ),
        (
            "missing audience",
            claims_with(|claims| {
                claims.remove("aud");
            }),
        ),
        (
            "wrong issuer",
            claims_with(|claims| {
                claims.insert(
                    "iss".to_owned(),
                    Value::String("https://securetoken.google.com/other".to_owned()),
                );
            }),
        ),
        (
            "missing issuer",
            claims_with(|claims| {
                claims.remove("iss");
            }),
        ),
        (
            "missing subject",
            claims_with(|claims| {
                claims.remove("sub");
            }),
        ),
        (
            "empty subject",
            claims_with(|claims| {
                claims.insert("sub".to_owned(), Value::String(String::new()));
            }),
        ),
        (
            "oversized subject",
            claims_with(|claims| {
                claims.insert("sub".to_owned(), Value::String("s".repeat(129)));
            }),
        ),
    ];
    for (label, claims) in cases {
        assert_error(
            harness.verify(rs256_token(KEY_A, &claims)).await,
            ExternalTokenVerificationError::InvalidCredential,
            label,
        );
    }
}

#[tokio::test]
async fn auth_rejects_time_claim_matrix_and_classifies_expiry() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let invalid_cases = [
        (
            "future issued-at",
            claims_with(|claims| {
                claims.insert("iat".to_owned(), json!(NOW_SECONDS + 1));
            }),
        ),
        (
            "future authentication time",
            claims_with(|claims| {
                claims.insert("auth_time".to_owned(), json!(NOW_SECONDS + 1));
            }),
        ),
        (
            "future not-before",
            claims_with(|claims| {
                claims.insert("nbf".to_owned(), json!(NOW_SECONDS + 1));
            }),
        ),
        (
            "null not-before",
            claims_with(|claims| {
                claims.insert("nbf".to_owned(), Value::Null);
            }),
        ),
        (
            "missing issued-at",
            claims_with(|claims| {
                claims.remove("iat");
            }),
        ),
        (
            "missing authentication time",
            claims_with(|claims| {
                claims.remove("auth_time");
            }),
        ),
        (
            "missing expiry",
            claims_with(|claims| {
                claims.remove("exp");
            }),
        ),
    ];
    for (label, claims) in invalid_cases {
        assert_error(
            harness.verify(rs256_token(KEY_A, &claims)).await,
            ExternalTokenVerificationError::InvalidCredential,
            label,
        );
    }

    let expired = claims_with(|claims| {
        claims.insert("exp".to_owned(), json!(NOW_SECONDS));
    });
    assert_error(
        harness.verify(rs256_token(KEY_A, &expired)).await,
        ExternalTokenVerificationError::ExpiredCredential,
        "expired token",
    );
}

#[tokio::test]
async fn auth_rejects_invalid_signature_as_invalid_credential() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let mut token = rs256_token(KEY_A, &base_claims()).into_bytes();
    let last = token.last_mut().expect("signature byte");
    *last = if *last == b'a' { b'b' } else { b'a' };
    assert_error(
        harness
            .verify(String::from_utf8(token).expect("ASCII compact token"))
            .await,
        ExternalTokenVerificationError::InvalidCredential,
        "bad signature",
    );
}

#[test]
fn auth_secret_token_enforces_bounds_and_redacts_debug() {
    assert!(SecretBearerToken::new(String::new()).is_err());
    assert!(SecretBearerToken::new("abc def".to_owned()).is_err());
    assert!(SecretBearerToken::new("abc\tdef".to_owned()).is_err());
    assert!(SecretBearerToken::new("x".repeat(MAX_SECRET_BEARER_TOKEN_BYTES + 1)).is_err());
    let token = SecretBearerToken::new("MARKER_RAW_JWT".to_owned()).expect("bounded token");
    let debug = format!("{token:?}");
    assert_eq!(debug, "SecretBearerToken(REDACTED)");
    assert!(!debug.contains("MARKER_RAW_JWT"));

    let port_source =
        include_str!("../../identity_access/src/application/ports/external_token_verifier.rs");
    assert!(!port_source.contains("impl fmt::Display for SecretBearerToken"));
    assert!(!port_source.contains("impl std::fmt::Display for SecretBearerToken"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auth_certificate_cache_initial_fetch_is_single_flight() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness.source.block_next_request();
    let token = Arc::new(
        SecretBearerToken::new(rs256_token(KEY_A, &base_claims())).expect("bounded token"),
    );
    let tasks: Vec<_> = (0..24)
        .map(|_| {
            let verifier = Arc::clone(&harness.verifier);
            let token = Arc::clone(&token);
            tokio::spawn(async move { verifier.verify(&token).await })
        })
        .collect();
    harness.source.wait_until_requested().await;
    assert_eq!(harness.source.request_count(), 1);
    harness.source.release_request();
    for task in tasks {
        task.await
            .expect("verification task")
            .expect("single-flight verification");
    }
    assert_eq!(
        harness.source.request_count(),
        1,
        "24 concurrent initial misses share exactly one certificate request"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auth_certificate_rotation_refresh_boundary_is_single_flight() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("key A verifies");
    assert_eq!(harness.source.request_count(), 1);

    harness
        .source
        .set_reply(FakeReply::certificates(&[KEY_B], 3_600));
    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "key B while A set is fresh",
    );
    assert_eq!(
        harness.source.request_count(),
        1,
        "fresh unknown key triggers zero certificate requests"
    );

    // ttl=3600; refresh-ahead=max(300, ttl/10)=360; zero jitter => t+3240.
    harness.clock.advance_micros(3_240 * 1_000_000);
    harness.source.block_next_request();
    let token_b = Arc::new(
        SecretBearerToken::new(rs256_token(KEY_B, &base_claims())).expect("bounded token B"),
    );
    let tasks: Vec<_> = (0..20)
        .map(|_| {
            let verifier = Arc::clone(&harness.verifier);
            let token = Arc::clone(&token_b);
            tokio::spawn(async move { verifier.verify(&token).await })
        })
        .collect();
    harness.source.wait_until_requested().await;
    assert_eq!(
        harness.source.request_count(),
        2,
        "one initial request plus exactly one coalesced refresh"
    );
    harness.source.release_request();
    for task in tasks {
        task.await
            .expect("rotation task")
            .expect("key B verifies after refresh");
    }
    harness
        .verifier
        .verify(&token_b)
        .await
        .expect("cached key B verifies");
    assert_eq!(
        harness.source.request_count(),
        2,
        "concurrent and subsequent key-B verification produces no duplicate refresh"
    );
    assert_error(
        harness.verify(rs256_token(KEY_A, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "key A disappeared from the refreshed set",
    );
    assert_eq!(harness.source.request_count(), 2);
}

#[tokio::test]
async fn auth_certificate_cache_effective_ttl_boundaries_are_deterministic() {
    for (ttl, accepted) in [
        (1_u64, false),
        (59, false),
        (60, true),
        (299, true),
        (300, true),
        (301, true),
    ] {
        let harness = Harness::new(FakeReply::certificates(&[KEY_A], ttl));
        let result = harness.verify(rs256_token(KEY_A, &base_claims())).await;
        if accepted {
            result.expect("accepted effective TTL");
            for _ in 0..8 {
                harness
                    .verify(rs256_token(KEY_A, &base_claims()))
                    .await
                    .expect("immediate cached verification");
            }
            assert_eq!(
                harness.source.request_count(),
                1,
                "effective TTL {ttl} must not create a successful request-per-token loop"
            );
        } else {
            assert_error(
                result,
                ExternalTokenVerificationError::Unavailable,
                &format!("effective TTL {ttl} is below the accepted minimum"),
            );
        }
    }
}

#[tokio::test]
async fn auth_certificate_cache_age_reduction_hits_each_short_ttl_boundary() {
    const MAX_AGE: u64 = 600;
    for (effective_ttl, accepted) in [
        (1_u64, false),
        (59, false),
        (60, true),
        (299, true),
        (300, true),
        (301, true),
    ] {
        let response = FakeReply::raw(
            200,
            Some(&format!("max-age={MAX_AGE}")),
            Some(&(MAX_AGE - effective_ttl).to_string()),
            certificate_body(&[KEY_A]),
        );
        let harness = Harness::new(response);
        let result = harness.verify(rs256_token(KEY_A, &base_claims())).await;
        if accepted {
            result.expect("Age-adjusted effective TTL");
            harness
                .verify(rs256_token(KEY_A, &base_claims()))
                .await
                .expect("Age-adjusted set remains fresh immediately");
            assert_eq!(harness.source.request_count(), 1);
        } else {
            assert_error(
                result,
                ExternalTokenVerificationError::Unavailable,
                &format!("Age reduced TTL to rejected boundary {effective_ttl}"),
            );
        }
    }
}

#[tokio::test]
async fn auth_short_ttl_refresh_is_strictly_between_fetch_and_expiry() {
    for (ttl, refresh_offset) in [(60_u64, 30_u64), (299, 150), (300, 150), (301, 151)] {
        let harness = Harness::new(FakeReply::certificates(&[KEY_A], ttl));
        harness
            .verify(rs256_token(KEY_A, &base_claims()))
            .await
            .expect("short-TTL initial fetch");
        harness
            .source
            .set_reply(FakeReply::certificates(&[KEY_B], ttl));

        let before_refresh_seconds =
            i64::try_from(refresh_offset - 1).expect("bounded refresh offset");
        harness
            .clock
            .advance_micros(before_refresh_seconds * 1_000_000);
        assert_error(
            harness.verify(rs256_token(KEY_B, &base_claims())).await,
            ExternalTokenVerificationError::InvalidCredential,
            "before short-TTL refresh boundary",
        );
        assert_eq!(harness.source.request_count(), 1);

        harness.clock.advance_micros(1_000_000);
        harness
            .verify(rs256_token(KEY_B, &base_claims()))
            .await
            .expect("at short-TTL refresh boundary");
        assert_eq!(harness.source.request_count(), 2);
    }
}

#[tokio::test]
async fn auth_certificate_cache_subtracts_age_for_normal_refresh() {
    let response = FakeReply::raw(
        200,
        Some("max-age=3600"),
        Some("600"),
        certificate_body(&[KEY_A]),
    );
    let aged = Harness::new(response);
    aged.verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("aged set loads");
    aged.source
        .set_reply(FakeReply::certificates(&[KEY_B], 3_600));
    // Effective ttl=3000; refresh-ahead=max(300, 300)=300 => t+2700.
    aged.clock.advance_micros(2_700 * 1_000_000);
    aged.verify(rs256_token(KEY_B, &base_claims()))
        .await
        .expect("Age-adjusted refresh");
    assert_eq!(aged.source.request_count(), 2);
}

#[tokio::test]
async fn auth_certificate_cache_caps_ttl_at_twenty_four_hours() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 48 * 60 * 60));
    let long_lived_claims = claims_with(|claims| {
        claims.insert("exp".to_owned(), json!(NOW_SECONDS + 2 * 24 * 60 * 60));
    });
    harness
        .verify(rs256_token(KEY_A, &long_lived_claims))
        .await
        .expect("initial long-TTL set");
    harness
        .source
        .set_reply(FakeReply::certificates(&[KEY_B], 3_600));
    // Capped ttl=86400; refresh-ahead is capped at 1800 => t+84600.
    harness.clock.advance_micros(84_600 * 1_000_000);
    harness
        .verify(rs256_token(KEY_B, &long_lived_claims))
        .await
        .expect("24-hour capped refresh");
    assert_eq!(harness.source.request_count(), 2);
}

#[tokio::test]
async fn auth_certificate_cache_applies_bounded_plus_or_minus_ten_percent_jitter() {
    let positive = Harness::with_jitter(FakeReply::certificates(&[KEY_A], 3_600), 1_000);
    positive
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("positive jitter initial");
    positive
        .source
        .set_reply(FakeReply::certificates(&[KEY_B], 3_600));
    // base window 360 + 10%=396; refresh at t+3204.
    positive.clock.advance_micros(3_203 * 1_000_000);
    assert_error(
        positive.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "before positive-jitter boundary",
    );
    assert_eq!(positive.source.request_count(), 1);
    positive.clock.advance_micros(1_000_000);
    positive
        .verify(rs256_token(KEY_B, &base_claims()))
        .await
        .expect("at positive-jitter boundary");
    assert_eq!(positive.source.request_count(), 2);

    let negative = Harness::with_jitter(FakeReply::certificates(&[KEY_A], 3_600), -1_000);
    negative
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("negative jitter initial");
    negative
        .source
        .set_reply(FakeReply::certificates(&[KEY_B], 3_600));
    // base window 360 - 10%=324; refresh at t+3276.
    negative.clock.advance_micros(3_275 * 1_000_000);
    assert_error(
        negative.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "before negative-jitter boundary",
    );
    assert_eq!(negative.source.request_count(), 1);
    negative.clock.advance_micros(1_000_000);
    negative
        .verify(rs256_token(KEY_B, &base_claims()))
        .await
        .expect("at negative-jitter boundary");
    assert_eq!(negative.source.request_count(), 2);
}

#[tokio::test]
async fn auth_certificate_cache_jitter_never_changes_hard_expiry() {
    for jitter_basis_points in [-1_000, 1_000] {
        let harness = Harness::with_jitter(
            FakeReply::certificates(&[KEY_A], 3_600),
            jitter_basis_points,
        );
        harness
            .verify(rs256_token(KEY_A, &base_claims()))
            .await
            .expect("initial jittered set");
        harness
            .source
            .set_reply(FakeReply::Error(CertificateHttpSourceError::Timeout));

        harness.clock.advance_micros(3_599 * 1_000_000);
        harness
            .verify(rs256_token(KEY_A, &base_claims()))
            .await
            .expect("key remains usable before the unchanged hard expiry");
        harness.clock.advance_micros(1_000_000);
        assert_error(
            harness.verify(rs256_token(KEY_A, &base_claims())).await,
            ExternalTokenVerificationError::Unavailable,
            "required refresh at the unchanged hard expiry",
        );
    }
}

#[tokio::test]
async fn auth_known_kid_at_refresh_boundary_survives_failed_proactive_refresh() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("initial key");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Transport));
    harness.clock.advance_micros(3_240 * 1_000_000);
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("still-fresh key survives failed proactive refresh");
    assert_eq!(harness.source.request_count(), 2);
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("bounded retry suppression retains fresh key");
    assert_eq!(
        harness.source.request_count(),
        2,
        "the 60-second retry suppression avoids a request-per-token storm"
    );
}

#[tokio::test]
async fn auth_certificate_cache_fails_closed_after_hard_expiry() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 60));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("initial key");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Timeout));
    harness.clock.advance_micros(60 * 1_000_000);
    assert_error(
        harness.verify(rs256_token(KEY_A, &base_claims())).await,
        ExternalTokenVerificationError::Unavailable,
        "expired cache plus failed refresh",
    );
    assert_eq!(harness.source.request_count(), 2);
}

#[tokio::test]
async fn auth_unknown_kid_at_refresh_boundary_with_failed_refresh_is_unavailable() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime certificate cache");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Transport));
    harness.clock.advance_micros(3_240 * 1_000_000);

    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::Unavailable,
        "failed scheduled refresh cannot classify an unknown key",
    );
    assert_eq!(harness.source.request_count(), 2);

    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::Unavailable,
        "retry suppression preserves trust unavailability",
    );
    assert_eq!(
        harness.source.request_count(),
        2,
        "retry suppression does not create one request per token"
    );
}

#[tokio::test]
async fn auth_unknown_kid_after_hard_expiry_and_failed_refresh_is_unavailable() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 60));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime short-lived certificate cache");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Timeout));
    harness.clock.advance_micros(60 * 1_000_000);

    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::Unavailable,
        "failed required refresh after hard expiry",
    );
    assert_eq!(harness.source.request_count(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auth_failed_unknown_kid_refresh_is_single_flight() {
    const CONCURRENT_VERIFICATIONS: usize = 24;

    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime certificate cache");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Transport));
    harness.clock.advance_micros(3_240 * 1_000_000);
    harness.source.block_next_request();

    let unknown_token = Arc::new(
        SecretBearerToken::new(rs256_token(KEY_B, &base_claims()))
            .expect("bounded unknown-key token"),
    );
    let tasks: Vec<_> = (0..CONCURRENT_VERIFICATIONS)
        .map(|_| {
            let verifier = Arc::clone(&harness.verifier);
            let token = Arc::clone(&unknown_token);
            tokio::spawn(async move { verifier.verify(&token).await })
        })
        .collect();

    harness.source.wait_until_requested().await;
    assert_eq!(
        harness.source.request_count(),
        2,
        "one initial fetch plus exactly one shared failed scheduled refresh"
    );
    harness.source.release_request();

    for task in tasks {
        assert_error(
            task.await.expect("unknown-key verification task"),
            ExternalTokenVerificationError::Unavailable,
            "concurrent unknown key after failed scheduled refresh",
        );
    }
    assert_eq!(
        harness.source.request_count(),
        2,
        "{CONCURRENT_VERIFICATIONS} concurrent verifications share one failed refresh"
    );

    assert_error(
        harness.verifier.verify(&unknown_token).await,
        ExternalTokenVerificationError::Unavailable,
        "suppressed unknown-key retry",
    );
    assert_eq!(
        harness.source.request_count(),
        2,
        "bounded retry suppression remains network-silent"
    );
}

#[tokio::test]
async fn auth_certificate_transport_failures_are_unavailable() {
    for error in [
        CertificateHttpSourceError::Timeout,
        CertificateHttpSourceError::Transport,
        CertificateHttpSourceError::ResponseTooLarge,
        CertificateHttpSourceError::InvalidResponse,
    ] {
        let harness = Harness::new(FakeReply::Error(error));
        assert_error(
            harness.verify(rs256_token(KEY_A, &base_claims())).await,
            ExternalTokenVerificationError::Unavailable,
            "bounded certificate transport failure",
        );
    }
}

#[tokio::test]
async fn auth_certificate_response_validation_failures_are_unavailable() {
    let too_many: BTreeMap<_, _> = (0..17)
        .map(|index| (format!("key-{index}"), TEST_CERTIFICATE.to_owned()))
        .collect();
    let cases = [
        FakeReply::raw(
            500,
            Some("max-age=3600"),
            Some("0"),
            certificate_body(&[KEY_A]),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            vec![b'x'; 256 * 1024 + 1],
        ),
        FakeReply::raw(200, Some("max-age=3600"), Some("0"), b"{bad".to_vec()),
        FakeReply::raw(200, Some("max-age=3600"), Some("0"), b"[]".to_vec()),
        FakeReply::raw(200, Some("max-age=3600"), Some("0"), b"{}".to_vec()),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            format!(r#"{{"{KEY_A}":"{TEST_CERTIFICATE}","{KEY_A}":"{TEST_CERTIFICATE}"}}"#)
                .into_bytes(),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            serde_json::to_vec(&too_many).expect("too-many map"),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            serde_json::to_vec(&BTreeMap::from([(KEY_A, "not-a-certificate")]))
                .expect("bad PEM map"),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            serde_json::to_vec(&BTreeMap::from([("", TEST_CERTIFICATE)])).expect("empty key map"),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            serde_json::to_vec(&BTreeMap::from([(KEY_A, "")])).expect("empty PEM map"),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("0"),
            serde_json::to_vec(&BTreeMap::from([(KEY_A, "p".repeat(16 * 1024 + 1))]))
                .expect("oversized PEM map"),
        ),
        FakeReply::raw(200, None, Some("0"), certificate_body(&[KEY_A])),
        FakeReply::raw(
            200,
            Some("max-age=0"),
            Some("0"),
            certificate_body(&[KEY_A]),
        ),
        FakeReply::raw(
            200,
            Some("max-age=-1"),
            Some("0"),
            certificate_body(&[KEY_A]),
        ),
        FakeReply::raw(
            200,
            Some("max-age=3600"),
            Some("3600"),
            certificate_body(&[KEY_A]),
        ),
    ];
    for reply in cases {
        let harness = Harness::new(reply);
        assert_error(
            harness.verify(rs256_token(KEY_A, &base_claims())).await,
            ExternalTokenVerificationError::Unavailable,
            "invalid certificate response",
        );
    }
}

#[tokio::test]
async fn auth_certificate_parser_enforces_the_injected_policy_values() {
    let one_entry_policy =
        TestCertificateCachePolicy::new(1, 128, 16 * 1024).expect("one-entry policy");
    Harness::with_policy(
        FakeReply::certificates(&[KEY_A], 3_600),
        0,
        one_entry_policy,
    )
    .verify(rs256_token(KEY_A, &base_claims()))
    .await
    .expect("entry count exactly at policy boundary");
    let too_many = Harness::with_policy(
        FakeReply::certificates(&[KEY_A, KEY_B], 3_600),
        0,
        one_entry_policy,
    );
    assert_error(
        too_many.verify(rs256_token(KEY_A, &base_claims())).await,
        ExternalTokenVerificationError::Unavailable,
        "entry count above injected policy",
    );

    let key_policy =
        TestCertificateCachePolicy::new(16, 4, 16 * 1024).expect("four-byte key policy");
    Harness::with_policy(FakeReply::certificates(&["four"], 3_600), 0, key_policy)
        .verify(rs256_token("four", &base_claims()))
        .await
        .expect("key ID exactly at injected policy boundary");
    let oversized_key_map = FakeReply::raw(
        200,
        Some("max-age=3600"),
        Some("0"),
        serde_json::to_vec(&BTreeMap::from([
            ("four", TEST_CERTIFICATE),
            ("five5", TEST_CERTIFICATE),
        ]))
        .expect("oversized-key certificate map"),
    );
    let oversized_key = Harness::with_policy(oversized_key_map, 0, key_policy);
    assert_error(
        oversized_key
            .verify(rs256_token("four", &base_claims()))
            .await,
        ExternalTokenVerificationError::Unavailable,
        "certificate-map key ID above injected policy",
    );

    let exact_pem_policy =
        TestCertificateCachePolicy::new(16, 128, TEST_CERTIFICATE.len()).expect("exact PEM policy");
    Harness::with_policy(
        FakeReply::certificates(&[KEY_A], 3_600),
        0,
        exact_pem_policy,
    )
    .verify(rs256_token(KEY_A, &base_claims()))
    .await
    .expect("PEM exactly at injected policy boundary");
    let undersized_pem_policy =
        TestCertificateCachePolicy::new(16, 128, TEST_CERTIFICATE.len() - 1)
            .expect("undersized PEM policy");
    let oversized_pem = Harness::with_policy(
        FakeReply::certificates(&[KEY_A], 3_600),
        0,
        undersized_pem_policy,
    );
    assert_error(
        oversized_pem
            .verify(rs256_token(KEY_A, &base_claims()))
            .await,
        ExternalTokenVerificationError::Unavailable,
        "PEM above injected policy",
    );
}

#[tokio::test]
async fn auth_successful_refresh_without_requested_kid_is_invalid() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("initial key");
    harness
        .source
        .set_reply(FakeReply::certificates(&[KEY_A], 3_600));
    harness.clock.advance_micros(3_240 * 1_000_000);
    assert_error(
        harness.verify(rs256_token(KEY_B, &base_claims())).await,
        ExternalTokenVerificationError::InvalidCredential,
        "successful scheduled refresh still lacks requested key",
    );
    assert_eq!(harness.source.request_count(), 2);
}

#[tokio::test]
async fn auth_jku_header_is_ignored_and_fixed_certificate_source_is_used() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = rs256_token_with_extra_header_fields(
        KEY_A,
        &base_claims(),
        &format!(r#""jku":"{ATTACKER_JKU}""#),
    );
    harness
        .verify(token.clone())
        .await
        .expect("valid token with ignored jku");
    assert_eq!(
        harness.source.request_count(),
        1,
        "fixed certificate source serves exactly one request and never follows jku"
    );
    assert_no_attacker_urls_in_diagnostics(
        &harness,
        ExternalTokenVerificationError::InvalidCredential,
        &[ATTACKER_JKU, "attacker.example.invalid"],
    );
}

#[tokio::test]
async fn auth_x5u_header_is_ignored_and_fixed_certificate_source_is_used() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = rs256_token_with_extra_header_fields(
        KEY_A,
        &base_claims(),
        &format!(r#""x5u":"{ATTACKER_X5U}""#),
    );
    harness
        .verify(token.clone())
        .await
        .expect("valid token with ignored x5u");
    assert_eq!(
        harness.source.request_count(),
        1,
        "fixed certificate source serves exactly one request and never follows x5u"
    );
    assert_no_attacker_urls_in_diagnostics(
        &harness,
        ExternalTokenVerificationError::InvalidCredential,
        &[ATTACKER_X5U, "attacker.example.invalid"],
    );
}

#[tokio::test]
async fn auth_jku_and_x5u_cannot_override_kid_resolution() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = rs256_token_with_extra_header_fields(
        KEY_A,
        &base_claims(),
        &format!(r#""jku":"{ATTACKER_JKU}","x5u":"{ATTACKER_X5U}""#),
    );
    harness
        .verify(token.clone())
        .await
        .expect("known kid resolves through fixed certificate set despite attacker URLs");
    assert_eq!(harness.source.request_count(), 1);
    assert_no_attacker_urls_in_diagnostics(
        &harness,
        ExternalTokenVerificationError::InvalidCredential,
        &[ATTACKER_JKU, ATTACKER_X5U],
    );
}

#[tokio::test]
async fn auth_unknown_kid_with_jku_and_x5u_is_invalid_and_network_silent() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime fresh certificate cache");
    assert_eq!(harness.source.request_count(), 1);

    let token = rs256_token_with_extra_header_fields(
        "attacker-controlled-kid",
        &base_claims(),
        &format!(r#""jku":"{ATTACKER_JKU}","x5u":"{ATTACKER_X5U}""#),
    );
    assert_error(
        harness.verify(token.clone()).await,
        ExternalTokenVerificationError::InvalidCredential,
        "unknown kid with token-controlled key URLs",
    );
    assert_eq!(
        harness.source.request_count(),
        1,
        "fresh unknown kid performs no additional certificate request"
    );
    assert_no_attacker_urls_in_diagnostics(
        &harness,
        ExternalTokenVerificationError::InvalidCredential,
        &[ATTACKER_JKU, ATTACKER_X5U, "attacker-controlled-kid"],
    );
}

#[tokio::test]
async fn auth_encoded_protected_header_segment_at_accepted_bound_reaches_fixed_certificate_source()
{
    // Bounds apply to encoded compact-JWT segment bytes, not decoded JSON bytes.
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = compact_token_with_encoded_segments(
        MAX_PROTECTED_HEADER_SEGMENT_BYTES,
        URL_SAFE_NO_PAD.encode(craft_valid_payload_json(0)).len(),
    );
    harness
        .verify(token)
        .await
        .expect("encoded protected-header segment exactly at 4 KiB bound");
    assert_eq!(harness.source.request_count(), 1);
}

#[tokio::test]
async fn auth_encoded_protected_header_segment_one_byte_over_bound_is_invalid_credential() {
    // Bounds apply to encoded compact-JWT segment bytes, not decoded JSON bytes.
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = compact_token_with_oversized_encoded_header(MAX_PROTECTED_HEADER_SEGMENT_BYTES + 1);
    assert_error(
        harness.verify(token).await,
        ExternalTokenVerificationError::InvalidCredential,
        "encoded protected-header segment one byte over 4 KiB bound",
    );
    assert_eq!(
        harness.source.request_count(),
        0,
        "oversized encoded header is rejected before certificate retrieval"
    );
}

#[tokio::test]
async fn auth_encoded_payload_segment_at_accepted_bound_reaches_fixed_certificate_source() {
    // Bounds apply to encoded compact-JWT segment bytes, not decoded JSON bytes.
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = compact_token_with_encoded_segments(
        URL_SAFE_NO_PAD.encode(craft_valid_header_json(0)).len(),
        MAX_PAYLOAD_SEGMENT_BYTES,
    );
    harness
        .verify(token)
        .await
        .expect("encoded payload segment exactly at 12 KiB bound");
    assert_eq!(harness.source.request_count(), 1);
}

#[tokio::test]
async fn auth_encoded_payload_segment_one_byte_over_bound_is_invalid_credential() {
    // Bounds apply to encoded compact-JWT segment bytes, not decoded JSON bytes.
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = compact_token_with_oversized_encoded_payload(MAX_PAYLOAD_SEGMENT_BYTES + 1);
    assert_error(
        harness.verify(token).await,
        ExternalTokenVerificationError::InvalidCredential,
        "encoded payload segment one byte over 12 KiB bound",
    );
    assert_eq!(
        harness.source.request_count(),
        0,
        "oversized encoded payload is rejected before certificate retrieval or signature verification"
    );
}

#[tokio::test]
async fn auth_firebase_emulator_token_is_rejected() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let emulator_claims = claims_with(|claims| {
        claims.insert(
            "iss".to_owned(),
            Value::String(format!(
                "http://127.0.0.1:9099/securetoken.google.com/{PROJECT_ID}"
            )),
        );
    });
    assert_error(
        harness.verify(rs256_token(KEY_A, &emulator_claims)).await,
        ExternalTokenVerificationError::InvalidCredential,
        "non-production emulator issuer",
    );
}

#[tokio::test]
async fn auth_firebase_custom_token_shape_is_rejected() {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let custom_token_claims = json!({
        "iss": "firebase-adminsdk-synthetic@test-project.iam.gserviceaccount.com",
        "sub": "firebase-adminsdk-synthetic@test-project.iam.gserviceaccount.com",
        "aud": "https://identitytoolkit.googleapis.com/google.identity.identitytoolkit.v1.IdentityToolkit",
        "uid": "representative-firebase-uid",
        "iat": NOW_SECONDS,
        "exp": NOW_SECONDS + 3_600,
    });
    assert_error(
        harness
            .verify(rs256_token(KEY_A, &custom_token_claims))
            .await,
        ExternalTokenVerificationError::InvalidCredential,
        "representative Firebase custom-token claim shape",
    );
}

#[tokio::test]
async fn auth_certificate_response_with_duplicate_max_age_is_unavailable() {
    for cache_control in ["max-age=3600, max-age=3600", "max-age=3600, max-age=60"] {
        let harness = Harness::new(FakeReply::raw(
            200,
            Some(cache_control),
            Some("0"),
            certificate_body(&[KEY_A]),
        ));
        assert_error(
            harness.verify(rs256_token(KEY_A, &base_claims())).await,
            ExternalTokenVerificationError::Unavailable,
            &format!("duplicate Cache-Control max-age: {cache_control}"),
        );
        let diagnostics = format!(
            "{:?} {:?}",
            harness.verifier,
            ExternalTokenVerificationError::Unavailable
        );
        for forbidden in [
            cache_control,
            TEST_CERTIFICATE,
            KEY_A,
            FIREBASE_CERTIFICATES_URL,
            "www.googleapis.com",
        ] {
            assert!(
                !diagnostics.contains(forbidden),
                "duplicate max-age diagnostics leaked {forbidden:?}"
            );
        }
    }
}

#[test]
fn auth_production_certificate_transport_policy_disables_redirects_and_enforces_timeouts() {
    use std::time::Duration;

    let evidence = production_certificate_transport_evidence();
    assert_eq!(
        evidence.redirect_policy(),
        ProductionCertificateRedirectPolicy::Disabled
    );
    assert!(evidence.https_only());
    assert_eq!(evidence.connect_timeout(), Duration::from_secs(2));
    assert_eq!(evidence.request_timeout(), Duration::from_secs(5));
    assert_eq!(evidence.approved_endpoint(), FIREBASE_CERTIFICATES_URL);
}

#[test]
fn auth_production_certificate_http_source_constructor_accepts_no_url() -> Result<()> {
    let repo = test_support::FixtureLoader::from_repo_root()?
        .repo_root()
        .to_path_buf();
    let source =
        std::fs::read_to_string(repo.join(
            "backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs",
        ))?;
    let production = std::fs::read_to_string(
        repo.join("backend/crates/identity_access/src/infrastructure/firebase/mod.rs"),
    )?;

    assert!(source.contains("fn firebase_production("));
    assert!(!source.contains("fn from_firebase_production("));
    assert!(source.contains("fn new(policy: CertificateCachePolicy)"));
    assert!(
        !source.contains("certificates_url: &str"),
        "production HTTP source must not accept a certificate URL parameter"
    );
    assert!(source.contains("FIREBASE_CERTIFICATES_URL"));
    assert!(
        !production
            .contains("ReqwestCertificateHttpSource::new(\n        FIREBASE_CERTIFICATES_URL"),
        "build_production_verifier must not pass a URL into the HTTP source constructor"
    );
    assert!(production.contains("ReqwestCertificateHttpSource::new(policy)"));
    Ok(())
}

#[test]
fn auth_production_certificate_transport_factory_and_evidence_share_one_settings_path() -> Result<()>
{
    let repo = test_support::FixtureLoader::from_repo_root()?
        .repo_root()
        .to_path_buf();
    let source =
        std::fs::read_to_string(repo.join(
            "backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs",
        ))?;

    assert!(source.contains("CertificateTransportSettings::firebase_production(policy)?"));
    assert!(source.contains(
        "CertificateTransportSettings::firebase_production(\n        CertificateCachePolicy::firebase_default(),"
    ));
    assert!(source.contains("enum CertificateRedirectPolicy"));
    assert!(
        source.contains("Self::Disabled => builder.redirect(reqwest::redirect::Policy::none())")
    );
    assert!(!source.contains("redirects_disabled"));
    assert!(!source.contains("debug_assert!("));
    Ok(())
}

#[test]
fn auth_production_certificate_transport_evidence_matches_http_source_factory() {
    let evidence = production_certificate_transport_evidence();
    assert_eq!(
        evidence.redirect_policy(),
        ProductionCertificateRedirectPolicy::Disabled
    );
    assert!(evidence.https_only());
    assert_eq!(evidence.approved_endpoint(), FIREBASE_CERTIFICATES_URL);
}

fn certificate_body(key_ids: &[&str]) -> Vec<u8> {
    let certificates: BTreeMap<_, _> = key_ids
        .iter()
        .map(|key_id| ((*key_id).to_owned(), TEST_CERTIFICATE.to_owned()))
        .collect();
    serde_json::to_vec(&certificates).expect("certificate body")
}

#[derive(Debug)]
struct VerifierSpy {
    calls: AtomicUsize,
    outcome: ExternalTokenVerificationError,
}

impl VerifierSpy {
    fn new(outcome: ExternalTokenVerificationError) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            outcome,
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl ExternalTokenVerifier for VerifierSpy {
    async fn verify(
        &self,
        _token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(self.outcome)
    }
}

#[derive(Debug)]
struct FixedCorrelationIdProvider {
    correlation_id: RequestCorrelationId,
}

impl FixedCorrelationIdProvider {
    fn fallback() -> Self {
        Self {
            correlation_id: RequestCorrelationId::new(FALLBACK_CORRELATION_ID.to_owned())
                .expect("fixed fallback correlation ID"),
        }
    }
}

impl CorrelationIdProvider for FixedCorrelationIdProvider {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        self.correlation_id.clone()
    }
}

async fn extension_probe(request: AxumRequest) -> StatusCode {
    if request
        .extensions()
        .get::<VerifiedExternalPrincipal>()
        .is_none()
        || request.extensions().get::<SecretBearerToken>().is_some()
    {
        StatusCode::INTERNAL_SERVER_ERROR
    } else {
        StatusCode::NO_CONTENT
    }
}

fn middleware_app(verifier: Arc<dyn ExternalTokenVerifier>) -> Router {
    let state = ExternalAuthState::new(verifier, Arc::new(FixedCorrelationIdProvider::fallback()));
    Router::new()
        .route("/", get(extension_probe))
        .layer(middleware::from_fn_with_state(state, require_external_auth))
}

async fn send_request(
    verifier: Arc<dyn ExternalTokenVerifier>,
    authorization_values: &[String],
) -> Result<(StatusCode, HeaderMap, String)> {
    send_request_with_correlation(verifier, authorization_values, None).await
}

async fn send_request_with_correlation(
    verifier: Arc<dyn ExternalTokenVerifier>,
    authorization_values: &[String],
    correlation_id: Option<RequestCorrelationId>,
) -> Result<(StatusCode, HeaderMap, String)> {
    let app = middleware_app(verifier);
    let mut request = Request::builder().uri("/").body(Body::empty())?;
    if let Some(correlation_id) = correlation_id {
        request.extensions_mut().insert(correlation_id);
    }
    for value in authorization_values {
        request
            .headers_mut()
            .append(AUTHORIZATION, HeaderValue::from_str(value)?);
    }
    let response = app.oneshot(request).await?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await?.to_bytes();
    Ok((status, headers, String::from_utf8(body.to_vec())?))
}

#[tokio::test]
async fn auth_bearer_header_parsing_matrix_rejects_before_verification() -> Result<()> {
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let invalid_cases = [
        Vec::<String>::new(),
        vec!["Basic abc".to_owned()],
        vec!["Bearer ".to_owned()],
        vec!["Bearer a b".to_owned()],
        vec!["Bearer a,b".to_owned()],
        vec!["Bearer  a".to_owned()],
        vec!["Bearer a.b.c trailing".to_owned()],
        vec!["Bearer a.b.c".to_owned(), "Bearer d.e.f".to_owned()],
    ];
    for values in invalid_cases {
        let (status, _, _) = send_request(spy.clone(), &values).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        spy.calls(),
        0,
        "missing, malformed, multiple, and comma-joined credentials never invoke verifier"
    );
    Ok(())
}

#[tokio::test]
async fn auth_oversized_authorization_field_is_rejected_before_verification() -> Result<()> {
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let oversized = format!("Bearer {}", "a".repeat(MAX_AUTHORIZATION_FIELD_BYTES));
    let (status, _, _) = send_request(spy.clone(), &[oversized]).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(spy.calls(), 0);
    Ok(())
}

#[tokio::test]
async fn auth_exact_sixteen_kib_token_boundary_reaches_verifier() -> Result<()> {
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let exact = format!("Bearer {}", "a".repeat(MAX_SECRET_BEARER_TOKEN_BYTES));
    assert_eq!(exact.len(), MAX_AUTHORIZATION_FIELD_BYTES);
    let (status, _, _) = send_request(spy.clone(), &[exact]).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(spy.calls(), 1, "exact 16 KiB JWT reaches the verifier");
    Ok(())
}

#[tokio::test]
async fn auth_bearer_scheme_is_ascii_case_insensitive() -> Result<()> {
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    for scheme in ["Bearer", "bearer", "BEARER", "BeArEr"] {
        let (status, _, body) = send_request(spy.clone(), &[format!("{scheme} a.b.c")]).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.contains("\"code\":\"invalid_token\""));
    }
    assert_eq!(spy.calls(), 4);
    Ok(())
}

#[tokio::test]
async fn auth_success_attaches_only_verified_external_principal() -> Result<()> {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    let token = rs256_token(KEY_A, &base_claims());
    let verifier = harness.verifier.as_external_verifier();
    let (status, _, body) = send_request(verifier, &[format!("Bearer {token}")]).await?;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_empty());
    Ok(())
}

#[tokio::test]
async fn auth_public_error_mapping_preserves_canonical_outcomes_and_challenge() -> Result<()> {
    let missing_spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let (missing_status, missing_headers, missing_body) =
        send_request(missing_spy.clone(), &[]).await?;
    assert_eq!(missing_status, StatusCode::UNAUTHORIZED);
    assert!(missing_body.contains("\"code\":\"authentication_required\""));
    assert_eq!(missing_spy.calls(), 0);
    assert_eq!(
        missing_headers.get(WWW_AUTHENTICATE),
        Some(&HeaderValue::from_static("Bearer"))
    );
    assert_eq!(missing_headers.get_all(WWW_AUTHENTICATE).iter().count(), 1);

    for (error, code, status) in [
        (
            ExternalTokenVerificationError::ExpiredCredential,
            "token_expired",
            StatusCode::UNAUTHORIZED,
        ),
        (
            ExternalTokenVerificationError::InvalidCredential,
            "invalid_token",
            StatusCode::UNAUTHORIZED,
        ),
        (
            ExternalTokenVerificationError::Unavailable,
            "authentication_unavailable",
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        let spy = Arc::new(VerifierSpy::new(error));
        let (actual_status, headers, body) =
            send_request(spy.clone(), &["Bearer a.b.c".to_owned()]).await?;
        assert_eq!(actual_status, status);
        assert!(body.contains(&format!("\"code\":\"{code}\"")));
        assert!(body.contains(&format!("\"messageId\":\"error.{code}\"")));
        assert!(body.contains("\"correlationId\":"));
        assert_eq!(spy.calls(), 1);
        if status == StatusCode::UNAUTHORIZED {
            assert_eq!(
                headers.get(WWW_AUTHENTICATE),
                Some(&HeaderValue::from_static("Bearer"))
            );
            assert_eq!(headers.get_all(WWW_AUTHENTICATE).iter().count(), 1);
        } else {
            assert!(headers.get(WWW_AUTHENTICATE).is_none());
        }
    }
    Ok(())
}

#[tokio::test]
async fn auth_failed_unknown_kid_refresh_maps_to_authentication_unavailable() -> Result<()> {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime certificate cache");
    harness
        .source
        .set_reply(FakeReply::Error(CertificateHttpSourceError::Transport));
    harness.clock.advance_micros(3_240 * 1_000_000);

    let token = rs256_token(KEY_B, &base_claims());
    let verifier = harness.verifier.as_external_verifier();
    let (status, headers, body) = send_request(verifier, &[format!("Bearer {token}")]).await?;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(headers.get(WWW_AUTHENTICATE).is_none());
    assert_eq!(headers.get_all(WWW_AUTHENTICATE).iter().count(), 0);
    assert_eq!(
        serde_json::from_str::<Value>(&body)?,
        json!({
            "code": "authentication_unavailable",
            "messageId": "error.authentication_unavailable",
            "correlationId": FALLBACK_CORRELATION_ID,
        })
    );
    assert_eq!(harness.source.request_count(), 2);

    let diagnostics = format!(
        "{:?} {:?}",
        harness.verifier,
        ExternalTokenVerificationError::Unavailable
    );
    for forbidden in [
        token.as_str(),
        KEY_B,
        ISSUER,
        "Case-Sensitive_Subject-001",
        TEST_CERTIFICATE,
        FIREBASE_CERTIFICATES_URL,
        "internal error",
    ] {
        assert!(
            !body.contains(forbidden),
            "public response leaked trust input"
        );
        assert!(
            !diagnostics.contains(forbidden),
            "bounded diagnostics leaked trust input"
        );
    }
    Ok(())
}

#[tokio::test]
async fn auth_supplied_correlation_id_is_preserved_in_canonical_error_body() -> Result<()> {
    const SUPPLIED: &str = "A0000000-0000-4000-8000-0000000000AB";
    let supplied =
        RequestCorrelationId::new(SUPPLIED.to_owned()).expect("bounded supplied correlation ID");
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let (status, headers, body) =
        send_request_with_correlation(spy, &["Bearer MARKER_TOKEN".to_owned()], Some(supplied))
            .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        headers.get(WWW_AUTHENTICATE),
        Some(&HeaderValue::from_static("Bearer"))
    );
    assert_eq!(headers.get_all(WWW_AUTHENTICATE).iter().count(), 1);

    let body: Value = serde_json::from_str(&body)?;
    assert_eq!(
        body,
        json!({
            "code": "invalid_token",
            "messageId": "error.invalid_token",
            "correlationId": SUPPLIED,
        })
    );
    let serialized = body.to_string();
    for forbidden in [
        "MARKER_TOKEN",
        "claim",
        "issuer",
        "subject",
        "kid",
        "certificate",
        "https://",
        "internal error",
    ] {
        assert!(
            !serialized.contains(forbidden),
            "canonical auth error leaked {forbidden:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn auth_invalid_token_reasons_share_one_bounded_invalid_token_shape() -> Result<()> {
    let harness = Harness::new(FakeReply::certificates(&[KEY_A], 3_600));
    harness
        .verify(rs256_token(KEY_A, &base_claims()))
        .await
        .expect("prime fresh certificate cache");

    let wrong_audience = claims_with(|claims| {
        claims.insert("aud".to_owned(), Value::String("other-project".to_owned()));
    });
    let mut bad_signature = rs256_token(KEY_A, &base_claims()).into_bytes();
    let last = bad_signature.last_mut().expect("signature byte");
    *last = if *last == b'a' { b'b' } else { b'a' };
    let tokens = [
        rs256_token(KEY_A, &wrong_audience),
        String::from_utf8(bad_signature).expect("ASCII compact token"),
        rs256_token(KEY_B, &base_claims()),
    ];
    let verifier = harness.verifier.as_external_verifier();
    for token in tokens {
        let (status, headers, body) =
            send_request(Arc::clone(&verifier), &[format!("Bearer {token}")]).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            headers.get(WWW_AUTHENTICATE),
            Some(&HeaderValue::from_static("Bearer"))
        );
        assert!(body.contains("\"code\":\"invalid_token\""));
        assert!(body.contains("\"messageId\":\"error.invalid_token\""));
        for forbidden in [
            "aud",
            "signature",
            KEY_B,
            ISSUER,
            "Case-Sensitive_Subject-001",
        ] {
            assert!(!body.contains(forbidden));
        }
    }
    assert_eq!(
        harness.source.request_count(),
        1,
        "unknown key against fresh set performs no refresh"
    );
    Ok(())
}

#[tokio::test]
async fn auth_errors_and_debug_output_never_echo_sensitive_markers() -> Result<()> {
    const MARKERS: &[&str] = &[
        "MARKER_RAW_JWT",
        "MARKER_SUBJECT",
        "MARKER_KID",
        "MARKER_CERTIFICATE",
        "MARKER_TRUST_HOST",
    ];
    let spy = Arc::new(VerifierSpy::new(
        ExternalTokenVerificationError::InvalidCredential,
    ));
    let (_, headers, body) =
        send_request(spy.clone(), &["Bearer MARKER_RAW_JWT".to_owned()]).await?;
    let headers_debug = format!("{headers:?}");
    let verifier_debug = format!("{spy:?}");
    let error_debug = format!("{:?}", ExternalTokenVerificationError::InvalidCredential);
    let error_display = ExternalTokenVerificationError::InvalidCredential.to_string();
    for marker in MARKERS {
        assert!(!body.contains(marker));
        assert!(!headers_debug.contains(marker));
        assert!(!verifier_debug.contains(marker));
        assert!(!error_debug.contains(marker));
        assert!(!error_display.contains(marker));
    }

    let harness = Harness::new(FakeReply::raw(
        200,
        Some("max-age=3600"),
        Some("0"),
        format!(r#"{{"MARKER_KID":"{TEST_CERTIFICATE}MARKER_CERTIFICATE"}}"#).into_bytes(),
    ));
    let cache_debug = format!("{:?}", harness.verifier);
    for marker in MARKERS {
        assert!(!cache_debug.contains(marker));
    }
    Ok(())
}

fn verifier_for(project_id: &str) -> Arc<FirebaseVerifierHandle> {
    let issuer = format!("https://securetoken.google.com/{project_id}");
    let source = Arc::new(FakeCertificateSource::new(FakeReply::certificates(
        &[KEY_A],
        3_600,
    )));
    let clock = Arc::new(ControllableClock::new(NOW_MICROS));
    let settings = FirebaseVerifierSettings::new(
        project_id.to_owned(),
        issuer,
        FIREBASE_CERTIFICATES_URL.to_owned(),
    )
    .expect("project settings");
    let jitter = Arc::new(FixedCertificateRefreshJitter::new(0).expect("jitter"));
    build_firebase_verifier_with_dependencies(settings, source, clock, jitter).expect("verifier")
}

fn token_for(iss_project: &str, aud_project: &str) -> String {
    rs256_token(
        KEY_A,
        &json!({
            "iss": format!("https://securetoken.google.com/{iss_project}"),
            "aud": aud_project,
            "sub": "synthetic-subject",
            "exp": NOW_SECONDS + 3_600,
            "iat": NOW_SECONDS,
            "auth_time": NOW_SECONDS - 30,
            "nbf": NOW_SECONDS - 60
        }),
    )
}

async fn verify_project_token(
    verifier: &FirebaseVerifierHandle,
    token: String,
) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
    let secret = SecretBearerToken::new(token)
        .map_err(|_| ExternalTokenVerificationError::InvalidCredential)?;
    verifier.verify(&secret).await
}

#[tokio::test]
async fn issuer_mismatch_stays_invalid() {
    let production = verifier_for("lewo-prod");
    let isolated = verifier_for("lewo-test");
    verify_project_token(&production, token_for("lewo-prod", "lewo-prod"))
        .await
        .expect("matching production token");
    verify_project_token(&isolated, token_for("lewo-test", "lewo-test"))
        .await
        .expect("matching isolated token");
    for (verifier, iss_project, aud_project) in [
        (&production, "lewo-test", "lewo-prod"),
        (&production, "lewo-prod", "lewo-test"),
        (&production, "lewo-test", "lewo-test"),
        (&isolated, "lewo-prod", "lewo-test"),
        (&isolated, "lewo-test", "lewo-prod"),
        (&isolated, "lewo-prod", "lewo-prod"),
    ] {
        let error = verify_project_token(verifier, token_for(iss_project, aud_project))
            .await
            .expect_err("cross-project token");
        assert!(matches!(
            error,
            ExternalTokenVerificationError::InvalidCredential
        ));
        assert!(!error.to_string().contains("synthetic-subject"));
    }
}

#[test]
fn auth_module_boundaries_remain_provider_neutral() -> Result<()> {
    let repo = test_support::FixtureLoader::from_repo_root()?
        .repo_root()
        .to_path_buf();
    let port =
        std::fs::read_to_string(repo.join(
            "backend/crates/identity_access/src/application/ports/external_token_verifier.rs",
        ))?;
    for forbidden_import in [
        "use firebase",
        "use jsonwebtoken",
        "use reqwest",
        "use hyper",
        "use axum",
        "use sqlx",
        "use std::env",
    ] {
        assert!(
            !port.contains(forbidden_import),
            "application port contains forbidden dependency: {forbidden_import}"
        );
    }

    let middleware = std::fs::read_to_string(
        repo.join("backend/crates/api_runtime/src/http/auth_middleware.rs"),
    )?;
    assert!(!middleware.contains("identity_access::infrastructure"));
    for forbidden in [
        "firebase_verifier",
        "FirebaseVerifier",
        "CertificateHttpSource",
        "FIREBASE_CERTIFICATES_URL",
    ] {
        assert!(
            !middleware.contains(forbidden),
            "API middleware can select provider trust source through {forbidden}"
        );
    }

    for relative in [
        "backend/crates/identity_access/Cargo.toml",
        "backend/crates/api_runtime/Cargo.toml",
        "backend/crates/shared_kernel/Cargo.toml",
        "backend/crates/language_profile/Cargo.toml",
        "backend/crates/onboarding/Cargo.toml",
    ] {
        let manifest = std::fs::read_to_string(repo.join(relative))?;
        assert!(
            !manifest.contains("test_support"),
            "production manifest depends on test_support: {relative}"
        );
    }
    Ok(())
}
