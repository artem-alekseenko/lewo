//! Axum router shell for later route and middleware composition (T043).
//!
//! This module does not register business routes, authentication, rate limits, or
//! final security headers. Same-origin delivery is assumed; no wildcard CORS.

use axum::Router;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::MethodRouter;

use super::static_assets::StaticAssetService;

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

pub(crate) async fn not_found() -> impl IntoResponse {
    (StatusCode::NOT_FOUND, "not found")
}
