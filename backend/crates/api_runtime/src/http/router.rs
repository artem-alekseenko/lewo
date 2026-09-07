//! Axum router shell plus guided-route security layer registration (T043, T140).
//!
//! [`router_shell`] remains a bare composition shell: it does not register business
//! routes, authentication, CORS, or security headers. Guided GCRA rate limiters,
//! JSON decode limits, and trusted-proxy abuse-scope middleware are installed by
//! [`with_guided_route_controls`]. Same-origin delivery is assumed; no wildcard CORS.

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::MethodRouter;

use super::decode_limits::{DecodeLimits, reject_decode_limit_exceeded_with};
use super::rate_limit::{GuidedRateLimitState, enforce_guided_rate_limits};
use super::static_assets::StaticAssetService;
use super::trusted_proxy::{TrustedProxyState, attach_abuse_scope};

/// Trusted-proxy, GCRA, and decode-limit layers for guided profile/screen routes.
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

/// Register trusted-proxy, guided GCRA, and decode-limit middleware on a router.
///
/// Request order: trusted proxy → pre-auth/authenticated GCRA → JSON decode limits.
/// Authenticated quotas apply when [`shared_kernel::ProductUserId`] is already in
/// request extensions (identity middleware/composition). Event-route registration
/// remains a later task.
pub fn with_guided_route_controls(router: Router, controls: GuidedRouteControls) -> Router {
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

pub(crate) async fn not_found() -> impl IntoResponse {
    (StatusCode::NOT_FOUND, "not found")
}
