//! Bounded Firebase certificate retrieval and single-flight freshness cache.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use jsonwebtoken::DecodingKey;
use reqwest::header::{AGE, CACHE_CONTROL, CONTENT_LENGTH};
use reqwest::{Client, ClientBuilder, Url};
use serde::Deserializer;
use serde::de::{MapAccess, Visitor};
use shared_kernel::ServerClock;
use tokio::sync::{Mutex, watch};

use crate::interface::firebase_verifier::{
    CertificateCachePolicy, CertificateHttpResponse, CertificateHttpSource,
    CertificateHttpSourceError, CertificateRefreshJitter, FirebaseSigningKeyHealth,
    FirebaseSigningKeyReadiness, FirebaseVerifierBuildError,
};

const MICROS_PER_SECOND: i64 = 1_000_000;
const MIN_REFRESH_AHEAD_SECONDS: u64 = 5 * 60;
const MAX_REFRESH_AHEAD_SECONDS: u64 = 30 * 60;
const MAX_JITTER_BASIS_POINTS: i16 = 1_000;
const REFRESH_FAILURE_RETRY_SECONDS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SigningKeyResolutionError {
    UnknownKey,
    Unavailable,
}

pub(super) struct ResolvedSigningKey {
    key: Arc<DecodingKey>,
}

impl ResolvedSigningKey {
    pub(super) fn decoding_key(&self) -> &DecodingKey {
        &self.key
    }
}

impl fmt::Debug for ResolvedSigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedSigningKey(REDACTED)")
    }
}

#[async_trait]
pub(super) trait FirebaseSigningKeySource: Send + Sync + fmt::Debug {
    async fn resolve_key(
        &self,
        key_id: &str,
    ) -> Result<ResolvedSigningKey, SigningKeyResolutionError>;
}

#[derive(Clone)]
pub(super) struct FirebaseCertificateCache {
    inner: Arc<CacheInner>,
}

struct CacheInner {
    source: Arc<dyn CertificateHttpSource>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    jitter: Arc<dyn CertificateRefreshJitter>,
    policy: CertificateCachePolicy,
    state: Mutex<CacheState>,
    diagnostic_entry_count: AtomicUsize,
    diagnostic_state: AtomicU8,
    diagnostic_refresh_in_flight: AtomicBool,
}

struct CacheState {
    certificates: Option<Arc<CertificateSet>>,
    refresh: Option<watch::Receiver<Option<RefreshOutcome>>>,
    retry_after_micros: Option<i64>,
}

type RefreshOutcome = Result<Arc<CertificateSet>, SigningKeyResolutionError>;

struct CertificateSet {
    keys: BTreeMap<String, Arc<DecodingKey>>,
    fetched_at_micros: i64,
    refresh_at_micros: i64,
    hard_expiry_micros: i64,
}

impl CertificateSet {
    fn resolve(&self, key_id: &str) -> Result<ResolvedSigningKey, SigningKeyResolutionError> {
        self.keys
            .get(key_id)
            .cloned()
            .map(|key| ResolvedSigningKey { key })
            .ok_or(SigningKeyResolutionError::UnknownKey)
    }

    fn resolve_after_refresh_failure(
        &self,
        key_id: &str,
    ) -> Result<ResolvedSigningKey, SigningKeyResolutionError> {
        self.keys
            .get(key_id)
            .cloned()
            .map(|key| ResolvedSigningKey { key })
            .ok_or(SigningKeyResolutionError::Unavailable)
    }
}

impl FirebaseCertificateCache {
    pub(super) fn new(
        source: Arc<dyn CertificateHttpSource>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        jitter: Arc<dyn CertificateRefreshJitter>,
        policy: CertificateCachePolicy,
    ) -> Self {
        Self {
            inner: Arc::new(CacheInner {
                source,
                clock,
                jitter,
                policy,
                state: Mutex::new(CacheState {
                    certificates: None,
                    refresh: None,
                    retry_after_micros: None,
                }),
                diagnostic_entry_count: AtomicUsize::new(0),
                diagnostic_state: AtomicU8::new(0),
                diagnostic_refresh_in_flight: AtomicBool::new(false),
            }),
        }
    }

    async fn refresh_receiver(
        &self,
        state: &mut CacheState,
    ) -> watch::Receiver<Option<RefreshOutcome>> {
        if let Some(receiver) = &state.refresh {
            return receiver.clone();
        }

        let (sender, receiver) = watch::channel(None);
        state.refresh = Some(receiver.clone());
        self.inner
            .diagnostic_refresh_in_flight
            .store(true, Ordering::Release);

        let cache = self.clone();
        tokio::spawn(async move {
            let outcome = cache.fetch_certificate_set().await;
            let now = cache.inner.clock.now().as_unix_micros();
            {
                let mut state = cache.inner.state.lock().await;
                match &outcome {
                    Ok(set) => {
                        state.certificates = Some(Arc::clone(set));
                        state.retry_after_micros = None;
                        cache
                            .inner
                            .diagnostic_entry_count
                            .store(set.keys.len(), Ordering::Release);
                        cache
                            .inner
                            .diagnostic_state
                            .store(cache_state_code(set, now), Ordering::Release);
                    }
                    Err(_) => {
                        state.retry_after_micros =
                            now.checked_add(REFRESH_FAILURE_RETRY_SECONDS * MICROS_PER_SECOND);
                    }
                }
                state.refresh = None;
            }
            cache
                .inner
                .diagnostic_refresh_in_flight
                .store(false, Ordering::Release);
            let _ = sender.send(Some(outcome));
        });

        receiver
    }

    async fn fetch_certificate_set(&self) -> RefreshOutcome {
        let response = self
            .inner
            .source
            .fetch()
            .await
            .map_err(|_| SigningKeyResolutionError::Unavailable)?;
        validate_response(&response, self.inner.policy)?;

        let ttl_seconds = validated_ttl_seconds(&response, self.inner.policy)?;
        let raw_certificates = parse_certificate_map(response.body(), self.inner.policy)?;
        let mut keys = BTreeMap::new();
        for (key_id, pem) in raw_certificates {
            let decoding_key = DecodingKey::from_rsa_pem(pem.as_bytes())
                .map_err(|_| SigningKeyResolutionError::Unavailable)?;
            keys.insert(key_id, Arc::new(decoding_key));
        }
        if keys.is_empty() {
            return Err(SigningKeyResolutionError::Unavailable);
        }

        let fetched_at_micros = self.inner.clock.now().as_unix_micros();
        let ttl_micros = i64::try_from(ttl_seconds)
            .ok()
            .and_then(|ttl| ttl.checked_mul(MICROS_PER_SECOND))
            .ok_or(SigningKeyResolutionError::Unavailable)?;
        let hard_expiry_micros = fetched_at_micros
            .checked_add(ttl_micros)
            .ok_or(SigningKeyResolutionError::Unavailable)?;

        // The normal ADR-0004 window is greater-of five minutes or 10%, capped at
        // 30 minutes. For lifetimes no longer than twice the five-minute floor, use
        // half the lifetime instead: the normal window would leave an unreasonably
        // small (or empty) post-fetch interval. Jitter remains bounded around either
        // base and never changes hard expiry.
        let base_refresh_ahead = if ttl_seconds <= 2 * MIN_REFRESH_AHEAD_SECONDS {
            ttl_seconds / 2
        } else {
            (ttl_seconds / 10).clamp(MIN_REFRESH_AHEAD_SECONDS, MAX_REFRESH_AHEAD_SECONDS)
        };
        let jitter_basis_points = self
            .inner
            .jitter
            .jitter_basis_points()
            .clamp(-MAX_JITTER_BASIS_POINTS, MAX_JITTER_BASIS_POINTS);
        let adjustment = i128::from(base_refresh_ahead)
            .checked_mul(i128::from(jitter_basis_points))
            .and_then(|value| value.checked_div(10_000))
            .ok_or(SigningKeyResolutionError::Unavailable)?;
        let refresh_ahead = i128::from(base_refresh_ahead)
            .checked_add(adjustment)
            .and_then(|value| u64::try_from(value).ok())
            .ok_or(SigningKeyResolutionError::Unavailable)?;
        let refresh_ahead_micros = i64::try_from(refresh_ahead)
            .ok()
            .and_then(|value| value.checked_mul(MICROS_PER_SECOND))
            .ok_or(SigningKeyResolutionError::Unavailable)?;
        // Retain a fail-safe midpoint if a future policy/jitter change ever covers the
        // complete lifetime. Every accepted set must have a strict interval on both
        // sides of refresh.
        let refresh_offset_micros = if refresh_ahead_micros >= ttl_micros {
            ttl_micros
                .checked_div(2)
                .ok_or(SigningKeyResolutionError::Unavailable)?
        } else {
            ttl_micros
                .checked_sub(refresh_ahead_micros)
                .ok_or(SigningKeyResolutionError::Unavailable)?
        };
        if refresh_offset_micros <= 0 || refresh_offset_micros >= ttl_micros {
            return Err(SigningKeyResolutionError::Unavailable);
        }
        let refresh_at_micros = fetched_at_micros
            .checked_add(refresh_offset_micros)
            .ok_or(SigningKeyResolutionError::Unavailable)?;

        Ok(Arc::new(CertificateSet {
            keys,
            fetched_at_micros,
            refresh_at_micros,
            hard_expiry_micros,
        }))
    }

    async fn await_refresh(
        mut receiver: watch::Receiver<Option<RefreshOutcome>>,
    ) -> RefreshOutcome {
        loop {
            if let Some(outcome) = receiver.borrow().clone() {
                return outcome;
            }
            if receiver.changed().await.is_err() {
                return Err(SigningKeyResolutionError::Unavailable);
            }
        }
    }

    async fn fallback_after_refresh_failure(
        &self,
        key_id: &str,
    ) -> Result<ResolvedSigningKey, SigningKeyResolutionError> {
        let now = self.inner.clock.now().as_unix_micros();
        let state = self.inner.state.lock().await;
        match &state.certificates {
            Some(set) if now < set.hard_expiry_micros => set.resolve_after_refresh_failure(key_id),
            _ => Err(SigningKeyResolutionError::Unavailable),
        }
    }

    /// Fail closed unless a non-empty certificate set is cached and not hard-expired.
    pub(super) async fn ensure_usable_keys(&self) -> Result<(), SigningKeyResolutionError> {
        let now = self.inner.clock.now().as_unix_micros();
        let receiver = {
            let mut state = self.inner.state.lock().await;
            match &state.certificates {
                Some(set) if now < set.refresh_at_micros => {
                    self.inner.diagnostic_state.store(1, Ordering::Release);
                    return nonempty_certificate_set(set);
                }
                Some(set) if now < set.hard_expiry_micros => {
                    self.inner.diagnostic_state.store(2, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return nonempty_certificate_set(set);
                    }
                }
                Some(_) => {
                    self.inner.diagnostic_state.store(3, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return Err(SigningKeyResolutionError::Unavailable);
                    }
                }
                None => {
                    self.inner.diagnostic_state.store(0, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return Err(SigningKeyResolutionError::Unavailable);
                    }
                }
            }
            self.refresh_receiver(&mut state).await
        };

        match Self::await_refresh(receiver).await {
            Ok(set) => nonempty_certificate_set(&set),
            Err(_) => self.fallback_usable_after_refresh_failure().await,
        }
    }

    async fn fallback_usable_after_refresh_failure(&self) -> Result<(), SigningKeyResolutionError> {
        let now = self.inner.clock.now().as_unix_micros();
        let state = self.inner.state.lock().await;
        match &state.certificates {
            Some(set) if now < set.hard_expiry_micros => nonempty_certificate_set(set),
            _ => Err(SigningKeyResolutionError::Unavailable),
        }
    }
}

fn nonempty_certificate_set(set: &CertificateSet) -> Result<(), SigningKeyResolutionError> {
    if set.keys.is_empty() {
        Err(SigningKeyResolutionError::Unavailable)
    } else {
        Ok(())
    }
}

#[async_trait]
impl FirebaseSigningKeySource for FirebaseCertificateCache {
    async fn resolve_key(
        &self,
        key_id: &str,
    ) -> Result<ResolvedSigningKey, SigningKeyResolutionError> {
        if key_id.is_empty()
            || key_id.len() > self.inner.policy.key_id_max_bytes()
            || key_id
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(SigningKeyResolutionError::UnknownKey);
        }

        let now = self.inner.clock.now().as_unix_micros();
        let receiver = {
            let mut state = self.inner.state.lock().await;
            match &state.certificates {
                Some(set) if now < set.refresh_at_micros => {
                    self.inner.diagnostic_state.store(1, Ordering::Release);
                    return set.resolve(key_id);
                }
                Some(set) if now < set.hard_expiry_micros => {
                    self.inner.diagnostic_state.store(2, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return set.resolve_after_refresh_failure(key_id);
                    }
                }
                Some(_) => {
                    self.inner.diagnostic_state.store(3, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return Err(SigningKeyResolutionError::Unavailable);
                    }
                }
                None => {
                    self.inner.diagnostic_state.store(0, Ordering::Release);
                    if state
                        .retry_after_micros
                        .is_some_and(|retry_after| now < retry_after)
                    {
                        return Err(SigningKeyResolutionError::Unavailable);
                    }
                }
            }
            self.refresh_receiver(&mut state).await
        };

        match Self::await_refresh(receiver).await {
            Ok(set) => set.resolve(key_id),
            Err(_) => self.fallback_after_refresh_failure(key_id).await,
        }
    }
}

#[async_trait]
impl FirebaseSigningKeyReadiness for FirebaseCertificateCache {
    async fn signing_key_health(&self) -> FirebaseSigningKeyHealth {
        match self.ensure_usable_keys().await {
            Ok(()) => FirebaseSigningKeyHealth::Ready,
            Err(_) => FirebaseSigningKeyHealth::Unavailable,
        }
    }
}

impl fmt::Debug for FirebaseCertificateCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match self.inner.diagnostic_state.load(Ordering::Acquire) {
            1 => "fresh",
            2 => "refresh_due",
            3 => "expired",
            _ => "empty",
        };
        f.debug_struct("FirebaseCertificateCache")
            .field(
                "entry_count",
                &self.inner.diagnostic_entry_count.load(Ordering::Acquire),
            )
            .field("cache_state", &state)
            .field(
                "refresh_in_flight",
                &self
                    .inner
                    .diagnostic_refresh_in_flight
                    .load(Ordering::Acquire),
            )
            .finish()
    }
}

fn cache_state_code(set: &CertificateSet, now_micros: i64) -> u8 {
    let _ = set.fetched_at_micros;
    if now_micros < set.refresh_at_micros {
        1
    } else if now_micros < set.hard_expiry_micros {
        2
    } else {
        3
    }
}

fn validate_response(
    response: &CertificateHttpResponse,
    policy: CertificateCachePolicy,
) -> Result<(), SigningKeyResolutionError> {
    if !(200..300).contains(&response.status()) {
        return Err(SigningKeyResolutionError::Unavailable);
    }
    if response.body().len() > policy.response_body_max_bytes() {
        return Err(SigningKeyResolutionError::Unavailable);
    }
    Ok(())
}

fn validated_ttl_seconds(
    response: &CertificateHttpResponse,
    policy: CertificateCachePolicy,
) -> Result<u64, SigningKeyResolutionError> {
    let cache_control = response
        .cache_control()
        .ok_or(SigningKeyResolutionError::Unavailable)?;
    let mut max_age = None;
    for directive in cache_control.split(',').map(str::trim) {
        let Some((name, value)) = directive.split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("max-age") {
            if max_age.is_some() {
                return Err(SigningKeyResolutionError::Unavailable);
            }
            let value = value.trim();
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(SigningKeyResolutionError::Unavailable);
            }
            max_age = Some(
                value
                    .parse::<u64>()
                    .map_err(|_| SigningKeyResolutionError::Unavailable)?,
            );
        }
    }
    let max_age = max_age.ok_or(SigningKeyResolutionError::Unavailable)?;
    let age = match response.age() {
        Some(value) if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) => {
            value
                .parse::<u64>()
                .map_err(|_| SigningKeyResolutionError::Unavailable)?
        }
        Some(_) => return Err(SigningKeyResolutionError::Unavailable),
        None => 0,
    };
    let ttl = max_age
        .checked_sub(age)
        .ok_or(SigningKeyResolutionError::Unavailable)?
        .min(policy.maximum_usable_ttl().as_secs());
    if ttl < policy.minimum_usable_ttl().as_secs() {
        return Err(SigningKeyResolutionError::Unavailable);
    }
    Ok(ttl)
}

struct CertificateMapVisitor {
    policy: CertificateCachePolicy,
}

impl<'de> Visitor<'de> for CertificateMapVisitor {
    type Value = BTreeMap<String, String>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a bounded certificate object")
    }

    fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
    where
        M: MapAccess<'de>,
    {
        let mut certificates = BTreeMap::new();
        while let Some((key_id, pem)) = access.next_entry::<String, String>()? {
            if certificates.len() >= self.policy.certificate_entry_max_count() {
                return Err(serde::de::Error::custom("certificate count exceeded"));
            }
            if key_id.is_empty()
                || key_id.len() > self.policy.key_id_max_bytes()
                || key_id
                    .bytes()
                    .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
            {
                return Err(serde::de::Error::custom("invalid certificate key id"));
            }
            if pem.is_empty() || pem.len() > self.policy.pem_max_bytes() {
                return Err(serde::de::Error::custom("invalid certificate value"));
            }
            if certificates.insert(key_id, pem).is_some() {
                return Err(serde::de::Error::custom("duplicate certificate key id"));
            }
        }
        if certificates.is_empty() {
            return Err(serde::de::Error::custom("empty certificate set"));
        }
        Ok(certificates)
    }
}

fn parse_certificate_map(
    body: &[u8],
    policy: CertificateCachePolicy,
) -> Result<BTreeMap<String, String>, SigningKeyResolutionError> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let certificates = (&mut deserializer)
        .deserialize_map(CertificateMapVisitor { policy })
        .map_err(|_| SigningKeyResolutionError::Unavailable)?;
    deserializer
        .end()
        .map_err(|_| SigningKeyResolutionError::Unavailable)?;
    Ok(certificates)
}

/// Production Firebase certificate HTTPS transport settings (ADR-0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CertificateRedirectPolicy {
    Disabled,
}

impl CertificateRedirectPolicy {
    fn apply(self, builder: ClientBuilder) -> ClientBuilder {
        match self {
            Self::Disabled => builder.redirect(reqwest::redirect::Policy::none()),
        }
    }
}

/// Production Firebase certificate HTTPS transport settings (ADR-0004).
#[derive(Debug, Clone, PartialEq, Eq)]
struct CertificateTransportSettings {
    https_only: bool,
    redirect_policy: CertificateRedirectPolicy,
    connect_timeout: Duration,
    request_timeout: Duration,
    endpoint: Url,
    response_body_max_bytes: usize,
}

impl CertificateTransportSettings {
    fn firebase_production(
        policy: CertificateCachePolicy,
    ) -> Result<Self, FirebaseVerifierBuildError> {
        let endpoint = Url::parse(crate::interface::firebase_verifier::FIREBASE_CERTIFICATES_URL)
            .map_err(|_| FirebaseVerifierBuildError::InvalidSettings)?;
        if endpoint.scheme() != "https" {
            return Err(FirebaseVerifierBuildError::InvalidSettings);
        }
        Ok(Self {
            https_only: true,
            redirect_policy: CertificateRedirectPolicy::Disabled,
            connect_timeout: policy.connect_timeout(),
            request_timeout: policy.request_timeout(),
            endpoint,
            response_body_max_bytes: policy.response_body_max_bytes(),
        })
    }

    fn build_reqwest_client(&self) -> Result<Client, FirebaseVerifierBuildError> {
        let builder = Client::builder().https_only(self.https_only);
        self.redirect_policy
            .apply(builder)
            .connect_timeout(self.connect_timeout)
            .timeout(self.request_timeout)
            .build()
            .map_err(|_| FirebaseVerifierBuildError::TransportConstruction)
    }
}

/// Redirect policy value exposed to the test-support evidence seam.
#[cfg(feature = "firebase-test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CertificateRedirectPolicyEvidence {
    Disabled,
}

/// Transport policy snapshot exposed to the test-support evidence seam.
#[cfg(feature = "firebase-test-support")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CertificateTransportEvidenceSnapshot {
    pub(crate) redirect_policy: CertificateRedirectPolicyEvidence,
    pub(crate) https_only: bool,
    pub(crate) connect_timeout: Duration,
    pub(crate) request_timeout: Duration,
    pub(crate) approved_endpoint: String,
}

#[cfg(feature = "firebase-test-support")]
pub(crate) fn production_certificate_transport_evidence() -> CertificateTransportEvidenceSnapshot {
    let settings = CertificateTransportSettings::firebase_production(
        CertificateCachePolicy::firebase_default(),
    )
    .expect("production certificate transport settings");
    let redirect_policy = match settings.redirect_policy {
        CertificateRedirectPolicy::Disabled => CertificateRedirectPolicyEvidence::Disabled,
    };
    CertificateTransportEvidenceSnapshot {
        redirect_policy,
        https_only: settings.https_only,
        connect_timeout: settings.connect_timeout,
        request_timeout: settings.request_timeout,
        approved_endpoint: settings.endpoint.to_string(),
    }
}

pub(super) struct ReqwestCertificateHttpSource {
    client: Client,
    url: Url,
    response_body_max_bytes: usize,
}

impl ReqwestCertificateHttpSource {
    pub(super) fn new(policy: CertificateCachePolicy) -> Result<Self, FirebaseVerifierBuildError> {
        let transport = CertificateTransportSettings::firebase_production(policy)?;
        let client = transport.build_reqwest_client()?;
        Ok(Self {
            client,
            url: transport.endpoint,
            response_body_max_bytes: transport.response_body_max_bytes,
        })
    }
}

#[async_trait]
impl CertificateHttpSource for ReqwestCertificateHttpSource {
    async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError> {
        let mut response = self
            .client
            .get(self.url.clone())
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    CertificateHttpSourceError::Timeout
                } else {
                    CertificateHttpSourceError::Transport
                }
            })?;
        if response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|length| length > self.response_body_max_bytes as u64)
        {
            return Err(CertificateHttpSourceError::ResponseTooLarge);
        }
        let status = response.status().as_u16();
        let cache_control = header_text(response.headers().get(CACHE_CONTROL))?;
        let age = header_text(response.headers().get(AGE))?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            if error.is_timeout() {
                CertificateHttpSourceError::Timeout
            } else {
                CertificateHttpSourceError::Transport
            }
        })? {
            if body.len().saturating_add(chunk.len()) > self.response_body_max_bytes {
                return Err(CertificateHttpSourceError::ResponseTooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(CertificateHttpResponse::new(
            status,
            cache_control,
            age,
            body,
        ))
    }
}

impl fmt::Debug for ReqwestCertificateHttpSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReqwestCertificateHttpSource")
            .field("url", &"REDACTED")
            .field("response_body_max_bytes", &self.response_body_max_bytes)
            .finish()
    }
}

fn header_text(
    value: Option<&reqwest::header::HeaderValue>,
) -> Result<Option<String>, CertificateHttpSourceError> {
    value
        .map(|value| {
            value
                .to_str()
                .map(str::to_owned)
                .map_err(|_| CertificateHttpSourceError::InvalidResponse)
        })
        .transpose()
}

pub(super) struct SystemCertificateRefreshJitter;

impl CertificateRefreshJitter for SystemCertificateRefreshJitter {
    fn jitter_basis_points(&self) -> i16 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        i16::try_from(nanos % 2_001).map_or(0, |value| value - 1_000)
    }
}

impl fmt::Debug for SystemCertificateRefreshJitter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SystemCertificateRefreshJitter")
    }
}
