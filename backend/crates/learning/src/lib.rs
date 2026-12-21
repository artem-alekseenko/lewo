//! Learning module crate (ADR 0002).
//!
//! Owns user learning state in schema `learning`; references knowledge only by
//! opaque identifiers obtained through the `knowledge` interface.
//! Layer namespaces enforce modular-monolith dependency direction (ADR-0001).

pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod interface;
