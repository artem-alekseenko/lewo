//! Application layer for `identity_access`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod ports;
pub mod provision_policy_principal;

pub use provision_policy_principal::PolicyPrincipalProvisioner;
