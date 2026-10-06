//! Composition-layer crate for process wiring (ADR-0001, ADR-0006).
//!
//! This crate owns composition, configuration, HTTP, workers, and observability
//! namespaces. It owns no canonical business data.

pub mod composition;
pub mod config;
pub mod http;
#[cfg(feature = "k6-fixture")]
pub mod k6_fixture;
pub mod observability;
pub mod workers;
