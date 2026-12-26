//! HTTP adapter composition namespace.

pub mod auth_middleware;
#[cfg(test)]
mod bearer_limit_architecture;
pub mod decode_limits;
pub mod error_envelope;
pub mod error_map;
pub mod health;
#[cfg(test)]
mod isolated_draft_built_assets;
pub mod preview_gate;
pub mod rate_limit;
pub mod router;
pub mod routes;
pub mod static_assets;
pub mod trusted_proxy;

pub use auth_middleware::{
    ExternalAuthState, MAX_AUTHORIZATION_FIELD_BYTES, authorization_exceeds_jwt_limit,
    reject_oversized_bearer, require_external_auth,
};
pub use decode_limits::{
    DEFAULT_JSON_NESTING_DEPTH, DecodeLimitKind, DecodeLimits, InspectJsonError,
    MAX_JSON_DECODE_BODY_BYTES, MAX_TYPESPEC_COLLECTION_ITEMS, MAX_TYPESPEC_STRING_CHARS,
    collection_exceeds_bound, input_limit_exceeded_response, inspect_json_bytes,
    json_content_type_is_json, reject_decode_limit_exceeded, reject_decode_limit_exceeded_with,
    string_exceeds_bound,
};
pub use error_envelope::{CorrelationIdProvider, RequestCorrelationId, RequestCorrelationIdError};
pub use error_map::{
    account_access_unavailable_error_response, authorize_active_user_error_response,
    resolve_product_user_error_response,
};
pub use health::{
    FullReadinessChecks, REASON_CONFIGURATION_UNAVAILABLE, REASON_DEPENDENCIES_NOT_CONFIGURED,
    REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE, REASON_KEY_MATERIAL_UNAVAILABLE,
    REASON_LANGUAGE_CATALOGUE_UNAVAILABLE, REASON_LANGUAGE_PROFILE_ONBOARDING_FEATURE_UNAVAILABLE,
    REASON_MIGRATION_VERSION_MISMATCH, REASON_POSTGRES_UNAVAILABLE, REASON_SHUTTING_DOWN,
    ReadinessHandle, ReadinessState, health_routes, health_routes_with_catalogue,
    health_routes_with_full_readiness, health_routes_with_guided_mvp,
};
pub use rate_limit::{
    AUTHENTICATED_MAX_KEYS, AuthenticatedQuota, GuidedRateLimitState, IDLE_EVICTION,
    PRE_AUTH_MAX_KEYS, RateLimitClock, enforce_guided_rate_limits,
};
pub use router::{
    GuidedRouteControls, router_shell, router_shell_with_static_assets, with_full_route_controls,
    with_guided_route_controls, with_route, with_routes,
};
pub use static_assets::{StaticAssetError, StaticAssetService};
pub use trusted_proxy::{
    AbuseScope, AbuseScopeError, ForwardedParseError, TrustedProxyState, attach_abuse_scope,
    resolve_abuse_scope, socket_peer_is_trusted,
};
