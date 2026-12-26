//! Protected-route GCRA rate limiters (T140, T247, FR-SEC-003, CL-002, ADR-0004).
//!
//! Uses `governor` 0.10.4 GCRA with a one-minute refill horizon and burst equal to
//! each quota. Pre-auth keys are [`AbuseScope`] digests (never raw addresses).
//! Authenticated keys are [`ProductUserId`]. Maps are capped; idle entries evict
//! after 10 minutes; a previously unseen key is rejected with typed 429 when its
//! map is full. T140 covered guided profile and screen-resolve routes plus pre-auth
//! scope. T247 extends authenticated matching to `POST /api/v1/onboarding/events`.
//! Full-composition registration of the four-route set is
//! [`crate::http::router::with_full_route_controls`]; guided registration remains
//! [`crate::http::router::with_guided_route_controls`].

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::num::NonZeroU32;
use std::ops::Add;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use governor::clock::{Clock, Reference};
use governor::middleware::NoOpMiddleware;
use governor::nanos::Nanos;
use governor::state::{InMemoryState, NotKeyed, StateStore};
use governor::{Quota, RateLimiter};
use shared_kernel::ProductUserId;

use crate::config::settings::{DEFAULT_PREAUTH_REQUESTS_PER_MINUTE, RateLimitSettings};
use crate::http::error_envelope::{RequestCorrelationId, api_error_response};
use crate::http::error_map::{VocabularyError, vocabulary_error_response};
use crate::http::routes::vocabulary::entry_operation;
use crate::http::trusted_proxy::AbuseScope;
use crate::observability::VocabularyOperation;

/// Pre-authentication keyed-map ceiling (ADR-0004).
pub const PRE_AUTH_MAX_KEYS: usize = 10_000;
/// Authenticated keyed-map ceiling per quota class (ADR-0004).
pub const AUTHENTICATED_MAX_KEYS: usize = 5_000;
/// Idle key eviction horizon (ADR-0004).
pub const IDLE_EVICTION: Duration = Duration::from_secs(10 * 60);

const LANGUAGE_PROFILE_PATH: &str = "/api/v1/language-profile";
const LANGUAGE_PROFILE_MUTATIONS_PATH: &str = "/api/v1/language-profile/mutations";
const SCREEN_RESOLVE_PATH: &str = "/api/v1/onboarding/screen-documents:resolve";
const ONBOARDING_EVENTS_PATH: &str = "/api/v1/onboarding/events";
const VOCABULARY_PREFIX: &str = "/api/v1/vocabulary/";
const VOCABULARY_LOOKUPS_PATH: &str = "/api/v1/vocabulary/lookups";
const VOCABULARY_ENTRIES_PATH: &str = "/api/v1/vocabulary/entries";
const VOCABULARY_DATA_SOURCES_PATH: &str = "/api/v1/vocabulary/data-sources";
const FALLBACK_CORRELATION: &str = "00000000-0000-4000-8000-000000000000";

/// Authenticated one-minute quota class for a protected route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthenticatedQuota {
    Read,
    Mutation,
    Event,
}

/// Monotonic GCRA clock with an optional test skew.
///
/// Production uses elapsed time from construction. Tests call [`RateLimitClock::advance`]
/// so refill and idle eviction are deterministic.
#[derive(Clone, Debug)]
pub struct RateLimitClock {
    origin: Instant,
    extra_nanos: Arc<AtomicU64>,
}

/// Opaque monotonic reading used by [`RateLimitClock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RateLimitInstant(u64);

impl RateLimitClock {
    /// Process-local monotonic clock with no test skew.
    #[must_use]
    pub fn production() -> Self {
        Self {
            origin: Instant::now(),
            extra_nanos: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Advance the test skew. Production clocks should never call this.
    pub fn advance(&self, by: Duration) {
        let nanos = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        self.extra_nanos.fetch_add(nanos, Ordering::SeqCst);
    }
}

impl Clock for RateLimitClock {
    type Instant = RateLimitInstant;

    fn now(&self) -> RateLimitInstant {
        let elapsed = u64::try_from(self.origin.elapsed().as_nanos()).unwrap_or(u64::MAX);
        RateLimitInstant(elapsed.saturating_add(self.extra_nanos.load(Ordering::SeqCst)))
    }
}

impl Add<Nanos> for RateLimitInstant {
    type Output = Self;

    fn add(self, other: Nanos) -> Self {
        Self(self.0.saturating_add(other.as_u64()))
    }
}

impl Reference for RateLimitInstant {
    fn duration_since(&self, earlier: Self) -> Nanos {
        Nanos::new(self.0.saturating_sub(earlier.0))
    }

    fn saturating_sub(&self, duration: Nanos) -> Self {
        Self(self.0.saturating_sub(duration.as_u64()))
    }
}

/// Guided pre-auth plus authenticated GCRA limiters for the four protected routes.
#[derive(Clone)]
pub struct GuidedRateLimitState {
    pre_auth: BoundedGcra<AbuseScope>,
    reads: BoundedGcra<ProductUserId>,
    mutations: BoundedGcra<ProductUserId>,
    events: BoundedGcra<ProductUserId>,
    clock: RateLimitClock,
}

impl fmt::Debug for GuidedRateLimitState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuidedRateLimitState")
            .field("pre_auth_len", &self.pre_auth.len())
            .field("reads_len", &self.reads.len())
            .field("mutations_len", &self.mutations.len())
            .field("events_len", &self.events.len())
            .finish()
    }
}

impl GuidedRateLimitState {
    /// Approved CL-002 quotas, ADR-0004 map caps, and a production monotonic clock.
    #[must_use]
    pub fn from_settings(settings: &RateLimitSettings) -> Self {
        Self::from_settings_with_clock(settings, RateLimitClock::production())
    }

    /// Same as [`Self::from_settings`] with an injectable clock (tests).
    #[must_use]
    pub fn from_settings_with_clock(settings: &RateLimitSettings, clock: RateLimitClock) -> Self {
        Self::from_settings_with_caps(settings, clock, PRE_AUTH_MAX_KEYS, AUTHENTICATED_MAX_KEYS)
    }

    /// Test helper that shrinks map caps without changing GCRA quotas.
    #[must_use]
    pub fn from_settings_with_caps(
        settings: &RateLimitSettings,
        clock: RateLimitClock,
        pre_auth_max_keys: usize,
        authenticated_max_keys: usize,
    ) -> Self {
        Self {
            pre_auth: BoundedGcra::new(
                quota_per_minute(settings.pre_authenticated_requests_per_minute),
                clock.clone(),
                pre_auth_max_keys,
            ),
            reads: BoundedGcra::new(
                quota_per_minute(settings.authenticated_reads_per_minute),
                clock.clone(),
                authenticated_max_keys,
            ),
            mutations: BoundedGcra::new(
                quota_per_minute(settings.authenticated_mutations_per_minute),
                clock.clone(),
                authenticated_max_keys,
            ),
            events: BoundedGcra::new(
                quota_per_minute(settings.authenticated_events_per_minute),
                clock.clone(),
                authenticated_max_keys,
            ),
            clock,
        }
    }

    #[must_use]
    pub fn clock(&self) -> &RateLimitClock {
        &self.clock
    }

    /// Check the pre-authentication quota for an abuse-control scope.
    pub fn check_pre_auth(&self, scope: AbuseScope) -> Result<(), RateLimitDecision> {
        self.pre_auth.check(scope)
    }

    /// Check an authenticated per-`ProductUser` quota.
    pub fn check_authenticated(
        &self,
        owner: ProductUserId,
        quota: AuthenticatedQuota,
    ) -> Result<(), RateLimitDecision> {
        match quota {
            AuthenticatedQuota::Read => self.reads.check(owner),
            AuthenticatedQuota::Mutation => self.mutations.check(owner),
            AuthenticatedQuota::Event => self.events.check(owner),
        }
    }

    #[must_use]
    pub fn pre_auth_len(&self) -> usize {
        self.pre_auth.len()
    }

    #[must_use]
    pub fn authenticated_len(&self, quota: AuthenticatedQuota) -> usize {
        match quota {
            AuthenticatedQuota::Read => self.reads.len(),
            AuthenticatedQuota::Mutation => self.mutations.len(),
            AuthenticatedQuota::Event => self.events.len(),
        }
    }
}

/// GCRA / occupancy decision. Never carries addresses, tokens, or keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitDecision {
    Exceeded { retry_after: Duration },
    MapFull { retry_after: Duration },
}

impl RateLimitDecision {
    #[must_use]
    pub fn retry_after_seconds(self) -> u32 {
        let wait = match self {
            Self::Exceeded { retry_after } | Self::MapFull { retry_after } => retry_after,
        };
        retry_after_seconds(wait)
    }
}

/// Enforce pre-auth GCRA on the four protected routes, then authenticated GCRA
/// when a [`ProductUserId`] extension is present.
pub async fn enforce_guided_rate_limits(
    State(state): State<GuidedRateLimitState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let Some(quota) = protected_authenticated_quota(request.method(), path) else {
        return next.run(request).await;
    };

    let correlation_id = request_correlation_id(&request);
    let Some(scope) = request.extensions().get::<AbuseScope>().copied() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let policy_surface = path.starts_with("/api/v1/account-policy");
    let decision = state.check_pre_auth(scope).err().or_else(|| {
        let owner = request.extensions().get::<ProductUserId>().copied()?;
        state.check_authenticated(owner, quota).err()
    });
    match decision {
        None => next.run(request).await,
        Some(decision) if policy_surface => policy_rate_limit_exceeded_response(decision),
        Some(decision) if path.starts_with(VOCABULARY_PREFIX) => {
            vocabulary_rate_limited_response(&correlation_id, decision)
        }
        Some(decision) => rate_limit_exceeded_response(&correlation_id, decision),
    }
}

fn protected_authenticated_quota(method: &Method, path: &str) -> Option<AuthenticatedQuota> {
    if path.starts_with("/api/v1/account-policy") {
        return Some(if *method == Method::GET || path.ends_with("/sync") {
            AuthenticatedQuota::Read
        } else {
            AuthenticatedQuota::Mutation
        });
    }
    match (method, path) {
        (&Method::GET, LANGUAGE_PROFILE_PATH) => Some(AuthenticatedQuota::Read),
        (&Method::POST, LANGUAGE_PROFILE_MUTATIONS_PATH) => Some(AuthenticatedQuota::Mutation),
        (&Method::POST, SCREEN_RESOLVE_PATH) => Some(AuthenticatedQuota::Read),
        (&Method::POST, ONBOARDING_EVENTS_PATH) => Some(AuthenticatedQuota::Event),
        // CL-002: a lookup counts as a read; saving an entry is a mutation (018 FR-001).
        (&Method::POST, VOCABULARY_LOOKUPS_PATH) => Some(AuthenticatedQuota::Read),
        (&Method::GET | &Method::HEAD, VOCABULARY_ENTRIES_PATH) => Some(AuthenticatedQuota::Read),
        (&Method::POST, VOCABULARY_ENTRIES_PATH) => Some(AuthenticatedQuota::Mutation),
        (&Method::GET | &Method::HEAD, VOCABULARY_DATA_SOURCES_PATH) => {
            Some(AuthenticatedQuota::Read)
        }
        _ => entry_operation(method, path).map(|operation| match operation {
            VocabularyOperation::Lookup
            | VocabularyOperation::ListEntries
            | VocabularyOperation::GetEntry
            | VocabularyOperation::ListDataSources => AuthenticatedQuota::Read,
            VocabularyOperation::CreateEntry
            | VocabularyOperation::DeleteEntry
            | VocabularyOperation::ConfirmSense => AuthenticatedQuota::Mutation,
        }),
    }
}

#[derive(Clone)]
pub struct PolicyRateLimitState {
    reads: BoundedGcra<identity_access::application::ports::ExternalIdentity>,
    mutations: BoundedGcra<identity_access::application::ports::ExternalIdentity>,
}
impl Default for PolicyRateLimitState {
    fn default() -> Self {
        let clock = RateLimitClock::production();
        Self {
            reads: BoundedGcra::new(quota_per_minute(60), clock.clone(), AUTHENTICATED_MAX_KEYS),
            mutations: BoundedGcra::new(quota_per_minute(10), clock, AUTHENTICATED_MAX_KEYS),
        }
    }
}

pub async fn enforce_policy_principal_limits(
    State(state): State<PolicyRateLimitState>,
    request: Request,
    next: Next,
) -> Response {
    let Some(principal) = request
        .extensions()
        .get::<identity_access::application::ports::VerifiedExternalPrincipal>()
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"code": "authentication_required"})),
        )
            .into_response();
    };
    let limiter = if *request.method() == Method::GET || request.uri().path().ends_with("/sync") {
        &state.reads
    } else {
        &state.mutations
    };
    if let Err(decision) = limiter.check(principal.external_identity().clone()) {
        return policy_rate_limit_exceeded_response(decision);
    }
    next.run(request).await
}

fn quota_per_minute(cells: u32) -> Quota {
    let cells = NonZeroU32::new(cells).unwrap_or_else(|| {
        NonZeroU32::new(DEFAULT_PREAUTH_REQUESTS_PER_MINUTE)
            .expect("approved CL-002 quotas are non-zero")
    });
    Quota::per_minute(cells)
}

fn retry_after_seconds(wait: Duration) -> u32 {
    let extra = u64::from(wait.subsec_nanos() > 0);
    let secs = wait.as_secs().saturating_add(extra).max(1);
    u32::try_from(secs).unwrap_or(u32::MAX)
}

fn request_correlation_id(request: &Request) -> RequestCorrelationId {
    request
        .extensions()
        .get::<RequestCorrelationId>()
        .cloned()
        .unwrap_or_else(|| {
            RequestCorrelationId::new(FALLBACK_CORRELATION.to_owned())
                .expect("fallback correlation is a valid UUID")
        })
}

fn rate_limit_exceeded_response(
    correlation_id: &RequestCorrelationId,
    decision: RateLimitDecision,
) -> Response {
    let mut response = api_error_response(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limit_exceeded",
        "error.rate_limit_exceeded",
        correlation_id,
    );
    attach_retry_after(&mut response, decision);
    response
}

/// Vocabulary contract `rate_limited` (429, `Retry-After`, `Cache-Control: no-store`).
fn vocabulary_rate_limited_response(
    correlation_id: &RequestCorrelationId,
    decision: RateLimitDecision,
) -> Response {
    let mut response = vocabulary_error_response(VocabularyError::RateLimited, correlation_id);
    attach_retry_after(&mut response, decision);
    response
}

fn policy_rate_limit_exceeded_response(decision: RateLimitDecision) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(serde_json::json!({"code": "rate_limit_exceeded"})),
    )
        .into_response();
    attach_retry_after(&mut response, decision);
    response
}

fn attach_retry_after(response: &mut Response, decision: RateLimitDecision) {
    let retry_after = decision.retry_after_seconds();
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
}

type GuidedLimiter<K> =
    RateLimiter<K, BoundedKeyedStore<K>, RateLimitClock, NoOpMiddleware<RateLimitInstant>>;

pub(crate) struct BoundedGcra<K>
where
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    inner: Arc<BoundedGcraInner<K>>,
}

struct BoundedGcraInner<K>
where
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    limiter: GuidedLimiter<K>,
    store: BoundedKeyedStore<K>,
    clock: RateLimitClock,
    max_keys: usize,
}

impl<K> Clone for BoundedGcra<K>
where
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<K> BoundedGcra<K>
where
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    pub(crate) fn new(quota: Quota, clock: RateLimitClock, max_keys: usize) -> Self {
        let store = BoundedKeyedStore::new();
        let limiter: GuidedLimiter<K> = RateLimiter::new(quota, store.clone(), clock.clone());
        Self {
            inner: Arc::new(BoundedGcraInner {
                limiter,
                store,
                clock,
                max_keys,
            }),
        }
    }

    pub(crate) fn check(&self, key: K) -> Result<(), RateLimitDecision> {
        let now = self.inner.clock.now();
        // Occupancy (idle eviction, unseen-key admission, cell insert) is decided
        // under one store lock so concurrent unseen keys cannot pass the cap.
        self.inner.store.admit(&key, now, self.inner.max_keys)?;
        match self.inner.limiter.check_key(&key) {
            Ok(()) => Ok(()),
            Err(not_until) => Err(RateLimitDecision::Exceeded {
                retry_after: not_until.wait_time_from(now),
            }),
        }
    }

    fn len(&self) -> usize {
        self.inner.store.len()
    }
}

struct BoundedKeyedStore<K> {
    inner: Arc<Mutex<StoreInner<K>>>,
}

impl<K> Clone for BoundedKeyedStore<K> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

struct StoreInner<K> {
    cells: HashMap<K, InMemoryState>,
    last_used: HashMap<K, RateLimitInstant>,
}

impl<K> BoundedKeyedStore<K>
where
    K: Clone + Eq + Hash,
{
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(StoreInner {
                cells: HashMap::new(),
                last_used: HashMap::new(),
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StoreInner<K>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn len(&self) -> usize {
        self.lock().cells.len()
    }

    /// Evict idle keys, then admit `key` or reject it, holding the store lock
    /// for the entire occupancy decision. Inserts the limiter cell before the
    /// lock is released so a later GCRA update cannot grow the map.
    fn admit(
        &self,
        key: &K,
        now: RateLimitInstant,
        max_keys: usize,
    ) -> Result<(), RateLimitDecision> {
        let mut inner = self.lock();
        inner.evict_idle(now);
        if inner.cells.contains_key(key) {
            inner.last_used.insert(key.clone(), now);
            return Ok(());
        }
        if inner.cells.len() >= max_keys {
            return Err(RateLimitDecision::MapFull {
                retry_after: IDLE_EVICTION,
            });
        }
        inner.cells.insert(key.clone(), InMemoryState::default());
        inner.last_used.insert(key.clone(), now);
        Ok(())
    }
}

impl<K> StoreInner<K>
where
    K: Clone + Eq + Hash,
{
    fn evict_idle(&mut self, now: RateLimitInstant) {
        let idle = Nanos::from(IDLE_EVICTION);
        let stale: Vec<K> = self
            .last_used
            .iter()
            .filter(|(_, last)| now.duration_since(**last) >= idle)
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            self.cells.remove(&key);
            self.last_used.remove(&key);
        }
    }
}

impl<K> StateStore for BoundedKeyedStore<K>
where
    K: Clone + Eq + Hash + Send + Sync + 'static,
{
    type Key = K;

    fn measure_and_replace<T, F, E>(&self, key: &Self::Key, f: F) -> Result<T, E>
    where
        F: Fn(Option<Nanos>) -> Result<(T, Nanos), E>,
    {
        let inner = self.lock();
        match inner.cells.get(key) {
            Some(cell) => StateStore::measure_and_replace(cell, &NotKeyed::NonKey, f),
            // Fail closed: never insert here. Occupancy is reserved only by `admit`.
            None => f(Some(Nanos::new(u64::MAX))).map(|(decision, _)| decision),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::TrustedProxyPeer;
    use crate::http::router::{GuidedRouteControls, with_guided_route_controls};
    use crate::http::trusted_proxy::TrustedProxyState;
    use axum::Router;
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::Request as HttpRequest;
    use axum::routing::{get, post};
    use http_body_util::BodyExt;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    const HMAC_KEY: [u8; 32] = [0x33; 32];
    const TRUSTED_PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8443);
    const OWNER_A: ProductUserId = ProductUserId::from_bytes([0x11; 16]);
    const OWNER_B: ProductUserId = ProductUserId::from_bytes([0x22; 16]);

    const fn approved_settings() -> RateLimitSettings {
        RateLimitSettings {
            authenticated_reads_per_minute: 60,
            authenticated_mutations_per_minute: 10,
            authenticated_events_per_minute: 60,
            pre_authenticated_requests_per_minute: 120,
        }
    }

    fn tiny_settings(pre_auth: u32, reads: u32, mutations: u32) -> RateLimitSettings {
        RateLimitSettings {
            authenticated_reads_per_minute: reads,
            authenticated_mutations_per_minute: mutations,
            authenticated_events_per_minute: 60,
            pre_authenticated_requests_per_minute: pre_auth,
        }
    }

    fn hmac_scope(ip: IpAddr) -> AbuseScope {
        let headers = axum::http::HeaderMap::new();
        crate::http::trusted_proxy::resolve_abuse_scope(
            SocketAddr::new(ip, 443),
            &TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
            &headers,
            &HMAC_KEY,
        )
        .expect("untrusted uses socket")
    }

    #[test]
    fn vocabulary_entry_detail_is_a_read_and_delete_and_confirmation_are_mutations() {
        let entry = format!("{VOCABULARY_ENTRIES_PATH}/0190a6f0-0000-7000-8000-000000000001");
        let selections = format!("{entry}/selections");
        for (method, path, quota) in [
            (Method::GET, &entry, Some(AuthenticatedQuota::Read)),
            (Method::HEAD, &entry, Some(AuthenticatedQuota::Read)),
            (Method::DELETE, &entry, Some(AuthenticatedQuota::Mutation)),
            (
                Method::POST,
                &selections,
                Some(AuthenticatedQuota::Mutation),
            ),
            (Method::POST, &entry, None),
            (Method::GET, &selections, None),
        ] {
            assert_eq!(protected_authenticated_quota(&method, path), quota);
        }
    }

    #[test]
    fn vocabulary_lookup_and_list_are_reads_and_entry_creation_a_mutation() {
        assert_eq!(
            protected_authenticated_quota(&Method::GET, VOCABULARY_DATA_SOURCES_PATH),
            Some(AuthenticatedQuota::Read)
        );
        assert_eq!(
            protected_authenticated_quota(&Method::POST, VOCABULARY_LOOKUPS_PATH),
            Some(AuthenticatedQuota::Read)
        );
        assert_eq!(
            protected_authenticated_quota(&Method::GET, VOCABULARY_ENTRIES_PATH),
            Some(AuthenticatedQuota::Read)
        );
        assert_eq!(
            protected_authenticated_quota(&Method::POST, VOCABULARY_ENTRIES_PATH),
            Some(AuthenticatedQuota::Mutation)
        );
    }

    #[test]
    fn approved_quotas_match_cl_002() {
        let settings = approved_settings();
        assert_eq!(settings.authenticated_reads_per_minute, 60);
        assert_eq!(settings.authenticated_mutations_per_minute, 10);
        assert_eq!(settings.authenticated_events_per_minute, 60);
        assert_eq!(settings.pre_authenticated_requests_per_minute, 120);
        assert_eq!(PRE_AUTH_MAX_KEYS, 10_000);
        assert_eq!(AUTHENTICATED_MAX_KEYS, 5_000);
        assert_eq!(IDLE_EVICTION, Duration::from_secs(600));
    }

    #[test]
    fn gcra_rejects_the_next_request_after_burst_and_refills() {
        let clock = RateLimitClock::production();
        let state =
            GuidedRateLimitState::from_settings_with_clock(&tiny_settings(2, 2, 1), clock.clone());
        let scope = hmac_scope(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)));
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
    fn authenticated_quotas_are_isolated_by_user_and_class() {
        let state = GuidedRateLimitState::from_settings_with_clock(
            &tiny_settings(120, 1, 1),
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
    fn unseen_key_is_rejected_when_map_is_full() {
        let state = GuidedRateLimitState::from_settings_with_caps(
            &tiny_settings(120, 60, 10),
            RateLimitClock::production(),
            1,
            1,
        );
        let first = hmac_scope(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)));
        let second = hmac_scope(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 2)));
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
    fn concurrent_unseen_keys_never_exceed_map_cap() {
        const MAX_KEYS: usize = 16;
        const THREADS: usize = 32;
        const KEYS_PER_THREAD: usize = 8;

        let state = GuidedRateLimitState::from_settings_with_caps(
            &tiny_settings(120, 60, 10),
            RateLimitClock::production(),
            MAX_KEYS,
            MAX_KEYS,
        );
        let admitted = AtomicUsize::new(0);
        let map_full = AtomicUsize::new(0);
        let exceeded = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(THREADS);

        std::thread::scope(|scope| {
            for thread_idx in 0..THREADS {
                let state = state.clone();
                let admitted = &admitted;
                let map_full = &map_full;
                let exceeded = &exceeded;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for key_idx in 0..KEYS_PER_THREAD {
                        let host = u32::try_from(thread_idx * KEYS_PER_THREAD + key_idx + 1)
                            .expect("unique IPv4");
                        let scope_key = hmac_scope(IpAddr::V4(Ipv4Addr::from(host)));
                        match state.check_pre_auth(scope_key) {
                            Ok(()) => {
                                admitted.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(RateLimitDecision::MapFull { .. }) => {
                                map_full.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(RateLimitDecision::Exceeded { .. }) => {
                                exceeded.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }
                });
            }
        });

        let admitted = admitted.load(Ordering::SeqCst);
        let map_full = map_full.load(Ordering::SeqCst);
        let exceeded = exceeded.load(Ordering::SeqCst);
        let total = THREADS * KEYS_PER_THREAD;
        assert_eq!(admitted + map_full + exceeded, total);
        assert_eq!(exceeded, 0, "fresh keys must not hit GCRA before occupancy");
        assert_eq!(state.pre_auth_len(), MAX_KEYS);
        assert!(
            state.pre_auth_len() <= MAX_KEYS,
            "keyed map cap exceeded: len={}",
            state.pre_auth_len()
        );
        assert_eq!(admitted, MAX_KEYS);
        assert_eq!(map_full, total - MAX_KEYS);
    }

    #[test]
    fn idle_entries_evict_after_ten_minutes() {
        let clock = RateLimitClock::production();
        let state = GuidedRateLimitState::from_settings_with_caps(
            &tiny_settings(120, 60, 10),
            clock.clone(),
            1,
            1,
        );
        let first = hmac_scope(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));
        let second = hmac_scope(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2)));
        state.check_pre_auth(first).expect("occupy");
        clock.advance(IDLE_EVICTION);
        state
            .check_pre_auth(second)
            .expect("idle first key evicted");
        assert_eq!(state.pre_auth_len(), 1);
    }

    #[test]
    fn debug_does_not_echo_keys_or_addresses() {
        let state = GuidedRateLimitState::from_settings(&approved_settings());
        let rendered = format!("{state:?}");
        assert!(rendered.contains("GuidedRateLimitState"));
        assert!(!rendered.contains("203.0.113"));
        assert!(!rendered.contains("198.51.100"));
    }

    #[test]
    fn new_limiter_grants_a_fresh_burst_after_process_restart() {
        let settings = tiny_settings(1, 60, 10);
        let scope = hmac_scope(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 99)));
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

    async fn send(
        app: Router,
        mut request: HttpRequest<Body>,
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

    fn guided_app(state: GuidedRateLimitState) -> Router {
        let controls = GuidedRouteControls {
            trusted_proxy: TrustedProxyState::from_parts(
                TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
                HMAC_KEY,
            ),
            rate_limits: state,
            decode_limits: crate::http::DecodeLimits::approved(),
        };
        with_guided_route_controls(
            Router::new()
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
                .route("/live", get(|| async { StatusCode::OK })),
            controls,
        )
    }

    #[tokio::test]
    async fn router_registers_proxy_and_decode_layers() {
        let clock = RateLimitClock::production();
        let state =
            GuidedRateLimitState::from_settings_with_clock(&tiny_settings(2, 60, 1), clock.clone());
        let app = guided_app(state);

        let accepted = HttpRequest::builder()
            .uri(LANGUAGE_PROFILE_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let second = HttpRequest::builder()
            .uri(LANGUAGE_PROFILE_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), second, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let denied = HttpRequest::builder()
            .uri(LANGUAGE_PROFILE_PATH)
            .header("x-forwarded-for", "192.0.2.55")
            .body(Body::empty())
            .expect("request");
        let (status, body, retry_after) = send(app.clone(), denied, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
        assert!(body.contains("\"messageId\":\"error.rate_limit_exceeded\""));
        assert!(!body.contains("192.0.2.55"));
        assert!(!body.contains("10.0.0.1"));
        let retry = retry_after
            .as_deref()
            .expect("Retry-After")
            .parse::<u32>()
            .expect("seconds");
        assert!((1..=60).contains(&retry), "retry-after={retry}");

        let live = HttpRequest::builder()
            .uri("/live")
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app, live, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::OK);

        let decode_app = guided_app(GuidedRateLimitState::from_settings(&approved_settings()));
        let mutation = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(format!(
                "[{}]",
                std::iter::repeat_n("0", 513).collect::<Vec<_>>().join(",")
            )))
            .expect("request");
        let (status, body, _) = send(decode_app, mutation, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
    }

    #[tokio::test]
    async fn authenticated_middleware_applies_when_product_user_is_present() {
        let state = GuidedRateLimitState::from_settings_with_clock(
            &tiny_settings(120, 60, 1),
            RateLimitClock::production(),
        );
        let app = guided_app(state);
        for _ in 0..1 {
            let request = HttpRequest::builder()
                .method("POST")
                .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
                .body(Body::empty())
                .expect("request");
            let (status, _, _) =
                send(app.clone(), request, Some(TRUSTED_PEER), Some(OWNER_A)).await;
            assert_eq!(status, StatusCode::NO_CONTENT);
        }
        let denied = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, body, retry_after) =
            send(app.clone(), denied, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
        assert!(retry_after.is_some());

        let other = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app, other, Some(TRUSTED_PEER), Some(OWNER_B)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn authenticated_event_quota_applies_on_the_events_route() {
        let state = GuidedRateLimitState::from_settings_with_clock(
            &RateLimitSettings {
                authenticated_reads_per_minute: 60,
                authenticated_mutations_per_minute: 10,
                authenticated_events_per_minute: 1,
                pre_authenticated_requests_per_minute: 120,
            },
            RateLimitClock::production(),
        );
        let app = guided_app(state);
        let accepted = HttpRequest::builder()
            .method("POST")
            .uri(ONBOARDING_EVENTS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let denied = HttpRequest::builder()
            .method("POST")
            .uri(ONBOARDING_EVENTS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, body, retry_after) =
            send(app.clone(), denied, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));
        assert!(retry_after.is_some());

        let mutation = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app, mutation, Some(TRUSTED_PEER), Some(OWNER_A)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn missing_connect_info_fails_closed_before_the_handler() {
        let app = guided_app(GuidedRateLimitState::from_settings(&approved_settings()));
        let request = HttpRequest::builder()
            .uri(LANGUAGE_PROFILE_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app, request, None, None).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }

    fn policy_preauth_app(state: GuidedRateLimitState) -> Router {
        let controls = GuidedRouteControls {
            trusted_proxy: TrustedProxyState::from_parts(
                TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
                HMAC_KEY,
            ),
            rate_limits: state,
            decode_limits: crate::http::DecodeLimits::approved(),
        };
        with_guided_route_controls(
            Router::new().route(
                "/api/v1/account-policy",
                get(|| async { StatusCode::NO_CONTENT }),
            ),
            controls,
        )
    }

    #[tokio::test]
    async fn account_policy_pre_authentication_limit_uses_bounded_code_only() {
        let clock = RateLimitClock::production();
        let state = GuidedRateLimitState::from_settings_with_clock(
            &tiny_settings(1, 60, 10),
            clock.clone(),
        );
        let app = policy_preauth_app(state);
        let accepted = HttpRequest::builder()
            .uri("/api/v1/account-policy")
            .body(Body::empty())
            .expect("request");
        let (status, _, _) = send(app.clone(), accepted, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let denied = HttpRequest::builder()
            .uri("/api/v1/account-policy")
            .body(Body::empty())
            .expect("request");
        let (status, body, retry_after) = send(app, denied, Some(TRUSTED_PEER), None).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        let json: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(json, serde_json::json!({"code": "rate_limit_exceeded"}));
        assert!(!body.contains("messageId"));
        assert!(!body.contains("correlationId"));
        assert!(retry_after.is_some());
    }

    #[tokio::test]
    async fn policy_principal_limiter_fails_closed_without_verified_principal() {
        let app = Router::new()
            .route(
                "/api/v1/account-policy",
                get(|| async { StatusCode::NO_CONTENT }),
            )
            .layer(axum::middleware::from_fn_with_state(
                PolicyRateLimitState::default(),
                enforce_policy_principal_limits,
            ));
        let (status, body, _) = send(
            app,
            HttpRequest::builder()
                .uri("/api/v1/account-policy")
                .body(Body::empty())
                .expect("request"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let json: serde_json::Value = serde_json::from_str(&body).expect("json");
        assert_eq!(json, serde_json::json!({"code": "authentication_required"}));
    }
}
