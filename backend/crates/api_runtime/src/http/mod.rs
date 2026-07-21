//! HTTP adapter composition namespace.

pub mod health;
pub mod router;
pub mod static_assets;

pub use health::{
    REASON_DEPENDENCIES_NOT_CONFIGURED, ReadinessHandle, ReadinessState, health_routes,
};
pub use router::{router_shell, router_shell_with_static_assets, with_route, with_routes};
pub use static_assets::{StaticAssetError, StaticAssetService};
