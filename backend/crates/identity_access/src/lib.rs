//! Identity and access module crate.
//!
//! Layer namespaces enforce modular-monolith dependency direction (ADR-0001).

pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod interface;

#[cfg(feature = "phase10-test-support")]
pub mod phase10_test_support;
