//! Domain layer for `language_profile`.
//!
//! Framework-independent product rules and value types.
//! May depend on `std` and approved `shared_kernel` abstractions only.
//!
//! Must not import Axum, SQLx, Serde wire-model derives, Firebase, OpenTelemetry,
//! HTTP, database, runtime configuration, or other modules' infrastructure/interface.

pub mod catalogue;
pub mod language_set;
