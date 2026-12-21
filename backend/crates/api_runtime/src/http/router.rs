//! Axum router shell plus protected-route security layer registration (T043, T140, T248).
//!
//! [`router_shell`] remains a bare composition shell: it does not register business
//! routes, authentication, CORS, or security headers. GCRA rate limiters, JSON decode
//! limits, and trusted-proxy abuse-scope middleware are installed by
//! [`with_guided_route_controls`] for guided composition and by
//! [`with_full_route_controls`] for the extended four-route set used by full
//! composition (ADR-0001). Same-origin delivery is assumed; no wildcard CORS.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::MethodRouter;

use super::decode_limits::{DecodeLimits, reject_decode_limit_exceeded_with};
use super::error_envelope::CorrelationIdProvider;
use super::rate_limit::{GuidedRateLimitState, enforce_guided_rate_limits};
use super::routes::vocabulary::{
    VocabularyRouteState, vocabulary_not_mounted_routes, vocabulary_routes,
};
use super::static_assets::StaticAssetService;
use super::trusted_proxy::{TrustedProxyState, attach_abuse_scope};

/// Trusted-proxy, GCRA, and decode-limit layers for protected HTTP routes.
///
/// Guided composition (T140/T141) and full composition (T248/T277) share this
/// control set. The GCRA matcher covers the four protected routes; guided
/// composition simply does not register the events route.
#[derive(Clone)]
pub struct GuidedRouteControls {
    pub trusted_proxy: TrustedProxyState,
    pub rate_limits: GuidedRateLimitState,
    pub decode_limits: DecodeLimits,
}

/// Empty router shell with deterministic not-found behavior.
pub fn router_shell() -> Router {
    Router::new().fallback(not_found)
}

/// Merge additional routes into a base shell.
///
/// `routes` must not install its own fallback (Axum allows only one).
pub fn with_routes(base: Router, routes: Router) -> Router {
    base.merge(routes)
}

/// Attach a single path handler to a base shell.
pub fn with_route(base: Router, path: &str, method_router: MethodRouter<()>) -> Router {
    base.route(path, method_router)
}

/// Build a shell whose fallback is the static asset service (SPA + files).
///
/// Replaces the default not-found fallback; use when Vue assets are the catch-all.
pub fn router_shell_with_static_assets(service: StaticAssetService) -> Router {
    Router::new().fallback(move |req| {
        let service = service.clone();
        async move { service.handle_request(req).await }
    })
}

/// Register trusted-proxy, GCRA, and decode-limit middleware for guided composition.
///
/// Request order: trusted proxy → pre-auth/authenticated GCRA → JSON decode limits.
/// Authenticated quotas apply when [`shared_kernel::ProductUserId`] is already in
/// request extensions (identity middleware/composition). Shares the four-route
/// matcher with [`with_full_route_controls`]; guided composition does not attach
/// event handlers.
pub fn with_guided_route_controls(router: Router, controls: GuidedRouteControls) -> Router {
    with_protected_route_limit_layers(router, controls)
}

/// Register the extended four-route rate-limit and input-limit middleware set
/// used by full composition (T248, FR-SEC-002/003, ADR-0001).
///
/// Covers `GET /api/v1/language-profile`, `POST /api/v1/language-profile/mutations`,
/// `POST /api/v1/onboarding/screen-documents:resolve`, and
/// `POST /api/v1/onboarding/events`. Request order matches
/// [`with_guided_route_controls`]. T277 wires this into `application.rs` without
/// duplicating the layer stack.
pub fn with_full_route_controls(router: Router, controls: GuidedRouteControls) -> Router {
    with_protected_route_limit_layers(router, controls)
}

fn with_protected_route_limit_layers(router: Router, controls: GuidedRouteControls) -> Router {
    router
        .layer(middleware::from_fn_with_state(
            controls.decode_limits,
            |State(limits), request, next| async move {
                reject_decode_limit_exceeded_with(limits, request, next).await
            },
        ))
        .layer(middleware::from_fn_with_state(
            controls.rate_limits,
            enforce_guided_rate_limits,
        ))
        .layer(middleware::from_fn_with_state(
            controls.trusted_proxy,
            attach_abuse_scope,
        ))
}

/// Merge the vocabulary routes only when `LEWO_VOCABULARY_ENABLED` is set
/// ([`crate::config::settings::RuntimeSettings::vocabulary_enabled`], research R9).
///
/// Composition wires `state` only when the flag is on; `None` mounts nothing, and
/// [`with_vocabulary_not_found`] then answers every vocabulary path with `not_found`.
pub fn with_vocabulary_routes(base: Router, state: Option<VocabularyRouteState>) -> Router {
    match state {
        Some(state) => with_routes(base, vocabulary_routes(state)),
        None => base,
    }
}

/// `404 not_found` envelope for `/api/v1/vocabulary/*` paths that no mounted route
/// serves, for every method. Merge it outside the protected stack so the answer does
/// not depend on authentication.
pub fn with_vocabulary_not_found(
    base: Router,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
) -> Router {
    with_routes(base, vocabulary_not_mounted_routes(correlation_ids))
}

pub(crate) async fn not_found() -> impl IntoResponse {
    (StatusCode::NOT_FOUND, "not found")
}

#[cfg(test)]
mod tests {
    use super::{GuidedRouteControls, with_full_route_controls};
    use crate::config::settings::{RateLimitSettings, TrustedProxyPeer};
    use crate::http::decode_limits::DecodeLimits;
    use crate::http::rate_limit::GuidedRateLimitState;
    use crate::http::trusted_proxy::TrustedProxyState;
    use axum::Router;
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::header;
    use axum::http::{Request as HttpRequest, StatusCode};
    use axum::routing::{get, post};
    use http_body_util::BodyExt;
    use shared_kernel::ProductUserId;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use tower::ServiceExt;

    const HMAC_KEY: [u8; 32] = [0x44; 32];
    const TRUSTED_PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8443);
    const OWNER: ProductUserId = ProductUserId::from_bytes([0x55; 16]);
    const LANGUAGE_PROFILE_PATH: &str = "/api/v1/language-profile";
    const LANGUAGE_PROFILE_MUTATIONS_PATH: &str = "/api/v1/language-profile/mutations";
    const SCREEN_RESOLVE_PATH: &str = "/api/v1/onboarding/screen-documents:resolve";
    const ONBOARDING_EVENTS_PATH: &str = "/api/v1/onboarding/events";

    fn tiny_settings(pre_auth: u32, events: u32) -> RateLimitSettings {
        RateLimitSettings {
            authenticated_reads_per_minute: 60,
            authenticated_mutations_per_minute: 10,
            authenticated_events_per_minute: events,
            pre_authenticated_requests_per_minute: pre_auth,
        }
    }

    fn full_app(state: GuidedRateLimitState) -> Router {
        let controls = GuidedRouteControls {
            trusted_proxy: TrustedProxyState::from_parts(
                TrustedProxyPeer::Ip(TRUSTED_PEER.ip()),
                HMAC_KEY,
            ),
            rate_limits: state,
            decode_limits: DecodeLimits::approved(),
        };
        with_full_route_controls(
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

    async fn send(
        app: Router,
        mut request: HttpRequest<Body>,
        owner: Option<ProductUserId>,
    ) -> (StatusCode, String) {
        request.extensions_mut().insert(ConnectInfo(TRUSTED_PEER));
        if let Some(owner) = owner {
            request.extensions_mut().insert(owner);
        }
        let response = app.oneshot(request).await.expect("oneshot");
        let status = response.status();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, String::from_utf8(body.to_vec()).expect("utf8"))
    }

    #[test]
    fn full_composition_registration_is_a_distinct_public_entry_point() {
        let _: fn(Router, GuidedRouteControls) -> Router = with_full_route_controls;
        let _: fn(Router, GuidedRouteControls) -> Router = super::with_guided_route_controls;
    }

    #[tokio::test]
    async fn full_route_controls_abuse_caps_all_four_protected_routes() {
        let routes = [
            ("GET", LANGUAGE_PROFILE_PATH),
            ("POST", LANGUAGE_PROFILE_MUTATIONS_PATH),
            ("POST", SCREEN_RESOLVE_PATH),
            ("POST", ONBOARDING_EVENTS_PATH),
        ];
        for (method, path) in routes {
            let app = full_app(GuidedRateLimitState::from_settings(&tiny_settings(1, 1)));
            let accepted = HttpRequest::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .expect("request");
            let (status, _) = send(app.clone(), accepted, None).await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{method} {path}");

            let denied = HttpRequest::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .expect("request");
            let (status, body) = send(app.clone(), denied, None).await;
            assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{method} {path}");
            assert!(body.contains("\"code\":\"rate_limit_exceeded\""));

            let live = HttpRequest::builder()
                .uri("/live")
                .body(Body::empty())
                .expect("request");
            let (status, _) = send(app, live, None).await;
            assert_eq!(status, StatusCode::OK, "live after {method} {path}");
        }
    }

    #[tokio::test]
    async fn full_route_controls_apply_authenticated_event_quota() {
        let app = full_app(GuidedRateLimitState::from_settings(&tiny_settings(120, 1)));
        let accepted = HttpRequest::builder()
            .method("POST")
            .uri(ONBOARDING_EVENTS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _) = send(app.clone(), accepted, Some(OWNER)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let denied = HttpRequest::builder()
            .method("POST")
            .uri(ONBOARDING_EVENTS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, body) = send(app.clone(), denied, Some(OWNER)).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("\"code\":\"rate_limit_exceeded\""));

        let mutation = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _) = send(app.clone(), mutation, Some(OWNER)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let resolve = HttpRequest::builder()
            .method("POST")
            .uri(SCREEN_RESOLVE_PATH)
            .body(Body::empty())
            .expect("request");
        let (status, _) = send(app, resolve, Some(OWNER)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn full_route_controls_reject_oversized_json_collections() {
        let app = full_app(GuidedRateLimitState::from_settings(&tiny_settings(120, 60)));
        let mutation = HttpRequest::builder()
            .method("POST")
            .uri(LANGUAGE_PROFILE_MUTATIONS_PATH)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(format!(
                "[{}]",
                std::iter::repeat_n("0", 513).collect::<Vec<_>>().join(",")
            )))
            .expect("request");
        let (status, body) = send(app, mutation, Some(OWNER)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
    }
}
