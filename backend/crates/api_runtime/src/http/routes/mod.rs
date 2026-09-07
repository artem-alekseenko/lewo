//! HTTP route adapters registered for `api_runtime` composition (ADR-0001).
//!
//! Language-profile handlers live in [`language_profile`]; this module exposes them
//! on the routes facade and merges them onto a base router. Screen route handlers
//! live in [`onboarding_screens`]; facade registration of those routes is T135.

use axum::Router;

use crate::http::router::with_routes;

pub mod language_profile;
pub mod onboarding_screens;

pub use language_profile::{LanguageProfileRouteState, language_profile_routes};

/// Merge language-profile GET/POST routes onto a base router.
///
/// Does not attach authentication, rate limits, body limits, or process composition.
pub fn register_language_profile_routes(base: Router, state: LanguageProfileRouteState) -> Router {
    with_routes(base, language_profile_routes(state))
}

#[cfg(test)]
mod tests {
    use super::{
        LanguageProfileRouteState, language_profile_routes, register_language_profile_routes,
    };
    use axum::Router;

    #[test]
    fn language_profile_routes_are_registered_on_the_routes_facade() {
        let _: fn(LanguageProfileRouteState) -> Router = language_profile_routes;
        let _: fn(Router, LanguageProfileRouteState) -> Router = register_language_profile_routes;
    }
}
