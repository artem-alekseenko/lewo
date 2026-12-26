//! Trusted-proxy RFC 7239 `Forwarded` parsing for pre-auth abuse scope (T139).
//!
//! Accepts exactly one trusted hop when the socket peer matches the configured
//! reverse-proxy allowlist. Multiple, obfuscated, or malformed `Forwarded` values
//! from that peer are rejected. `X-Forwarded-For` is never read and never selects
//! the abuse scope. Untrusted peers and a trusted peer with no `Forwarded` header
//! use the socket address. The scope is IPv4 `/32` or IPv6 `/64`, HMACed with a
//! process-local secret so raw addresses are not retained as limiter keys.
//!
//! Router registration of this middleware is T140.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::HeaderName;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, KeyInit, Mac};
use rand::TryRng;
use rand::rngs::SysRng;
use sha2::Sha256;
use thiserror::Error;

use crate::config::settings::{TrustedProxyPeer, TrustedProxySettings};

type HmacSha256 = Hmac<Sha256>;

/// Combined `Forwarded` header bytes for a single hop stay well below this cap.
const MAX_FORWARDED_HEADER_BYTES: usize = 512;
const ABUSE_SCOPE_ENCODING_VERSION: u8 = 1;
const ABUSE_SCOPE_FAMILY_IPV4: u8 = 4;
const ABUSE_SCOPE_FAMILY_IPV6: u8 = 6;
const DOMAIN_SEPARATOR: &[u8] = b"lewo.api-runtime.preauth-abuse-scope\0";

static FORWARDED: HeaderName = HeaderName::from_static("forwarded");

/// Process-local trusted-proxy configuration used to derive [`AbuseScope`].
#[derive(Clone)]
pub struct TrustedProxyState {
    peer: TrustedProxyPeer,
    hmac_key: [u8; 32],
}

impl TrustedProxyState {
    /// Generate a process-local HMAC key for the configured proxy peer.
    #[must_use]
    pub fn new(peer: TrustedProxyPeer) -> Self {
        let mut hmac_key = [0_u8; 32];
        SysRng
            .try_fill_bytes(&mut hmac_key)
            .expect("OS randomness unavailable");
        Self { peer, hmac_key }
    }

    /// Construct from validated runtime settings.
    #[must_use]
    pub fn from_settings(settings: &TrustedProxySettings) -> Self {
        Self::new(settings.peer.clone())
    }

    /// Deterministic constructor for tests. Production uses [`Self::new`].
    #[must_use]
    pub fn from_parts(peer: TrustedProxyPeer, hmac_key: [u8; 32]) -> Self {
        Self { peer, hmac_key }
    }

    #[must_use]
    pub fn peer(&self) -> &TrustedProxyPeer {
        &self.peer
    }

    /// [`resolve_abuse_scope`] with this state's peer and key.
    pub fn resolve(
        &self,
        peer: SocketAddr,
        headers: &HeaderMap,
    ) -> Result<AbuseScope, AbuseScopeError> {
        resolve_abuse_scope(peer, &self.peer, headers, &self.hmac_key)
    }
}

impl fmt::Debug for TrustedProxyState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrustedProxyState")
            .field("peer", &self.peer)
            .field("hmac_key", &"REDACTED")
            .finish()
    }
}

/// Keyed digest of an IPv4 `/32` or IPv6 `/64` abuse-control prefix.
///
/// Debug output never includes the source address or digest bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct AbuseScope([u8; 32]);

impl AbuseScope {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for AbuseScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AbuseScope([REDACTED])")
    }
}

/// Fail-closed abuse-scope derivation. Messages never echo addresses or headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AbuseScopeError {
    #[error("socket peer is required to derive abuse scope")]
    MissingPeer,
    #[error("{0}")]
    InvalidForwarded(ForwardedParseError),
}

/// RFC 7239 `Forwarded` rejection classes from a trusted hop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ForwardedParseError {
    #[error("Forwarded header has more than one hop")]
    MultipleHops,
    #[error("Forwarded for= is obfuscated")]
    Obfuscated,
    #[error("Forwarded header is malformed")]
    Malformed,
}

/// True when `peer` is the configured trusted reverse-proxy hop.
#[must_use]
pub fn socket_peer_is_trusted(peer: SocketAddr, trusted: &TrustedProxyPeer) -> bool {
    match trusted {
        TrustedProxyPeer::Ip(ip) => peer.ip() == *ip,
        TrustedProxyPeer::Socket(addr) => peer == *addr,
    }
}

/// Derive the keyed abuse scope from the socket peer and optional `Forwarded` header.
///
/// `X-Forwarded-For` is never consulted. Invalid `Forwarded` values from a trusted
/// peer fail closed; untrusted peers ignore `Forwarded` and use the socket address.
pub fn resolve_abuse_scope(
    peer: SocketAddr,
    trusted: &TrustedProxyPeer,
    headers: &HeaderMap,
    hmac_key: &[u8; 32],
) -> Result<AbuseScope, AbuseScopeError> {
    let client_ip = if socket_peer_is_trusted(peer, trusted) {
        match parse_single_forwarded_for(headers)? {
            Some(ip) => ip,
            None => peer.ip(),
        }
    } else {
        peer.ip()
    };
    Ok(hmac_abuse_scope(client_ip, hmac_key))
}

/// Attach [`AbuseScope`] to the request when the peer and `Forwarded` header are usable.
///
/// Missing `ConnectInfo` fails closed. Invalid trusted-hop `Forwarded` values return 400
/// without echoing header contents. Router installation is
/// [`crate::http::router::with_guided_route_controls`] (guided) and
/// [`crate::http::router::with_full_route_controls`] (full composition).
pub async fn attach_abuse_scope(
    State(state): State<TrustedProxyState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(ConnectInfo(peer)) = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied()
    else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    match resolve_abuse_scope(peer, &state.peer, request.headers(), &state.hmac_key) {
        Ok(scope) => {
            request.extensions_mut().insert(scope);
            next.run(request).await
        }
        Err(AbuseScopeError::MissingPeer) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Err(AbuseScopeError::InvalidForwarded(_)) => StatusCode::BAD_REQUEST.into_response(),
    }
}

fn parse_single_forwarded_for(headers: &HeaderMap) -> Result<Option<IpAddr>, AbuseScopeError> {
    match combined_forwarded_header(headers).map_err(AbuseScopeError::InvalidForwarded)? {
        None => Ok(None),
        Some(raw) => parse_forwarded_for_ip(&raw)
            .map(Some)
            .map_err(AbuseScopeError::InvalidForwarded),
    }
}

fn combined_forwarded_header(headers: &HeaderMap) -> Result<Option<String>, ForwardedParseError> {
    let mut combined = String::new();
    let mut present = false;
    for value in headers.get_all(&FORWARDED) {
        let text = value.to_str().map_err(|_| ForwardedParseError::Malformed)?;
        if text.len() > MAX_FORWARDED_HEADER_BYTES
            || combined
                .len()
                .checked_add(text.len())
                .and_then(|len| len.checked_add(usize::from(present)))
                .is_none_or(|len| len > MAX_FORWARDED_HEADER_BYTES)
        {
            return Err(ForwardedParseError::Malformed);
        }
        if present {
            combined.push(',');
        }
        combined.push_str(text);
        present = true;
    }
    if present {
        Ok(Some(combined))
    } else {
        Ok(None)
    }
}

fn parse_forwarded_for_ip(raw: &str) -> Result<IpAddr, ForwardedParseError> {
    let elements = split_list_items(raw, ',')?;
    if elements.is_empty() {
        return Err(ForwardedParseError::Malformed);
    }
    if elements.len() > 1 {
        return Err(ForwardedParseError::MultipleHops);
    }
    let pairs = split_list_items(elements[0], ';')?;
    if pairs.is_empty() {
        return Err(ForwardedParseError::Malformed);
    }
    let mut for_value = None;
    for pair in pairs {
        let (name, value) = split_forwarded_pair(pair)?;
        if !name.eq_ignore_ascii_case("for") {
            continue;
        }
        if for_value.is_some() {
            return Err(ForwardedParseError::MultipleHops);
        }
        for_value = Some(value);
    }
    let Some(node) = for_value else {
        return Err(ForwardedParseError::Malformed);
    };
    parse_forwarded_node(node)
}

fn split_list_items(input: &str, separator: char) -> Result<Vec<&str>, ForwardedParseError> {
    let mut items = Vec::new();
    let mut start = 0_usize;
    let mut in_quote = false;
    let mut escaped = false;
    for (index, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quote => escaped = true,
            '"' => in_quote = !in_quote,
            c if c == separator && !in_quote => {
                items.push(trim_ows(&input[start..index]));
                start = index + c.len_utf8();
            }
            _ => {}
        }
    }
    if in_quote || escaped {
        return Err(ForwardedParseError::Malformed);
    }
    items.push(trim_ows(&input[start..]));
    if items.iter().any(|item| item.is_empty()) {
        return Err(ForwardedParseError::Malformed);
    }
    Ok(items)
}

fn split_forwarded_pair(pair: &str) -> Result<(&str, &str), ForwardedParseError> {
    let Some(eq) = pair.find('=') else {
        return Err(ForwardedParseError::Malformed);
    };
    let name = &pair[..eq];
    let raw_value = &pair[eq + 1..];
    if name.is_empty() || !name.bytes().all(is_tchar) {
        return Err(ForwardedParseError::Malformed);
    }
    parse_forwarded_value(raw_value).map(|value| (name, value))
}

fn parse_forwarded_value(raw: &str) -> Result<&str, ForwardedParseError> {
    if let Some(quoted) = raw.strip_prefix('"') {
        let Some(body) = quoted.strip_suffix('"') else {
            return Err(ForwardedParseError::Malformed);
        };
        // A single trusted-hop `for=` IP never requires quoted-pairs.
        if body.contains('\\') {
            return Err(ForwardedParseError::Malformed);
        }
        return Ok(body);
    }
    if raw.is_empty() || !raw.bytes().all(|byte| is_tchar(byte) || byte == b':') {
        return Err(ForwardedParseError::Malformed);
    }
    Ok(raw)
}

fn parse_forwarded_node(node: &str) -> Result<IpAddr, ForwardedParseError> {
    if node.eq_ignore_ascii_case("unknown") || node.starts_with('_') {
        return Err(ForwardedParseError::Obfuscated);
    }
    if let Some(rest) = node.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err(ForwardedParseError::Malformed);
        };
        let ip_text = &rest[..end];
        let after = &rest[end + 1..];
        if ip_text.is_empty() {
            return Err(ForwardedParseError::Malformed);
        }
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return Err(ForwardedParseError::Malformed);
            };
            parse_node_port(port)?;
        }
        let ip = ip_text
            .parse::<Ipv6Addr>()
            .map_err(|_| ForwardedParseError::Malformed)?;
        return Ok(IpAddr::V6(ip));
    }
    match node.rsplit_once(':') {
        Some((ip_text, port)) if ip_text.parse::<Ipv4Addr>().is_ok() => {
            parse_node_port(port)?;
            let ip = ip_text
                .parse::<Ipv4Addr>()
                .map_err(|_| ForwardedParseError::Malformed)?;
            Ok(IpAddr::V4(ip))
        }
        _ => {
            let ip = node
                .parse::<Ipv4Addr>()
                .map_err(|_| ForwardedParseError::Malformed)?;
            Ok(IpAddr::V4(ip))
        }
    }
}

fn parse_node_port(port: &str) -> Result<(), ForwardedParseError> {
    if port.starts_with('_') {
        return Err(ForwardedParseError::Obfuscated);
    }
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ForwardedParseError::Malformed);
    }
    port.parse::<u16>()
        .map(|_| ())
        .map_err(|_| ForwardedParseError::Malformed)
}

fn is_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn trim_ows(value: &str) -> &str {
    value.trim_matches([' ', '\t'])
}

fn hmac_abuse_scope(ip: IpAddr, hmac_key: &[u8; 32]) -> AbuseScope {
    let (family, prefix) = masked_prefix(ip);
    let mut mac = HmacSha256::new_from_slice(hmac_key)
        .expect("HMAC-SHA256 accepts a 32-byte process-local key");
    mac.update(DOMAIN_SEPARATOR);
    mac.update(&[ABUSE_SCOPE_ENCODING_VERSION, family]);
    mac.update(&prefix);
    AbuseScope(mac.finalize().into_bytes().into())
}

fn masked_prefix(ip: IpAddr) -> (u8, [u8; 16]) {
    match ip {
        IpAddr::V4(v4) => {
            let mut prefix = [0_u8; 16];
            prefix[..4].copy_from_slice(&v4.octets());
            (ABUSE_SCOPE_FAMILY_IPV4, prefix)
        }
        IpAddr::V6(v6) => {
            let mut prefix = v6.octets();
            prefix[8..].fill(0);
            (ABUSE_SCOPE_FAMILY_IPV6, prefix)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use axum::middleware;
    use axum::routing::get;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const HMAC_KEY: [u8; 32] = [0x11; 32];
    const OTHER_HMAC_KEY: [u8; 32] = [0x22; 32];
    const TRUSTED_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    const TRUSTED_PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8443);
    const UNTRUSTED_PEER: SocketAddr =
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)), 443);
    const CLIENT_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 50));
    const OTHER_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
    const SPOOFED_XFF: &str = "192.0.2.55";

    fn trusted_ip() -> TrustedProxyPeer {
        TrustedProxyPeer::Ip(TRUSTED_IP)
    }

    fn headers_with(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(
                HeaderName::from_bytes(name.as_bytes()).expect("header name"),
                value.parse().expect("header value"),
            );
        }
        headers
    }

    fn scope(
        peer: SocketAddr,
        trusted: &TrustedProxyPeer,
        headers: &HeaderMap,
    ) -> Result<AbuseScope, AbuseScopeError> {
        resolve_abuse_scope(peer, trusted, headers, &HMAC_KEY)
    }

    fn assert_no_address_leak(rendered: &str) {
        for needle in [
            "203.0.113.50",
            "198.51.100.7",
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

    #[test]
    fn trusted_peer_uses_single_forwarded_for_ip() {
        let headers = headers_with(&[("forwarded", "for=203.0.113.50")]);
        let from_header = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect("accepted");
        let expected = hmac_abuse_scope(CLIENT_V4, &HMAC_KEY);
        assert_eq!(from_header, expected);
    }

    #[test]
    fn trusted_peer_accepts_rfc7239_parameter_order_and_quoted_ipv6() {
        let headers = headers_with(&[(
            "forwarded",
            r#"proto=https;For="[2001:db8:cafe::17]:4711";by=203.0.113.43"#,
        )]);
        let actual = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect("accepted");
        let ip: IpAddr = "2001:db8:cafe::17".parse().expect("ipv6");
        assert_eq!(actual, hmac_abuse_scope(ip, &HMAC_KEY));
    }

    #[test]
    fn trusted_peer_without_forwarded_uses_socket_address() {
        let headers = HeaderMap::new();
        let actual = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect("socket fallback");
        assert_eq!(actual, hmac_abuse_scope(TRUSTED_IP, &HMAC_KEY));
    }

    #[test]
    fn x_forwarded_for_never_selects_abuse_scope() {
        let empty = HeaderMap::new();
        let only_xff = headers_with(&[("x-forwarded-for", SPOOFED_XFF)]);
        let forwarded_and_xff = headers_with(&[
            ("forwarded", "for=203.0.113.50"),
            ("x-forwarded-for", SPOOFED_XFF),
        ]);

        let trusted_empty = scope(TRUSTED_PEER, &trusted_ip(), &empty).expect("socket");
        let trusted_xff = scope(TRUSTED_PEER, &trusted_ip(), &only_xff).expect("ignore xff");
        assert_eq!(trusted_empty, trusted_xff);
        assert_eq!(trusted_empty, hmac_abuse_scope(TRUSTED_IP, &HMAC_KEY));
        assert_ne!(trusted_xff, hmac_abuse_scope(OTHER_V4, &HMAC_KEY));
        assert_ne!(
            trusted_xff,
            hmac_abuse_scope(SPOOFED_XFF.parse().expect("xff ip"), &HMAC_KEY)
        );

        let trusted_both = scope(TRUSTED_PEER, &trusted_ip(), &forwarded_and_xff).expect("for=");
        assert_eq!(trusted_both, hmac_abuse_scope(CLIENT_V4, &HMAC_KEY));

        let untrusted_xff = scope(UNTRUSTED_PEER, &trusted_ip(), &only_xff).expect("untrusted");
        assert_eq!(
            untrusted_xff,
            hmac_abuse_scope(UNTRUSTED_PEER.ip(), &HMAC_KEY)
        );
    }

    #[test]
    fn untrusted_peer_ignores_malformed_forwarded() {
        let headers = headers_with(&[("forwarded", "for=_gazonk")]);
        let actual = scope(UNTRUSTED_PEER, &trusted_ip(), &headers).expect("ignored");
        assert_eq!(actual, hmac_abuse_scope(UNTRUSTED_PEER.ip(), &HMAC_KEY));
    }

    #[test]
    fn untrusted_peer_ignores_forwarded() {
        let headers = headers_with(&[("forwarded", "for=203.0.113.50")]);
        let actual = scope(UNTRUSTED_PEER, &trusted_ip(), &headers).expect("ignored");
        assert_eq!(actual, hmac_abuse_scope(UNTRUSTED_PEER.ip(), &HMAC_KEY));
        assert_ne!(actual, hmac_abuse_scope(CLIENT_V4, &HMAC_KEY));
    }

    #[test]
    fn exact_socket_peer_mismatch_is_untrusted() {
        let trusted = TrustedProxyPeer::Socket(TRUSTED_PEER);
        let other_port = SocketAddr::new(TRUSTED_IP, 9000);
        let headers = headers_with(&[("forwarded", "for=203.0.113.50")]);
        let actual = scope(other_port, &trusted, &headers).expect("port mismatch");
        assert_eq!(actual, hmac_abuse_scope(TRUSTED_IP, &HMAC_KEY));
        assert!(socket_peer_is_trusted(TRUSTED_PEER, &trusted));
        assert!(!socket_peer_is_trusted(other_port, &trusted));
    }

    #[test]
    fn trusted_peer_rejects_multiple_obfuscated_and_malformed_forwarded() {
        let cases = [
            (
                "for=192.0.2.43, for=198.51.100.17",
                ForwardedParseError::MultipleHops,
            ),
            (
                "for=203.0.113.50,for=198.51.100.7",
                ForwardedParseError::MultipleHops,
            ),
            ("for=_gazonk", ForwardedParseError::Obfuscated),
            ("for=unknown", ForwardedParseError::Obfuscated),
            ("for=203.0.113.50:_hidden", ForwardedParseError::Obfuscated),
            ("for=", ForwardedParseError::Malformed),
            ("by=203.0.113.43", ForwardedParseError::Malformed),
            ("for=not-an-ip", ForwardedParseError::Malformed),
            ("for=[2001:db8::1]", ForwardedParseError::Malformed),
            ("for=\"[2001:db8::1\"", ForwardedParseError::Malformed),
        ];
        for (value, expected) in cases {
            let headers = headers_with(&[("forwarded", value)]);
            let err = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect_err(value);
            assert_eq!(err, AbuseScopeError::InvalidForwarded(expected), "{value}");
            assert_no_address_leak(&err.to_string());
            assert_no_address_leak(&format!("{err:?}"));
        }

        let mut headers = HeaderMap::new();
        headers.append("forwarded", "for=192.0.2.43".parse().expect("v1"));
        headers.append("forwarded", "for=198.51.100.17".parse().expect("v2"));
        let err = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect_err("two headers");
        assert_eq!(
            err,
            AbuseScopeError::InvalidForwarded(ForwardedParseError::MultipleHops)
        );
    }

    #[test]
    fn ipv4_slash32_and_ipv6_slash64_scopes() {
        let v4_a = hmac_abuse_scope("192.0.2.1".parse().expect("a"), &HMAC_KEY);
        let v4_b = hmac_abuse_scope("192.0.2.2".parse().expect("b"), &HMAC_KEY);
        assert_ne!(v4_a, v4_b);

        let v6_a: IpAddr = "2001:db8:0:1::1".parse().expect("v6a");
        let v6_b: IpAddr = "2001:db8:0:1::ffff".parse().expect("v6b");
        let v6_c: IpAddr = "2001:db8:0:2::1".parse().expect("v6c");
        assert_eq!(
            hmac_abuse_scope(v6_a, &HMAC_KEY),
            hmac_abuse_scope(v6_b, &HMAC_KEY)
        );
        assert_ne!(
            hmac_abuse_scope(v6_a, &HMAC_KEY),
            hmac_abuse_scope(v6_c, &HMAC_KEY)
        );
        assert_ne!(
            hmac_abuse_scope(v6_a, &HMAC_KEY),
            hmac_abuse_scope(v6_a, &OTHER_HMAC_KEY)
        );
    }

    #[test]
    fn debug_redacts_scope_and_hmac_key() {
        let scope = hmac_abuse_scope(CLIENT_V4, &HMAC_KEY);
        let rendered = format!("{scope:?}");
        assert_eq!(rendered, "AbuseScope([REDACTED])");
        assert_no_address_leak(&rendered);
        for byte in scope.as_bytes() {
            assert!(!rendered.contains(&format!("{byte:02x}")));
        }

        let state = TrustedProxyState::from_parts(trusted_ip(), HMAC_KEY);
        let debug = format!("{state:?}");
        assert!(debug.contains("hmac_key: \"REDACTED\""));
        assert!(!debug.contains("17, 17"));
    }

    #[test]
    fn ipv4_with_port_is_accepted_from_trusted_peer() {
        let headers = headers_with(&[("forwarded", "for=203.0.113.50:8080")]);
        let actual = scope(TRUSTED_PEER, &trusted_ip(), &headers).expect("port stripped");
        assert_eq!(actual, hmac_abuse_scope(CLIENT_V4, &HMAC_KEY));
    }

    #[tokio::test]
    async fn middleware_attaches_scope_and_rejects_bad_forwarded() {
        let state = TrustedProxyState::from_parts(trusted_ip(), HMAC_KEY);
        let app = Router::new()
            .route(
                "/",
                get(|request: Request| async move {
                    request
                        .extensions()
                        .get::<AbuseScope>()
                        .copied()
                        .expect("scope attached")
                        .as_bytes()
                        .to_vec()
                }),
            )
            .layer(middleware::from_fn_with_state(state, attach_abuse_scope));

        let mut accepted = HttpRequest::builder()
            .uri("/")
            .header("forwarded", "for=203.0.113.50")
            .header("x-forwarded-for", SPOOFED_XFF)
            .body(Body::empty())
            .expect("request");
        accepted.extensions_mut().insert(ConnectInfo(TRUSTED_PEER));
        let response = app.clone().oneshot(accepted).await.expect("oneshot");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        assert_eq!(
            bytes.as_ref(),
            hmac_abuse_scope(CLIENT_V4, &HMAC_KEY).as_bytes()
        );

        let mut rejected = HttpRequest::builder()
            .uri("/")
            .header("forwarded", "for=192.0.2.43, for=198.51.100.17")
            .body(Body::empty())
            .expect("request");
        rejected.extensions_mut().insert(ConnectInfo(TRUSTED_PEER));
        let response = app.clone().oneshot(rejected).await.expect("oneshot");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let body_text = String::from_utf8_lossy(&body);
        assert_no_address_leak(&body_text);

        let missing_peer = HttpRequest::builder()
            .uri("/")
            .body(Body::empty())
            .expect("request");
        let response = app.oneshot(missing_peer).await.expect("oneshot");
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
