//! Language-profile GET/POST and guided ScreenDocument resolve adapters registered
//! for `api_runtime` composition (ADR-0001).
//!
//! Language-profile handlers live in [`language_profile`]; this module exposes them
//! on the routes facade and merges them onto a base router. Screen route handlers
//! live in [`onboarding_screens`]; this module exposes them on the same facade
//! and merges them onto a base router. Event route handlers live in
//! [`onboarding_events`]; facade registration remains T164. Route modules enforce
//! JWT size and ScreenDocument/mutation byte bounds. Authentication verification,
//! rate limits, and process composition remain outside this registration.

use axum::Router;

use crate::http::router::with_routes;

pub mod language_profile;
pub mod onboarding_events;
pub mod onboarding_screens;

pub use language_profile::{LanguageProfileRouteState, language_profile_routes};
pub use onboarding_screens::{OnboardingScreenRouteState, onboarding_screen_routes};

/// Merge language-profile GET/POST routes onto a base router.
///
/// Does not attach authentication verification, rate limits, or process composition.
/// JWT size and mutation body limits are installed by [`language_profile_routes`].
pub fn register_language_profile_routes(base: Router, state: LanguageProfileRouteState) -> Router {
    with_routes(base, language_profile_routes(state))
}

/// Merge guided ScreenDocument resolve routes onto a base router.
///
/// Does not attach authentication verification, rate limits, or process composition.
/// JWT size and ScreenDocument response limits are installed by [`onboarding_screen_routes`].
pub fn register_onboarding_screen_routes(
    base: Router,
    state: OnboardingScreenRouteState,
) -> Router {
    with_routes(base, onboarding_screen_routes(state))
}

#[cfg(test)]
mod tests {
    use super::{
        LanguageProfileRouteState, OnboardingScreenRouteState, language_profile_routes,
        onboarding_screen_routes, register_language_profile_routes,
        register_onboarding_screen_routes,
    };
    use axum::Router;

    #[test]
    fn language_profile_routes_are_registered_on_the_routes_facade() {
        let _: fn(LanguageProfileRouteState) -> Router = language_profile_routes;
        let _: fn(Router, LanguageProfileRouteState) -> Router = register_language_profile_routes;
    }

    #[test]
    fn onboarding_screen_routes_are_registered_on_the_routes_facade() {
        let _: fn(OnboardingScreenRouteState) -> Router = onboarding_screen_routes;
        let _: fn(Router, OnboardingScreenRouteState) -> Router = register_onboarding_screen_routes;
    }
}
