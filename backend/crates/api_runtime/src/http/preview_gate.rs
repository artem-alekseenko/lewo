//! Closed preview layer, page, stylesheet, form target and cookie (033 FR-002 to FR-005).
//!
//! The form target compares login and password in constant time, allows 10
//! attempts a minute per client abuse scope and reads at most 1 KiB of body. A
//! match sets `__Host-lewo_preview`, which holds only its end time and an
//! HMAC-SHA-256 under a key derived from the operation digest key, the login and
//! the password hash, so a changed login or password ends every earlier access.
//! The page is Russian, needs no script and sends `Cache-Control: no-store`,
//! `X-Robots-Tag: noindex` and a Content Security Policy without `unsafe-inline`.
//!
//! [`PreviewGate::wrap`] applies FR-002 around a whole router: without a valid
//! cookie only `/live`, `/ready`, the stylesheet and the form target pass.

use std::fmt;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, Response as HttpResponse, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use governor::Quota;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use shared_kernel::{ServerClock, ServerInstant};

use crate::config::settings::{PreviewSettings, decode_lowercase_sha256_hex};
use crate::http::error_envelope::{
    CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::rate_limit::{BoundedGcra, PRE_AUTH_MAX_KEYS, RateLimitClock};
use crate::http::trusted_proxy::{AbuseScope, AbuseScopeError, TrustedProxyState};

type HmacSha256 = Hmac<Sha256>;

/// Name of the preview cookie (FR-004).
pub const PREVIEW_COOKIE_NAME: &str = "__Host-lewo_preview";
/// Lifetime of the preview cookie (FR-004).
pub const PREVIEW_COOKIE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Form target of the preview page (FR-003).
pub const PREVIEW_FORM_PATH: &str = "/preview/sign-in";
/// Stylesheet of the preview page (FR-005).
pub const PREVIEW_STYLESHEET_PATH: &str = "/preview/style.css";
/// Largest accepted form body in bytes (FR-003).
pub const PREVIEW_FORM_MAX_BODY_BYTES: usize = 1024;
/// Form attempts a client may make per minute (FR-003).
pub const PREVIEW_ATTEMPTS_PER_MINUTE: u32 = 10;

const KEY_DOMAIN: &[u8] = b"lewo.api-runtime.preview-cookie-key\0";
const COOKIE_DOMAIN: &[u8] = b"lewo.api-runtime.preview-cookie\0";
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; style-src 'self'; form-action 'self'; \
     base-uri 'none'; frame-ancestors 'none'";
static X_ROBOTS_TAG: HeaderName = HeaderName::from_static("x-robots-tag");

const STYLESHEET: &str = "\
body{margin:0;font-family:system-ui,sans-serif;background:#f6f6f4;color:#1d1d1b}
main{max-width:22rem;margin:4rem auto;padding:1.5rem;background:#fff;border-radius:.5rem}
h1{font-size:1.4rem;margin:0 0 1rem}
form{display:grid;gap:.5rem}
label{font-weight:600}
input{font:inherit;padding:.5rem;border:1px solid #767676;border-radius:.25rem}
button{font:inherit;margin-top:.75rem;padding:.6rem;border:0;border-radius:.25rem;background:#1d4ed8;color:#fff}
.error{color:#a40000;font-weight:600}
";

/// Message shown on the preview page after a refused form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMessage {
    /// AC-US1-003: does not say which of the two is wrong.
    WrongCredentials,
    TooManyAttempts,
    BodyTooLarge,
}

impl PreviewMessage {
    fn text(self) -> &'static str {
        match self {
            Self::WrongCredentials => "Логин или пароль не подходят.",
            Self::TooManyAttempts => "Слишком много попыток. Попробуйте снова через минуту.",
            Self::BodyTooLarge => "Запрос слишком большой.",
        }
    }
}

/// HMAC key of the preview cookie, bound to the operation digest key, login and
/// password hash (FR-004). Debug output never shows the key.
#[derive(Clone)]
pub struct PreviewCookieKey([u8; 32]);

impl PreviewCookieKey {
    /// Derive the key; a different login or password hash gives a different key.
    #[must_use]
    pub fn derive(operation_digest_key: &[u8], preview: &PreviewSettings) -> Self {
        let mut mac = HmacSha256::new_from_slice(operation_digest_key)
            .expect("HMAC-SHA256 accepts keys of any length");
        let login = preview.login().as_bytes();
        mac.update(KEY_DOMAIN);
        mac.update(&u64::try_from(login.len()).unwrap_or(u64::MAX).to_be_bytes());
        mac.update(login);
        mac.update(preview.password_sha256());
        Self(mac.finalize().into_bytes().into())
    }

    fn cookie_mac(&self, expires_unix_secs: u64) -> HmacSha256 {
        let mut mac =
            HmacSha256::new_from_slice(&self.0).expect("HMAC-SHA256 accepts a 32-byte key");
        mac.update(COOKIE_DOMAIN);
        mac.update(expires_unix_secs.to_string().as_bytes());
        mac
    }
}

impl fmt::Debug for PreviewCookieKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreviewCookieKey(REDACTED)")
    }
}

/// `Set-Cookie` value for a cookie valid for 30 days from `now` (FR-004).
#[must_use]
pub fn issue_preview_cookie(key: &PreviewCookieKey, now: ServerInstant) -> String {
    let expires = unix_secs(now).saturating_add(PREVIEW_COOKIE_MAX_AGE.as_secs());
    let tag = key.cookie_mac(expires).finalize().into_bytes();
    let mut value = format!("{PREVIEW_COOKIE_NAME}={expires}.");
    for byte in tag {
        value.push_str(&format!("{byte:02x}"));
    }
    value.push_str(&format!(
        "; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
        PREVIEW_COOKIE_MAX_AGE.as_secs()
    ));
    value
}

/// True when `headers` carry a preview cookie made under `key` whose end time is
/// after `now` (FR-004).
#[must_use]
pub fn preview_cookie_is_valid(
    key: &PreviewCookieKey,
    headers: &HeaderMap,
    now: ServerInstant,
) -> bool {
    let now = unix_secs(now);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == PREVIEW_COOKIE_NAME)
        .any(|(_, value)| cookie_value_is_valid(key, value, now))
}

fn cookie_value_is_valid(key: &PreviewCookieKey, value: &str, now: u64) -> bool {
    let Some((expires, tag)) = value.split_once('.') else {
        return false;
    };
    if expires.is_empty() || expires.len() > 20 || !expires.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let (Ok(expires), Some(tag)) = (expires.parse::<u64>(), decode_lowercase_sha256_hex(tag))
    else {
        return false;
    };
    key.cookie_mac(expires).verify_slice(&tag).is_ok() && now < expires
}

fn unix_secs(now: ServerInstant) -> u64 {
    u64::try_from(now.as_unix_micros().div_euclid(1_000_000)).unwrap_or(0)
}

/// The preview page with `status` and an optional message (FR-005).
#[must_use]
pub fn preview_page_response(status: StatusCode, message: Option<PreviewMessage>) -> Response {
    let (notice, described) = match message {
        Some(message) => (
            format!(
                "<p id=\"preview-error\" class=\"error\" role=\"alert\">{}</p>\n",
                message.text()
            ),
            " aria-describedby=\"preview-error\"",
        ),
        None => (String::new(), ""),
    };
    let html = format!(
        "<!doctype html>
<html lang=\"ru\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<meta name=\"robots\" content=\"noindex\">
<title>LEWO — закрытый доступ</title>
<link rel=\"stylesheet\" href=\"{PREVIEW_STYLESHEET_PATH}\">
</head>
<body>
<main>
<h1>LEWO пока закрыт</h1>
<p>Сайт готовится к открытию. Войдите с логином и паролем, которые вам дали.</p>
{notice}<form method=\"post\" action=\"{PREVIEW_FORM_PATH}\">
<label for=\"preview-login\">Логин</label>
<input id=\"preview-login\" name=\"login\" type=\"text\" autocomplete=\"username\" maxlength=\"64\" required{described}>
<label for=\"preview-password\">Пароль</label>
<input id=\"preview-password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required{described}>
<button type=\"submit\">Войти</button>
</form>
</main>
</body>
</html>
"
    );
    with_preview_headers(status, "text/html; charset=utf-8", Body::from(html))
}

fn with_preview_headers(status: StatusCode, content_type: &'static str, body: Body) -> Response {
    HttpResponse::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(&X_ROBOTS_TAG, "noindex")
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Preview credentials, cookie key and attempt limiter behind the form target.
#[derive(Clone)]
pub struct PreviewGate {
    inner: Arc<PreviewGateInner>,
}

struct PreviewGateInner {
    login_sha256: [u8; 32],
    password_sha256: [u8; 32],
    cookie_key: PreviewCookieKey,
    attempts: BoundedGcra<AbuseScope>,
    proxy: TrustedProxyState,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl fmt::Debug for PreviewGate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreviewGate(REDACTED)")
    }
}

impl PreviewGate {
    /// Gate for `preview`, keyed by the operation digest key, with a production
    /// attempt clock.
    #[must_use]
    pub fn new(
        preview: &PreviewSettings,
        operation_digest_key: &[u8],
        proxy: TrustedProxyState,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Self {
        Self::with_attempt_clock(
            preview,
            operation_digest_key,
            proxy,
            clock,
            RateLimitClock::production(),
        )
    }

    /// Same as [`Self::new`] with an injectable attempt clock (tests).
    #[must_use]
    pub fn with_attempt_clock(
        preview: &PreviewSettings,
        operation_digest_key: &[u8],
        proxy: TrustedProxyState,
        clock: Arc<dyn ServerClock + Send + Sync>,
        attempt_clock: RateLimitClock,
    ) -> Self {
        let per_minute =
            NonZeroU32::new(PREVIEW_ATTEMPTS_PER_MINUTE).expect("attempt quota is non-zero");
        Self {
            inner: Arc::new(PreviewGateInner {
                login_sha256: Sha256::digest(preview.login().as_bytes()).into(),
                password_sha256: *preview.password_sha256(),
                cookie_key: PreviewCookieKey::derive(operation_digest_key, preview),
                attempts: BoundedGcra::new(
                    Quota::per_minute(per_minute),
                    attempt_clock,
                    PRE_AUTH_MAX_KEYS,
                ),
                proxy,
                clock,
            }),
        }
    }

    #[must_use]
    pub fn cookie_key(&self) -> &PreviewCookieKey {
        &self.inner.cookie_key
    }

    /// Router with the stylesheet and the form target.
    pub fn router(&self) -> Router {
        Router::new()
            .route(PREVIEW_STYLESHEET_PATH, get(stylesheet))
            .route(PREVIEW_FORM_PATH, post(sign_in))
            .with_state(self.clone())
    }

    /// `app` with the preview stylesheet and form target, behind the check of
    /// FR-002. Put it around the whole router, outside authentication and every
    /// layer that reaches a database.
    pub fn wrap(&self, app: Router, correlation_ids: Arc<dyn CorrelationIdProvider>) -> Router {
        self.router()
            .merge(app)
            .layer(middleware::from_fn_with_state(
                PreviewLayerState {
                    gate: self.clone(),
                    correlation_ids,
                },
                enforce_preview,
            ))
    }

    /// Both comparisons always run over fixed-length digests, so neither the
    /// result nor the time tells which value was wrong.
    fn credentials_match(&self, login: &str, password: &str) -> bool {
        let login: [u8; 32] = Sha256::digest(login.as_bytes()).into();
        let password: [u8; 32] = Sha256::digest(password.as_bytes()).into();
        let login_ok = digests_equal(&login, &self.inner.login_sha256);
        let password_ok = digests_equal(&password, &self.inner.password_sha256);
        login_ok & password_ok
    }
}

fn digests_equal(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let diff = a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

#[derive(Clone)]
struct PreviewLayerState {
    gate: PreviewGate,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

/// Answer of the closed preview to a request without a valid cookie (FR-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClosedAnswer {
    Page,
    ApiClosed,
    NotFound,
}

/// `None` for the open paths `/live`, `/ready`, `/sw.js`, the stylesheet and the form
/// target. A browser requests a module service worker without cookies, so a closed
/// `/sw.js` could never be registered.
/// Paths under `/api/` get `preview_closed`. `/assets/`, any other file
/// path (last segment with an extension) and other methods get 404. A `GET` or
/// `HEAD` of any remaining path is a page path and gets the preview page.
fn closed_answer(method: &Method, path: &str) -> Option<ClosedAnswer> {
    if matches!(
        path,
        "/live" | "/ready" | "/sw.js" | PREVIEW_STYLESHEET_PATH | PREVIEW_FORM_PATH
    ) {
        return None;
    }
    if path == "/api" || path.starts_with("/api/") {
        return Some(ClosedAnswer::ApiClosed);
    }
    let is_file = path == "/assets"
        || path.starts_with("/assets/")
        || path
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains('.'));
    if is_file || !(method == Method::GET || method == Method::HEAD) {
        return Some(ClosedAnswer::NotFound);
    }
    Some(ClosedAnswer::Page)
}

async fn enforce_preview(
    State(state): State<PreviewLayerState>,
    request: Request,
    next: Next,
) -> Response {
    let Some(answer) = closed_answer(request.method(), request.uri().path()) else {
        return next.run(request).await;
    };
    let now = state.gate.inner.clock.now();
    if preview_cookie_is_valid(state.gate.cookie_key(), request.headers(), now) {
        let path = request.uri().path();
        let account_policy =
            path == "/api/v1/account-policy" || path.starts_with("/api/v1/account-policy/");
        let mut response = next.run(request).await;
        if account_policy && response.status() == StatusCode::OK {
            response
                .headers_mut()
                .insert("x-lewo-closed-preview", HeaderValue::from_static("true"));
        }
        return response;
    }
    let mut response = match answer {
        ClosedAnswer::Page => return preview_page_response(StatusCode::OK, None),
        ClosedAnswer::ApiClosed => {
            let correlation_id = request
                .extensions()
                .get::<RequestCorrelationId>()
                .cloned()
                .unwrap_or_else(|| state.correlation_ids.next_correlation_id());
            api_error_response(
                StatusCode::UNAUTHORIZED,
                "preview_closed",
                "error.preview_closed",
                &correlation_id,
            )
        }
        ClosedAnswer::NotFound => (StatusCode::NOT_FOUND, "not found").into_response(),
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn stylesheet() -> Response {
    with_preview_headers(
        StatusCode::OK,
        "text/css; charset=utf-8",
        Body::from(STYLESHEET),
    )
}

async fn sign_in(State(gate): State<PreviewGate>, request: Request) -> Response {
    let Some(ConnectInfo(peer)) = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied()
    else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let scope = match gate.inner.proxy.resolve(peer, request.headers()) {
        Ok(scope) => scope,
        Err(AbuseScopeError::MissingPeer) => {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        Err(AbuseScopeError::InvalidForwarded(_)) => {
            return StatusCode::BAD_REQUEST.into_response();
        }
    };
    if let Err(decision) = gate.inner.attempts.check(scope) {
        let mut response = preview_page_response(
            StatusCode::TOO_MANY_REQUESTS,
            Some(PreviewMessage::TooManyAttempts),
        );
        if let Ok(value) = HeaderValue::from_str(&decision.retry_after_seconds().to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        return response;
    }
    let Ok(body) = to_bytes(request.into_body(), PREVIEW_FORM_MAX_BODY_BYTES).await else {
        return preview_page_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            Some(PreviewMessage::BodyTooLarge),
        );
    };
    let (login, password) = form_credentials(&body);
    if !gate.credentials_match(&login, &password) {
        return preview_page_response(
            StatusCode::UNAUTHORIZED,
            Some(PreviewMessage::WrongCredentials),
        );
    }
    let cookie = issue_preview_cookie(&gate.inner.cookie_key, gate.inner.clock.now());
    let mut response = with_preview_headers(
        StatusCode::SEE_OTHER,
        "text/plain; charset=utf-8",
        Body::empty(),
    );
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/"));
    match HeaderValue::from_str(&cookie) {
        Ok(value) => {
            response.headers_mut().insert(header::SET_COOKIE, value);
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// First `login` and `password` fields of a form body; a missing field is empty.
fn form_credentials(body: &[u8]) -> (String, String) {
    let mut login = None;
    let mut password = None;
    for (name, value) in url::form_urlencoded::parse(body) {
        match name.as_ref() {
            "login" if login.is_none() => login = Some(value.into_owned()),
            "password" if password.is_none() => password = Some(value.into_owned()),
            _ => {}
        }
    }
    (login.unwrap_or_default(), password.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;
    use crate::config::settings::{
        RuntimeSettings, TrustedProxyPeer, injected_map_settings_for_unit_tests,
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const LOGIN: &str = "preview-unit-login";
    // `HASH` is the SHA-256 of the password "test".
    const RIGHT_FORM: &str = "login=preview-unit-login&password=test";
    const HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    const OTHER_HASH: &str = "60303ae22b998861bce3b28f33eec1be758a213c86c93c076dbe9f558c11c752";
    const OPERATION_KEY: [u8; 32] = [0x33; 32];
    const NOW_MICROS: i64 = 1_800_000_000_000_000;
    const CLIENT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 50)), 443);
    const OTHER_CLIENT: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7)), 443);

    struct TestClock(AtomicI64);

    impl ServerClock for TestClock {
        fn now(&self) -> ServerInstant {
            ServerInstant::from_unix_micros(self.0.load(Ordering::SeqCst))
        }
    }

    fn preview(login: &str, hash: &str) -> PreviewSettings {
        let mut source = injected_map_settings_for_unit_tests();
        source.insert("LEWO_PREVIEW_LOGIN", login);
        source.insert("LEWO_PREVIEW_PASSWORD_SHA256", hash);
        RuntimeSettings::load(&source)
            .expect("settings")
            .preview
            .expect("preview on")
    }

    fn now() -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS)
    }

    fn key() -> PreviewCookieKey {
        PreviewCookieKey::derive(&OPERATION_KEY, &preview(LOGIN, HASH))
    }

    fn gate() -> PreviewGate {
        PreviewGate::with_attempt_clock(
            &preview(LOGIN, HASH),
            &OPERATION_KEY,
            TrustedProxyState::from_parts(
                TrustedProxyPeer::Ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))),
                [0x11; 32],
            ),
            Arc::new(TestClock(AtomicI64::new(NOW_MICROS))),
            RateLimitClock::production(),
        )
    }

    fn form_request(peer: SocketAddr, body: impl Into<Body>) -> Request {
        let mut request = Request::builder()
            .method("POST")
            .uri(PREVIEW_FORM_PATH)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body.into())
            .expect("request");
        request.extensions_mut().insert(ConnectInfo(peer));
        request
    }

    async fn send(gate: &PreviewGate, request: Request) -> Response {
        gate.router().oneshot(request).await.expect("response")
    }

    async fn body_text(response: Response) -> String {
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        String::from_utf8(bytes.to_vec()).expect("utf-8")
    }

    fn cookie_headers(cookie: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, cookie.parse().expect("cookie header"));
        headers
    }

    /// `name=value` part of a `Set-Cookie` value.
    fn cookie_pair(set_cookie: &str) -> &str {
        set_cookie.split(';').next().expect("cookie pair")
    }

    fn assert_page_headers(response: &Response) {
        let headers = response.headers();
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers["x-robots-tag"], "noindex");
        let csp = headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .expect("csp");
        assert!(csp.contains("default-src 'none'"));
        assert!(!csp.contains("unsafe-inline"));
    }

    #[tokio::test]
    async fn right_login_and_password_redirect_home_with_cookie() {
        let gate = gate();
        let response = send(&gate, form_request(CLIENT, RIGHT_FORM)).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/");
        assert_page_headers(&response);
        let set_cookie = response.headers()[header::SET_COOKIE]
            .to_str()
            .expect("cookie");
        let headers = cookie_headers(cookie_pair(set_cookie));
        assert!(preview_cookie_is_valid(gate.cookie_key(), &headers, now()));
    }

    #[tokio::test]
    async fn wrong_login_or_password_answers_401_with_the_same_message() {
        let gate = gate();
        for body in [
            "login=preview-unit-login&password=wrong",
            "login=other-login&password=test",
            "login=preview-unit-login",
            "",
        ] {
            let response = send(&gate, form_request(CLIENT, body)).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{body}");
            assert!(response.headers().get(header::SET_COOKIE).is_none());
            assert_page_headers(&response);
            let html = body_text(response).await;
            assert!(html.contains("role=\"alert\">Логин или пароль не подходят.</p>"));
        }
    }

    #[tokio::test]
    async fn eleventh_attempt_in_a_minute_answers_429() {
        let gate = gate();
        for _ in 0..PREVIEW_ATTEMPTS_PER_MINUTE {
            let response = send(&gate, form_request(CLIENT, "login=x&password=y")).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        let response = send(&gate, form_request(CLIENT, RIGHT_FORM)).await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        assert!(response.headers().contains_key(header::RETRY_AFTER));
        assert_page_headers(&response);

        let other = send(&gate, form_request(OTHER_CLIENT, "login=x&password=y")).await;
        assert_eq!(other.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn body_over_one_kibibyte_is_refused() {
        let gate = gate();
        let prefix = format!("{RIGHT_FORM}&pad=");
        let exact = format!(
            "{prefix}{}",
            "a".repeat(PREVIEW_FORM_MAX_BODY_BYTES - prefix.len())
        );
        let response = send(&gate, form_request(CLIENT, exact.clone())).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);

        let response = send(&gate, form_request(CLIENT, format!("{exact}a"))).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
    }

    #[tokio::test]
    async fn form_without_peer_fails_closed() {
        let request = Request::builder()
            .method("POST")
            .uri(PREVIEW_FORM_PATH)
            .body(Body::from(RIGHT_FORM))
            .expect("request");
        let response = send(&gate(), request).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
    }

    #[test]
    fn cookie_has_every_attribute() {
        let set_cookie = issue_preview_cookie(&key(), now());
        let mut parts = set_cookie.split("; ");
        let (name, value) = parts
            .next()
            .expect("pair")
            .split_once('=')
            .expect("name=value");
        assert_eq!(name, "__Host-lewo_preview");
        let (expires, tag) = value.split_once('.').expect("end time and tag");
        assert_eq!(
            expires.parse::<u64>().expect("end time"),
            1_800_000_000 + 30 * 24 * 60 * 60
        );
        assert_eq!(tag.len(), 64);
        assert!(
            tag.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        let mut attributes: Vec<&str> = parts.collect();
        attributes.sort_unstable();
        assert_eq!(
            attributes,
            [
                "HttpOnly",
                "Max-Age=2592000",
                "Path=/",
                "SameSite=Lax",
                "Secure"
            ]
        );
    }

    #[test]
    fn cookie_that_is_changed_is_refused() {
        let key = key();
        let pair = issue_preview_cookie(&key, now());
        let pair = cookie_pair(&pair);
        assert!(preview_cookie_is_valid(&key, &cookie_headers(pair), now()));
        assert!(preview_cookie_is_valid(
            &key,
            &cookie_headers(&format!("theme=dark; {pair}")),
            now()
        ));

        let (name_value, tag) = pair.rsplit_once('.').expect("tag");
        let (name, expires) = name_value.split_once('=').expect("name");
        let flipped = format!(
            "{}{}",
            &tag[..63],
            if tag.ends_with('0') { '1' } else { '0' }
        );
        let later = expires.parse::<u64>().expect("end time") + 1;
        for changed in [
            format!("{name_value}.{flipped}"),
            format!("{name}={later}.{tag}"),
            format!("{name_value}.{}", tag.to_ascii_uppercase()),
            format!("{name_value}.{}", &tag[..62]),
            format!("{name}={tag}"),
            format!("lewo_preview={expires}.{tag}"),
            String::new(),
        ] {
            let headers = if changed.is_empty() {
                HeaderMap::new()
            } else {
                cookie_headers(&changed)
            };
            assert!(!preview_cookie_is_valid(&key, &headers, now()), "{changed}");
        }
    }

    #[test]
    fn cookie_that_is_too_old_is_refused() {
        let key = key();
        let set_cookie = issue_preview_cookie(&key, now());
        let headers = cookie_headers(cookie_pair(&set_cookie));
        let max_age_micros = i64::try_from(PREVIEW_COOKIE_MAX_AGE.as_micros()).expect("micros");
        let last = ServerInstant::from_unix_micros(NOW_MICROS + max_age_micros - 1_000_000);
        let end = ServerInstant::from_unix_micros(NOW_MICROS + max_age_micros);
        assert!(preview_cookie_is_valid(&key, &headers, last));
        assert!(!preview_cookie_is_valid(&key, &headers, end));
    }

    #[test]
    fn cookie_made_under_another_password_or_login_is_refused() {
        let set_cookie = issue_preview_cookie(&key(), now());
        let headers = cookie_headers(cookie_pair(&set_cookie));
        for other in [
            PreviewCookieKey::derive(&OPERATION_KEY, &preview(LOGIN, OTHER_HASH)),
            PreviewCookieKey::derive(&OPERATION_KEY, &preview("other-login", HASH)),
            PreviewCookieKey::derive(&[0x44; 32], &preview(LOGIN, HASH)),
        ] {
            assert!(!preview_cookie_is_valid(&other, &headers, now()));
        }
    }

    #[tokio::test]
    async fn page_is_russian_without_script_with_labelled_fields() {
        let response = preview_page_response(StatusCode::OK, None);
        assert_eq!(response.status(), StatusCode::OK);
        assert_page_headers(&response);
        let html = body_text(response).await;
        assert!(html.contains("<html lang=\"ru\">"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("role=\"alert\""));
        assert!(html.contains(&format!("method=\"post\" action=\"{PREVIEW_FORM_PATH}\"")));
        for id in ["preview-login", "preview-password"] {
            assert!(html.contains(&format!("<label for=\"{id}\">")));
            assert!(html.contains(&format!("<input id=\"{id}\"")));
        }
    }

    #[tokio::test]
    async fn stylesheet_is_served() {
        let request = Request::builder()
            .uri(PREVIEW_STYLESHEET_PATH)
            .body(Body::empty())
            .expect("request");
        let response = send(&gate(), request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/css; charset=utf-8"
        );
    }

    const CORRELATION: &str = "00000000-0000-4000-8000-000000000033";

    #[derive(Debug)]
    struct FixedCorrelation;

    impl CorrelationIdProvider for FixedCorrelation {
        fn next_correlation_id(&self) -> RequestCorrelationId {
            RequestCorrelationId::new(CORRELATION.to_owned()).expect("correlation id")
        }
    }

    /// Stand-in for the whole application router: every path answers `app`.
    fn wrapped_app() -> Router {
        let app = Router::new()
            .route("/live", get(|| async { "app" }))
            .route("/ready", get(|| async { "app" }))
            .route("/api/v1/language-profile", get(|| async { "app" }))
            .fallback(|| async { "app" });
        gate().wrap(app, Arc::new(FixedCorrelation))
    }

    fn layer_request(method: &str, path: &str, cookie: Option<&str>) -> Request {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        let mut request = builder.body(Body::empty()).expect("request");
        request.extensions_mut().insert(ConnectInfo(CLIENT));
        request
    }

    async fn through_layer(method: &str, path: &str, cookie: Option<&str>) -> (StatusCode, String) {
        let response = wrapped_app()
            .oneshot(layer_request(method, path, cookie))
            .await
            .expect("response");
        let status = response.status();
        (status, body_text(response).await)
    }

    fn valid_cookie() -> String {
        cookie_pair(&issue_preview_cookie(&key(), now())).to_owned()
    }

    #[tokio::test]
    async fn layer_without_cookie_shows_page_and_refuses_application() {
        for path in ["/", "/vocabulary", "/onboarding/start"] {
            let response = wrapped_app()
                .oneshot(layer_request("GET", path, None))
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_page_headers(&response);
            let html = body_text(response).await;
            assert!(
                html.contains(&format!("action=\"{PREVIEW_FORM_PATH}\"")),
                "{path}"
            );
        }
        let (status, _) = through_layer("HEAD", "/", None).await;
        assert_eq!(status, StatusCode::OK);

        let response = wrapped_app()
            .oneshot(layer_request("GET", "/api/v1/language-profile", None))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = body_text(response).await;
        assert!(body.contains("\"code\":\"preview_closed\""), "{body}");
        assert!(body.contains(CORRELATION), "{body}");
        let (status, body) = through_layer("POST", "/api/v1/vocabulary/entries", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.contains("preview_closed"), "{body}");

        for (method, path) in [
            ("GET", "/assets/index-abc123.js"),
            ("GET", "/assets/"),
            ("GET", "/manifest.webmanifest"),
            ("POST", "/"),
        ] {
            let (status, body) = through_layer(method, path, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
            assert_ne!(body, "app", "{method} {path}");
        }
    }

    #[tokio::test]
    async fn only_admitted_policy_responses_mark_closed_preview() {
        let cookie = valid_cookie();
        for (path, access, expected) in [
            (
                "/api/v1/account-policy",
                Some(cookie.as_str()),
                Some("true"),
            ),
            (
                "/api/v1/account-policy/sync",
                Some(cookie.as_str()),
                Some("true"),
            ),
            ("/api/v1/account-policy/sync", None, None),
            ("/api/v1/language-profile", Some(cookie.as_str()), None),
        ] {
            let response = wrapped_app()
                .oneshot(layer_request("GET", path, access))
                .await
                .expect("response");
            assert_eq!(
                response
                    .headers()
                    .get("x-lewo-closed-preview")
                    .and_then(|v| v.to_str().ok()),
                expected
            );
        }
    }

    #[tokio::test]
    async fn layer_keeps_open_paths_open_without_cookie() {
        for path in ["/live", "/ready", "/sw.js"] {
            assert_eq!(
                through_layer("GET", path, None).await,
                (StatusCode::OK, "app".to_owned()),
                "{path}"
            );
        }
        let (status, body) = through_layer("GET", PREVIEW_STYLESHEET_PATH, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, STYLESHEET);
        let response = wrapped_app()
            .oneshot(form_request(CLIENT, RIGHT_FORM))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(response.headers().contains_key(header::SET_COOKIE));
    }

    #[tokio::test]
    async fn layer_with_valid_cookie_passes_everything_to_the_application() {
        let cookie = valid_cookie();
        for (method, path) in [
            ("GET", "/"),
            ("GET", "/vocabulary"),
            ("GET", "/assets/index-abc123.js"),
            ("GET", "/sw.js"),
            ("GET", "/api/v1/language-profile"),
            ("POST", "/api/v1/vocabulary/entries"),
            ("GET", "/live"),
            ("GET", "/ready"),
        ] {
            assert_eq!(
                through_layer(method, path, Some(&cookie)).await,
                (StatusCode::OK, "app".to_owned()),
                "{method} {path}"
            );
        }
        let (status, body) = through_layer("GET", PREVIEW_STYLESHEET_PATH, Some(&cookie)).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, STYLESHEET));

        let mut form = form_request(CLIENT, RIGHT_FORM);
        form.headers_mut()
            .insert(header::COOKIE, cookie.parse().expect("cookie header"));
        let response = wrapped_app().oneshot(form).await.expect("response");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(response.headers().contains_key(header::SET_COOKIE));
        assert_ne!(body_text(response).await, "app");
    }

    #[tokio::test]
    async fn layer_refuses_cookie_that_is_changed_or_made_under_another_password() {
        let other = PreviewCookieKey::derive(&OPERATION_KEY, &preview(LOGIN, OTHER_HASH));
        let foreign = cookie_pair(&issue_preview_cookie(&other, now())).to_owned();
        let valid = valid_cookie();
        let flipped = if valid.ends_with('0') { '1' } else { '0' };
        let changed = format!("{}{flipped}", &valid[..valid.len() - 1]);
        for cookie in [foreign, changed] {
            let (status, body) =
                through_layer("GET", "/api/v1/language-profile", Some(&cookie)).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{cookie}");
            assert!(body.contains("preview_closed"));
            let (status, body) =
                through_layer("GET", "/assets/index-abc123.js", Some(&cookie)).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_ne!(body, "app");
        }
    }

    #[test]
    fn debug_output_shows_no_secret() {
        let shown = format!("{:?} {:?}", gate(), key());
        assert!(!shown.contains(LOGIN));
        assert_eq!(shown, "PreviewGate(REDACTED) PreviewCookieKey(REDACTED)");
    }
}
