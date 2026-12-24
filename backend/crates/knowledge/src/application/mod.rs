//! Application layer for `knowledge`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod activate_version;
pub mod build_queue;
pub mod combine;
pub mod coverage;
pub mod data_sources;
pub mod fill_missing;
pub mod form_note;
pub mod import_frequency;
pub mod import_snapshot;
pub mod join_result;
pub mod lookup;
pub mod ports;
pub mod references;
pub mod registry;
pub mod retention;
pub mod revalidate;
pub mod selection;
pub mod wordnet_link;
