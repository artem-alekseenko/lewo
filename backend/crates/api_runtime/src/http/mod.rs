//! HTTP adapter composition namespace.

pub mod auth_middleware;
pub mod error_envelope;
pub mod error_map;
pub mod health;
pub mod router;
pub mod routes;
pub mod static_assets;

pub use auth_middleware::{
    ExternalAuthState, MAX_AUTHORIZATION_FIELD_BYTES, authorization_exceeds_jwt_limit,
    reject_oversized_bearer, require_external_auth,
};
pub use error_envelope::{CorrelationIdProvider, RequestCorrelationId, RequestCorrelationIdError};
pub use error_map::{
    account_access_unavailable_error_response, authorize_active_user_error_response,
    resolve_product_user_error_response,
};
pub use health::{
    REASON_DEPENDENCIES_NOT_CONFIGURED, REASON_LANGUAGE_CATALOGUE_UNAVAILABLE, ReadinessHandle,
    ReadinessState, health_routes, health_routes_with_catalogue,
};
pub use router::{router_shell, router_shell_with_static_assets, with_route, with_routes};
pub use static_assets::{StaticAssetError, StaticAssetService};
