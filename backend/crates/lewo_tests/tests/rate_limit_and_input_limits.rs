//! T249 rate-limit and input-limit suite (`rate_limit_*`).
//!
//! Covers FM-SEC-001/002 and quickstart §3 against the four protected routes:
//! event/mutation body limits, ScreenDocument serialized response limit, JWT
//! header limit, decode/collection limits, trusted-proxy parser, GCRA limiter,
//! and guided/full middleware registration (T136–T140, T247, T248).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use api_runtime::config::settings::{
    DEFAULT_AUTH_EVENTS_PER_MINUTE, DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
    DEFAULT_AUTH_READS_PER_MINUTE, DEFAULT_EVENT_ENVELOPE_MAX_BYTES, DEFAULT_JWT_MAX_BYTES,
    DEFAULT_PREAUTH_REQUESTS_PER_MINUTE, DEFAULT_PROFILE_MUTATION_MAX_BYTES,
    DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, RateLimitSettings, TrustedProxyPeer,
};
use api_runtime::http::decode_limits::{
    DEFAULT_JSON_NESTING_DEPTH, DecodeLimits, InspectJsonError, MAX_JSON_DECODE_BODY_BYTES,
    MAX_TYPESPEC_COLLECTION_ITEMS, MAX_TYPESPEC_STRING_CHARS, inspect_json_bytes,
};
use api_runtime::http::rate_limit::{
    AUTHENTICATED_MAX_KEYS, AuthenticatedQuota, GuidedRateLimitState, IDLE_EVICTION,
    PRE_AUTH_MAX_KEYS, RateLimitClock, RateLimitDecision,
};
use api_runtime::http::router::{
    GuidedRouteControls, with_full_route_controls, with_guided_route_controls,
};
use api_runtime::http::routes::onboarding_events::{
    IssuedDocumentTimingLookup, IssuedDocumentTimingLookupError,
};
use api_runtime::http::routes::onboarding_screens::screen_document_bytes_exceed_limit;
use api_runtime::http::routes::{
    LanguageProfileRouteState, OnboardingEventRouteState, language_profile_routes,
    onboarding_event_routes,
};
use api_runtime::http::trusted_proxy::{
    AbuseScopeError, ForwardedParseError, TrustedProxyState, resolve_abuse_scope,
};
use api_runtime::http::{
    CorrelationIdProvider, MAX_AUTHORIZATION_FIELD_BYTES, RequestCorrelationId,
    authorization_exceeds_jwt_limit, reject_oversized_bearer,
};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::header::{self, AUTHORIZATION, HeaderMap, HeaderValue};
use axum::http::{Request, StatusCode};
use axum::middleware;
use axum::routing::{get, post};
use http_body_util::BodyExt;
use identity_access::application::ports::{
    AppendIdentityAuditRecord, ExternalIdentity, IdentityAudit, IdentityAuditAppended,
    IdentityAuditError, IdentityResolutionApplicationError, IdentityResolutionExecutionContext,
    IdentityResolutionTransaction, IdentityResolutionUnitOfWork, MAX_SECRET_BEARER_TOKEN_BYTES,
    MappingRuleVersion,
};
use identity_access::application::{
    AuthorizeActiveUser, IdentityAuditPolicy, MappingConflictAlert, ResolveProductUser,
};
use language_profile::application::mutate_language_profile::{
    ProfileMutationPersistenceError, ProfileMutationSession, ProfileMutationSessionFactory,
};
use language_profile::application::ports::catalogue_repository::{
    CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
};
use language_profile::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
};
use language_profile::application::{
    LanguageProfileReadRepository, LanguageProfileReadRepositoryError, MutateLanguageProfile,
    ProfileAuditPolicy, ReadLanguageProfile, StoredActiveLanguageProfile,
};
use language_profile::domain::catalogue::{CatalogueVersion, LanguageOptionId, ValidatedCatalogue};
use onboarding::application::ingest_onboarding_event::{
    ClassifiedOnboardingEventPersist, IngestOnboardingEvent, IngestOnboardingEventPersistOutcome,
    OnboardingEventIngestionRepository, OnboardingEventIngestionRepositoryError,
};
use onboarding::application::ports::{
    AppendOnboardingAuditRecord, ExperimentAssignment, ExperimentAssignmentRepository,
    ExperimentAssignmentRepositoryError, OnboardingAudit, OnboardingAuditAppended,
    OnboardingAuditError, PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
    TimingAnchorVerifier, VerifyTimingAnchorCommand, VerifyTimingAnchorError,
};
use onboarding::application::{IssuedDocumentTimingContext, OnboardingAuditPolicy};
use onboarding::domain::screen_document::ScreenDocumentId;
use shared_kernel::{ProductUserId, ServerInstant};
use tower::ServiceExt;

const HMAC_KEY: [u8; 32] = [0x44; 32];
const TRUSTED_PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8443);
const UNTRUSTED_PEER: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)), 443);
const OWNER_A: ProductUserId = ProductUserId::from_bytes([0x11; 16]);
const OWNER_B: ProductUserId = ProductUserId::from_bytes([0x22; 16]);
const LANGUAGE_PROFILE_PATH: &str = "/api/v1/language-profile";
const LANGUAGE_PROFILE_MUTATIONS_PATH: &str = "/api/v1/language-profile/mutations";
const SCREEN_RESOLVE_PATH: &str = "/api/v1/onboarding/screen-documents:resolve";
const ONBOARDING_EVENTS_PATH: &str = "/api/v1/onboarding/events";
const CORRELATION: &str = "00000000-0000-4000-8000-000000000090";
const SPOOFED_XFF: &str = "192.0.2.55";

const PROTECTED_ROUTES: [(&str, &str); 4] = [
    ("GET", LANGUAGE_PROFILE_PATH),
    ("POST", LANGUAGE_PROFILE_MUTATIONS_PATH),
    ("POST", SCREEN_RESOLVE_PATH),
    ("POST", ONBOARDING_EVENTS_PATH),
];

#[derive(Debug)]
struct FixedCorrelation;

impl CorrelationIdProvider for FixedCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("fixed correlation")
    }
}

struct UnusedIdentityAudit;

#[async_trait]
impl IdentityAudit for UnusedIdentityAudit {
    async fn append(
        &self,
        _record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        Ok(IdentityAuditAppended)
    }
}

struct UnusedResolution;

#[async_trait]
impl IdentityResolutionUnitOfWork for UnusedResolution {
    async fn begin_and_lock(
        &self,
        _external_identity: &ExternalIdentity,
        _context: IdentityResolutionExecutionContext,
    ) -> Result<Box<dyn IdentityResolutionTransaction>, IdentityResolutionApplicationError> {
        Err(IdentityResolutionApplicationError::PolicyDecisionUnavailable)
    }
}

struct UnusedProfiles;

#[async_trait]
impl LanguageProfileReadRepository for UnusedProfiles {
    async fn load_active_language_profile(
        &self,
        _product_user_id: ProductUserId,
    ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError> {
        Ok(None)
    }
}

struct UnusedCatalogues;

#[async_trait]
impl CatalogueRepository for UnusedCatalogues {
    async fn load_active_published_catalogue(
        &self,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        Ok(None)
    }

    async fn load_published_version(
        &self,
        _catalogue_version: CatalogueVersion,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        Ok(None)
    }

    async fn load_current_option_support(
        &self,
        _language_option_id: LanguageOptionId,
    ) -> Result<Option<language_profile::domain::catalogue::RoleSupport>, CatalogueRepositoryError>
    {
        Ok(None)
    }

    async fn publish(
        &self,
        _catalogue: &ValidatedCatalogue,
    ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
        Err(CatalogueRepositoryError::Unavailable)
    }
}

struct UnusedProfileAudit;

#[async_trait]
impl ProfileAudit for UnusedProfileAudit {
    async fn append(
        &self,
        _record: AppendProfileAuditRecord,
    ) -> Result<ProfileAuditAppended, ProfileAuditError> {
        Ok(ProfileAuditAppended)
    }
}

struct UnusedMutationSessions;

#[async_trait]
impl ProfileMutationSessionFactory for UnusedMutationSessions {
    async fn open(
        &self,
        _product_user_id: ProductUserId,
    ) -> Result<Box<dyn ProfileMutationSession>, ProfileMutationPersistenceError> {
        Err(ProfileMutationPersistenceError::Unavailable)
    }
}

struct UnusedOnboardingAudit;

#[async_trait]
impl OnboardingAudit for UnusedOnboardingAudit {
    async fn append(
        &self,
        _record: AppendOnboardingAuditRecord,
    ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
        Ok(OnboardingAuditAppended)
    }
}

struct UnusedEvents;

#[async_trait]
impl OnboardingEventIngestionRepository for UnusedEvents {
    async fn receipt_instant(
        &self,
    ) -> Result<ServerInstant, OnboardingEventIngestionRepositoryError> {
        Err(OnboardingEventIngestionRepositoryError::Unavailable)
    }

    async fn has_counted_exposure(
        &self,
        _product_user_id: ProductUserId,
    ) -> Result<bool, OnboardingEventIngestionRepositoryError> {
        Err(OnboardingEventIngestionRepositoryError::Unavailable)
    }

    async fn ingest(
        &self,
        _command: ClassifiedOnboardingEventPersist,
    ) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError> {
        Err(OnboardingEventIngestionRepositoryError::Unavailable)
    }
}

struct UnusedAssignments;

#[async_trait]
impl ExperimentAssignmentRepository for UnusedAssignments {
    async fn load_language_profile_onboarding_assignment(
        &self,
        _product_user_id: ProductUserId,
    ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
        Ok(None)
    }

    async fn persist_language_profile_onboarding_assignment(
        &self,
        _command: PersistExperimentAssignment,
    ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError> {
        Err(ExperimentAssignmentRepositoryError::Unavailable)
    }
}

struct UnusedVerifier;

impl TimingAnchorVerifier for UnusedVerifier {
    fn verify(
        &self,
        _command: &VerifyTimingAnchorCommand,
    ) -> Result<onboarding::application::ports::TimingAnchorVerifyOutcome, VerifyTimingAnchorError>
    {
        Err(VerifyTimingAnchorError::Unavailable)
    }
}

struct UnusedIssuedDocuments;

#[async_trait]
impl IssuedDocumentTimingLookup for UnusedIssuedDocuments {
    async fn lookup(
        &self,
        _owner: ProductUserId,
        _document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
        Ok(None)
    }
}

fn dummy_resolve_product_user() -> ResolveProductUser {
    let audit = IdentityAuditPolicy::new(Arc::new(UnusedIdentityAudit), "system", "rule-v1")
        .expect("identity audit policy");
    ResolveProductUser::new(
        Arc::new(UnusedResolution),
        AuthorizeActiveUser::new(audit.clone()),
        audit.clone(),
        MappingConflictAlert::new(audit),
        MappingRuleVersion::new("mapping-v1".to_owned()).expect("mapping rule"),
    )
}

fn dummy_language_profile_routes() -> Router {
    let catalogues = Arc::new(UnusedCatalogues);
    language_profile_routes(LanguageProfileRouteState::new(
        dummy_resolve_product_user(),
        ReadLanguageProfile::new(Arc::new(UnusedProfiles), Arc::clone(&catalogues) as Arc<_>),
        MutateLanguageProfile::new(
            Arc::new(UnusedMutationSessions),
            catalogues,
            ProfileAuditPolicy::new(Arc::new(UnusedProfileAudit), "rule-v1")
                .expect("profile audit policy"),
        ),
        Arc::new(FixedCorrelation),
    ))
}

fn dummy_event_routes() -> Router {
    onboarding_event_routes(OnboardingEventRouteState::new(
        dummy_resolve_product_user(),
        IngestOnboardingEvent::new(
            Arc::new(UnusedEvents),
            Arc::new(UnusedAssignments),
            Arc::new(UnusedVerifier),
            OnboardingAuditPolicy::new(Arc::new(UnusedOnboardingAudit), "rule-v1")
                .expect("onboarding audit policy"),
        ),
        Arc::new(UnusedIssuedDocuments),
        Arc::new(FixedCorrelation),
    ))
}

fn approved_settings() -> RateLimitSettings {
    RateLimitSettings {
        authenticated_reads_per_minute: DEFAULT_AUTH_READS_PER_MINUTE,
        authenticated_mutations_per_minute: DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
        authenticated_events_per_minute: DEFAULT_AUTH_EVENTS_PER_MINUTE,
        pre_authenticated_requests_per_minute: DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
    }
}

fn tiny_settings(pre_auth: u32, reads: u32, mutations: u32, events: u32) -> RateLimitSettings {
    RateLimitSettings {
        authenticated_reads_per_minute: reads,
        authenticated_mutations_per_minute: mutations,
        authenticated_events_per_minute: events,
        pre_authenticated_requests_per_minute: pre_auth,
    }
}

fn abuse_scope(ip: IpAddr) -> api_runtime::http::trusted_proxy::AbuseScope {
    resolve_abuse_scope(
        SocketAddr::new(ip, 443),
        &TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
        &HeaderMap::new(),
        &HMAC_KEY,
    )
    .expect("untrusted socket scope")
}

fn controls(state: GuidedRateLimitState) -> GuidedRouteControls {
    GuidedRouteControls {
        trusted_proxy: TrustedProxyState::from_parts(
            TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
            HMAC_KEY,
        ),
        rate_limits: state,
        decode_limits: DecodeLimits::approved(),
    }
}

fn stub_protected_router(state: GuidedRateLimitState, full: bool) -> Router {
    let inner = Router::new()
        .route(
            LANGUAGE_PROFILE_PATH,
            get(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            LANGUAGE_PROFILE_MUTATIONS_PATH,
            post(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            SCREEN_RESOLVE_PATH,
            post(|| async { StatusCode::NO_CONTENT }),
        )
        .route(
            ONBOARDING_EVENTS_PATH,
            post(|| async { StatusCode::NO_CONTENT }),
        )
        .route("/live", get(|| async { StatusCode::OK }));
    let wired = if full {
        with_full_route_controls(inner, controls(state))
    } else {
        with_guided_route_controls(inner, controls(state))
    };
    wired.layer(middleware::from_fn(reject_oversized_bearer))
}

fn assert_no_address_leak(rendered: &str) {
    for needle in [
        "203.0.113",
        "198.51.100",
        "192.0.2.55",
        "10.0.0.1",
        "2001:db8",
        SPOOFED_XFF,
    ] {
        assert!(
            !rendered.contains(needle),
            "must not echo address {needle} in {rendered}"
        );
    }
}

async fn send(
    app: Router,
    mut request: Request<Body>,
    peer: Option<SocketAddr>,
    owner: Option<ProductUserId>,
) -> (StatusCode, String, Option<String>) {
    if let Some(peer) = peer {
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    if let Some(owner) = owner {
        request.extensions_mut().insert(owner);
    }
    let response = app.oneshot(request).await.expect("oneshot");
    let status = response.status();
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (
        status,
        String::from_utf8(body.to_vec()).expect("utf8"),
        retry_after,
    )
}

fn bearer_value(credential_bytes: usize) -> HeaderValue {
    HeaderValue::from_str(&format!("Bearer {}", "a".repeat(credential_bytes)))
        .expect("printable bearer")
}

fn padded_json_object(len: usize) -> Vec<u8> {
    let mut bytes = vec![b' '; len];
    bytes[0] = b'{';
    bytes[len - 1] = b'}';
    bytes
}

fn nested_arrays(depth: u32) -> String {
    let mut document = String::new();
    for _ in 0..depth {
        document.push('[');
    }
    document.push('0');
    for _ in 0..depth {
        document.push(']');
    }
    document
}

fn collection_json(items: usize) -> String {
    format!(
        "[{}]",
        std::iter::repeat_n("0", items)
            .collect::<Vec<_>>()
            .join(",")
    )
}

#[test]
fn rate_limit_approved_quotas_and_input_ceilings_match_cl_002() {
    let settings = approved_settings();
    assert_eq!(settings.authenticated_reads_per_minute, 60);
    assert_eq!(settings.authenticated_mutations_per_minute, 10);
    assert_eq!(settings.authenticated_events_per_minute, 60);
    assert_eq!(settings.pre_authenticated_requests_per_minute, 120);
    assert_eq!(DEFAULT_AUTH_READS_PER_MINUTE, 60);
    assert_eq!(DEFAULT_AUTH_MUTATIONS_PER_MINUTE, 10);
    assert_eq!(DEFAULT_AUTH_EVENTS_PER_MINUTE, 60);
    assert_eq!(DEFAULT_PREAUTH_REQUESTS_PER_MINUTE, 120);
    assert_eq!(PRE_AUTH_MAX_KEYS, 10_000);
    assert_eq!(AUTHENTICATED_MAX_KEYS, 5_000);
    assert_eq!(IDLE_EVICTION, Duration::from_secs(600));
    assert_eq!(DEFAULT_JWT_MAX_BYTES, 16 * 1024);
    assert_eq!(DEFAULT_EVENT_ENVELOPE_MAX_BYTES, 16 * 1024);
    assert_eq!(DEFAULT_PROFILE_MUTATION_MAX_BYTES, 64 * 1024);
    assert_eq!(DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, 256 * 1024);
    assert_eq!(MAX_SECRET_BEARER_TOKEN_BYTES, 16 * 1024);
    assert_eq!(
        MAX_AUTHORIZATION_FIELD_BYTES,
        MAX_SECRET_BEARER_TOKEN_BYTES + b"Bearer ".len()
    );
}

#[test]
fn rate_limit_gcra_rejects_the_next_request_after_burst_and_refills() {
    let clock = RateLimitClock::production();
    let state =
        GuidedRateLimitState::from_settings_with_clock(&tiny_settings(2, 2, 1, 1), clock.clone());
    let scope = abuse_scope(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)));
    state.check_pre_auth(scope).expect("1");
    state.check_pre_auth(scope).expect("2");
    let denied = state.check_pre_auth(scope).expect_err("burst exhausted");
    assert!(matches!(denied, RateLimitDecision::Exceeded { .. }));
    assert!(denied.retry_after_seconds() >= 1);
    clock.advance(Duration::from_secs(31));
    state
        .check_pre_auth(scope)
        .expect("one cell replenished after 30s");
}

#[test]
fn rate_limit_authenticated_quotas_are_isolated_by_user_and_class() {
    let state = GuidedRateLimitState::from_settings_with_clock(
        &tiny_settings(120, 1, 1, 1),
        RateLimitClock::production(),
    );
    state
        .check_authenticated(OWNER_A, AuthenticatedQuota::Read)
        .expect("a read");
    state
        .check_authenticated(OWNER_B, AuthenticatedQuota::Read)
        .expect("b independent");
    state
        .check_authenticated(OWNER_A, AuthenticatedQuota::Read)
        .expect_err("a read exhausted");
    state
        .check_authenticated(OWNER_A, AuthenticatedQuota::Mutation)
        .expect("mutation class is separate");
    state
        .check_authenticated(OWNER_A, AuthenticatedQuota::Event)
        .expect("event class is separate");
}

#[test]
fn rate_limit_unseen_key_is_rejected_when_map_is_full() {
    let state = GuidedRateLimitState::from_settings_with_caps(
        &tiny_settings(120, 60, 10, 60),
        RateLimitClock::production(),
        1,
        1,
    );
    let first = abuse_scope(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)));
    let second = abuse_scope(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 2)));
    state.check_pre_auth(first).expect("first key admitted");
    let full = state.check_pre_auth(second).expect_err("map full");
    assert!(matches!(full, RateLimitDecision::MapFull { .. }));
    assert_eq!(full.retry_after_seconds(), 600);
    state
        .check_pre_auth(first)
        .expect("existing key still served");
    assert_eq!(state.pre_auth_len(), 1);
}

#[test]
fn rate_limit_idle_entries_evict_after_ten_minutes() {
    let clock = RateLimitClock::production();
    let state = GuidedRateLimitState::from_settings_with_caps(
        &tiny_settings(120, 60, 10, 60),
        clock.clone(),
        1,
        1,
    );
    let first = abuse_scope(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));
    let second = abuse_scope(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2)));
    state.check_pre_auth(first).expect("occupy");
    clock.advance(IDLE_EVICTION);
    state
        .check_pre_auth(second)
        .expect("idle first key evicted");
    assert_eq!(state.pre_auth_len(), 1);
}

#[test]
fn rate_limit_fresh_burst_after_process_restart() {
    let settings = tiny_settings(1, 60, 10, 60);
    let scope = abuse_scope(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 99)));
    let first =
        GuidedRateLimitState::from_settings_with_clock(&settings, RateLimitClock::production());
    first.check_pre_auth(scope).expect("burst");
    first.check_pre_auth(scope).expect_err("exhausted");
    let restarted =
        GuidedRateLimitState::from_settings_with_clock(&settings, RateLimitClock::production());
    restarted
        .check_pre_auth(scope)
        .expect("in-memory buckets reset");
}

#[test]
fn rate_limit_debug_does_not_echo_keys_or_addresses() {
    let state = GuidedRateLimitState::from_settings(&approved_settings());
    let rendered = format!("{state:?}");
    assert!(rendered.contains("GuidedRateLimitState"));
    assert_no_address_leak(&rendered);
    let scope = abuse_scope(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 50)));
    assert_no_address_leak(&format!("{scope:?}"));
}

#[test]
fn rate_limit_ipv6_slash64_collapses_hosts_in_the_same_prefix() {
    let peer = TrustedProxyPeer::Ip(TRUSTED_PEER.ip());
    let headers = HeaderMap::new();
    let a = resolve_abuse_scope(
        SocketAddr::new("2001:db8:1::1".parse().expect("ip"), 443),
        &peer,
        &headers,
        &HMAC_KEY,
    )
    .expect("a");
    let b = resolve_abuse_scope(
        SocketAddr::new("2001:db8:1::2".parse().expect("ip"), 443),
        &peer,
        &headers,
        &HMAC_KEY,
    )
    .expect("b");
    let c = resolve_abuse_scope(
        SocketAddr::new("2001:db8:2::1".parse().expect("ip"), 443),
        &peer,
        &headers,
        &HMAC_KEY,
    )
    .expect("c");
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn rate_limit_trusted_proxy_parser_rejects_spoofed_multiple_obfuscated_malformed() {
    let trusted = TrustedProxyPeer::Ip(TRUSTED_PEER.ip());
    let empty = HeaderMap::new();
    let socket = resolve_abuse_scope(TRUSTED_PEER, &trusted, &empty, &HMAC_KEY).expect("socket");

    let mut xff_only = HeaderMap::new();
    xff_only.insert("x-forwarded-for", HeaderValue::from_static(SPOOFED_XFF));
    let ignored_xff =
        resolve_abuse_scope(TRUSTED_PEER, &trusted, &xff_only, &HMAC_KEY).expect("ignore xff");
    assert_eq!(socket, ignored_xff);

    let mut forwarded = HeaderMap::new();
    forwarded.insert("forwarded", HeaderValue::from_static("for=203.0.113.50"));
    forwarded.append("x-forwarded-for", HeaderValue::from_static(SPOOFED_XFF));
    let from_forwarded =
        resolve_abuse_scope(TRUSTED_PEER, &trusted, &forwarded, &HMAC_KEY).expect("forwarded");
    assert_ne!(from_forwarded, ignored_xff);

    let mut multiple = HeaderMap::new();
    multiple.insert(
        "forwarded",
        HeaderValue::from_static("for=203.0.113.50, for=198.51.100.7"),
    );
    let multiple_err = resolve_abuse_scope(TRUSTED_PEER, &trusted, &multiple, &HMAC_KEY)
        .expect_err("multiple hops");
    assert!(matches!(
        multiple_err,
        AbuseScopeError::InvalidForwarded(ForwardedParseError::MultipleHops)
    ));

    let mut obfuscated = HeaderMap::new();
    obfuscated.insert("forwarded", HeaderValue::from_static("for=_hidden"));
    let obfuscated_err = resolve_abuse_scope(TRUSTED_PEER, &trusted, &obfuscated, &HMAC_KEY)
        .expect_err("obfuscated");
    assert!(matches!(
        obfuscated_err,
        AbuseScopeError::InvalidForwarded(ForwardedParseError::Obfuscated)
    ));

    let mut malformed = HeaderMap::new();
    malformed.insert("forwarded", HeaderValue::from_static("not-a-forwarded"));
    let malformed_err =
        resolve_abuse_scope(TRUSTED_PEER, &trusted, &malformed, &HMAC_KEY).expect_err("malformed");
    assert!(matches!(
        malformed_err,
        AbuseScopeError::InvalidForwarded(ForwardedParseError::Malformed)
    ));

    let mut spoofed_untrusted = HeaderMap::new();
    spoofed_untrusted.insert("forwarded", HeaderValue::from_static("for=203.0.113.50"));
    let untrusted = resolve_abuse_scope(UNTRUSTED_PEER, &trusted, &spoofed_untrusted, &HMAC_KEY)
        .expect("untrusted ignores forwarded");
    let untrusted_socket =
        resolve_abuse_scope(UNTRUSTED_PEER, &trusted, &empty, &HMAC_KEY).expect("untrusted socket");
    assert_eq!(untrusted, untrusted_socket);
    assert_ne!(untrusted, from_forwarded);
}

#[test]
fn rate_limit_decode_limits_are_not_inferred_from_member_bounds() {
    let limits = DecodeLimits::approved();
    assert_eq!(limits.max_string_chars, MAX_TYPESPEC_STRING_CHARS);
    assert_eq!(limits.max_collection_items, MAX_TYPESPEC_COLLECTION_ITEMS);
    assert_eq!(limits.max_nesting_depth, DEFAULT_JSON_NESTING_DEPTH);
    inspect_json_bytes(br#"{"ok":true}"#, limits).expect("small json");
    inspect_json_bytes(
        collection_json(MAX_TYPESPEC_COLLECTION_ITEMS as usize + 1).as_bytes(),
        limits,
    )
    .expect_err("collection");
    inspect_json_bytes(
        nested_arrays(DEFAULT_JSON_NESTING_DEPTH + 1).as_bytes(),
        limits,
    )
    .expect_err("nesting");
    let oversized_string = format!("\"{}\"", "é".repeat(MAX_TYPESPEC_STRING_CHARS as usize + 1));
    inspect_json_bytes(oversized_string.as_bytes(), limits).expect_err("string");
    let mut document = String::from("{\"a\":[");
    for index in 0..32 {
        if index > 0 {
            document.push(',');
        }
        document.push_str("\"abcdefgh\"");
    }
    document.push_str("]}");
    inspect_json_bytes(document.as_bytes(), limits).expect("member bounds only");
    assert_eq!(
        inspect_json_bytes(b"{\"secret\":", limits).expect_err("invalid"),
        InspectJsonError::InvalidJson
    );
    assert!(
        !inspect_json_bytes(b"{\"secret\":", limits)
            .expect_err("invalid")
            .to_string()
            .contains("secret")
    );
    assert!(MAX_JSON_DECODE_BODY_BYTES == DEFAULT_PROFILE_MUTATION_MAX_BYTES as usize);
}

#[test]
fn rate_limit_serialized_screen_response_ceiling_is_256_kib() {
    assert_eq!(DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, 256 * 1024);
    assert!(!screen_document_bytes_exceed_limit(
        DEFAULT_SCREEN_DOCUMENT_MAX_BYTES as usize
    ));
    assert!(screen_document_bytes_exceed_limit(
        DEFAULT_SCREEN_DOCUMENT_MAX_BYTES as usize + 1
    ));
}

#[test]
fn rate_limit_jwt_header_ceiling_is_16_kib() {
    let mut exact = HeaderMap::new();
    exact.insert(AUTHORIZATION, bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES));
    assert!(!authorization_exceeds_jwt_limit(&exact));
    assert_eq!(
        exact.get(AUTHORIZATION).expect("header").as_bytes().len(),
        MAX_AUTHORIZATION_FIELD_BYTES
    );
    let mut oversized = HeaderMap::new();
    oversized.insert(
        AUTHORIZATION,
        bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1),
    );
    assert!(authorization_exceeds_jwt_limit(&oversized));
    assert!(!authorization_exceeds_jwt_limit(&HeaderMap::new()));
}

#[test]
fn rate_limit_guided_and_full_registration_are_distinct_public_entry_points() {
    let _: fn(Router, GuidedRouteControls) -> Router = with_full_route_controls;
    let _: fn(Router, GuidedRouteControls) -> Router = with_guided_route_controls;
}

#[tokio::test]
async fn rate_limit_full_router_covers_all_four_protected_routes() {
    for (method, path) in PROTECTED_ROUTES {
        let app = stub_protected_router(
            GuidedRateLimitState::from_settings(&tiny_settings(1, 1, 1, 1)),
            true,
        );
        let accepted = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{method} {path}");

        let denied = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .expect("request");
        let (status, body, retry_after) = send(app.clone(), denied, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{method} {path}");
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
        assert!(body.contains("\"messageId\":\"error.rate_limit_exceeded\""));
        assert_no_address_leak(&body);
        let retry = retry_after
            .as_deref()
            .expect("Retry-After")
            .parse::<u32>()
            .expect("seconds");
        assert!((1..=60).contains(&retry), "retry-after={retry}");

        let live = Request::builder()
            .uri("/live")
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app, live, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::OK, "live after {method} {path}");
    }
}

#[tokio::test]
async fn rate_limit_guided_router_covers_all_four_protected_routes() {
    for (method, path) in PROTECTED_ROUTES {
        let app = stub_protected_router(
            GuidedRateLimitState::from_settings(&tiny_settings(1, 60, 10, 60)),
            false,
        );
        let accepted = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{method} {path}");
        let denied = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .expect("request");
        let (status, body, _) = send(app, denied, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{method} {path}");
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
    }
}

#[tokio::test]
async fn rate_limit_authenticated_event_quota_is_isolated_from_mutations() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&tiny_settings(120, 60, 10, 1)),
        true,
    );
    let accepted = Request::builder()
        .method("POST")
        .uri(ONBOARDING_EVENTS_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), Some(OWNER_A)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let denied = Request::builder()
        .method("POST")
        .uri(ONBOARDING_EVENTS_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, body, retry_after) =
        send(app.clone(), denied, Some(TRUSTED_PEER), Some(OWNER_A)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
    assert!(retry_after.is_some());

    let mutation = Request::builder()
        .method("POST")
        .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app.clone(), mutation, Some(TRUSTED_PEER), Some(OWNER_A)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let resolve = Request::builder()
        .method("POST")
        .uri(SCREEN_RESOLVE_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app.clone(), resolve, Some(TRUSTED_PEER), Some(OWNER_A)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let other = Request::builder()
        .method("POST")
        .uri(ONBOARDING_EVENTS_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app, other, Some(TRUSTED_PEER), Some(OWNER_B)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn rate_limit_xff_never_selects_abuse_scope_on_the_router() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&tiny_settings(1, 60, 10, 60)),
        true,
    );
    let accepted = Request::builder()
        .uri(LANGUAGE_PROFILE_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let spoofed = Request::builder()
        .uri(LANGUAGE_PROFILE_PATH)
        .header("x-forwarded-for", SPOOFED_XFF)
        .body(Body::empty())
        .expect("request");
    let (status, body, _) = send(app, spoofed, Some(TRUSTED_PEER), None).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
    assert_no_address_leak(&body);
}

#[tokio::test]
async fn rate_limit_malformed_forwarded_from_trusted_peer_is_rejected() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&approved_settings()),
        true,
    );
    let request = Request::builder()
        .uri(LANGUAGE_PROFILE_PATH)
        .header("forwarded", "for=_hidden")
        .body(Body::empty())
        .expect("request");
    let (status, body, _) = send(app, request, Some(TRUSTED_PEER), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_no_address_leak(&body);
}

#[tokio::test]
async fn rate_limit_missing_connect_info_fails_closed() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&approved_settings()),
        true,
    );
    let request = Request::builder()
        .uri(LANGUAGE_PROFILE_PATH)
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app, request, None, None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn rate_limit_decode_middleware_rejects_oversized_collections_on_protected_routes() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&approved_settings()),
        true,
    );
    for path in [LANGUAGE_PROFILE_MUTATIONS_PATH, ONBOARDING_EVENTS_PATH] {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(collection_json(
                MAX_TYPESPEC_COLLECTION_ITEMS as usize + 1,
            )))
            .expect("request");
        let (status, body, _) = send(app.clone(), request, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
        assert!(body.contains("\"messageId\":\"error.input_limit_exceeded\""));
        assert!(body.contains(&format!("\"maxAllowed\":{MAX_TYPESPEC_COLLECTION_ITEMS}")));
        assert!(body.contains("\"retryable\":false"));
    }
}

#[tokio::test]
async fn rate_limit_jwt_over_16_kib_is_rejected_on_protected_routes() {
    let app = stub_protected_router(
        GuidedRateLimitState::from_settings(&approved_settings()),
        true,
    );
    for (method, path) in PROTECTED_ROUTES {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(
                AUTHORIZATION,
                bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1),
            )
            .body(Body::empty())
            .expect("request");
        let (status, body, _) = send(app.clone(), request, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert!(body.contains("\"code\":\"invalid_token\""));
        assert!(!body.contains("aaaa"));
    }

    let exact = Request::builder()
        .uri(LANGUAGE_PROFILE_PATH)
        .header(AUTHORIZATION, bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES))
        .body(Body::empty())
        .expect("request");
    let (status, _, _) = send(app, exact, Some(TRUSTED_PEER), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn rate_limit_mutation_body_over_64_kib_is_413_before_schema() {
    let app = dummy_language_profile_routes();
    let request = Request::builder()
        .method("POST")
        .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(padded_json_object(
            DEFAULT_PROFILE_MUTATION_MAX_BYTES as usize + 1,
        )))
        .expect("request");
    let (status, body, _) = send(app, request, None, None).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(body.contains("\"code\":\"input_limit_exceeded\""));
    assert!(body.contains("\"messageId\":\"error.input_limit_exceeded\""));
    assert!(body.contains(&format!(
        "\"maxAllowed\":{}",
        DEFAULT_PROFILE_MUTATION_MAX_BYTES
    )));
    assert!(body.contains("\"retryable\":false"));
}

#[tokio::test]
async fn rate_limit_event_envelope_over_16_kib_is_413_before_schema() {
    let app = dummy_event_routes();
    let request = Request::builder()
        .method("POST")
        .uri(ONBOARDING_EVENTS_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(padded_json_object(
            DEFAULT_EVENT_ENVELOPE_MAX_BYTES as usize + 1,
        )))
        .expect("request");
    let (status, body, _) = send(app, request, None, None).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(body.contains("\"code\":\"input_limit_exceeded\""));
    assert!(body.contains("\"messageId\":\"error.input_limit_exceeded\""));
    assert!(body.contains(&format!(
        "\"maxAllowed\":{}",
        DEFAULT_EVENT_ENVELOPE_MAX_BYTES
    )));
    assert!(body.contains("\"retryable\":false"));
}

#[tokio::test]
async fn rate_limit_jwt_over_16_kib_is_rejected_by_mutation_and_event_adapters() {
    let mutation = Request::builder()
        .method("POST")
        .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
        .header(
            AUTHORIZATION,
            bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1),
        )
        .body(Body::empty())
        .expect("request");
    let (status, body, _) = send(dummy_language_profile_routes(), mutation, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("\"code\":\"invalid_token\""));

    let event = Request::builder()
        .method("POST")
        .uri(ONBOARDING_EVENTS_PATH)
        .header(
            AUTHORIZATION,
            bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1),
        )
        .body(Body::empty())
        .expect("request");
    let (status, body, _) = send(dummy_event_routes(), event, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("\"code\":\"invalid_token\""));
}
