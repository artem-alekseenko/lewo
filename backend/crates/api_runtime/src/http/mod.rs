//! HTTP adapter composition namespace.

pub mod auth_middleware;
pub mod error_envelope;
pub mod health;
pub mod router;
pub mod static_assets;

pub use auth_middleware::{
    ExternalAuthState, MAX_AUTHORIZATION_FIELD_BYTES, require_external_auth,
};
pub use error_envelope::{CorrelationIdProvider, RequestCorrelationId, RequestCorrelationIdError};
pub use health::{
    REASON_DEPENDENCIES_NOT_CONFIGURED, REASON_LANGUAGE_CATALOGUE_UNAVAILABLE, ReadinessHandle,
    ReadinessState, health_routes, health_routes_with_catalogue,
};
pub use router::{router_shell, router_shell_with_static_assets, with_route, with_routes};
pub use static_assets::{StaticAssetError, StaticAssetService};
