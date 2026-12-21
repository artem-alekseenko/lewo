//! Application layer for `learning`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod confirm_sense;
pub mod delete_entry;
pub mod deletion_contribution;
pub mod export_contribution;
pub mod list_entries;
pub mod outbox;
pub mod ports;
pub mod save_entry;
