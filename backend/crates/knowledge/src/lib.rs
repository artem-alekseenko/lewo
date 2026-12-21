//! Knowledge module crate (ADR 0002).
//!
//! Owns shared lexical knowledge and provenance in schema `knowledge`.
//! Layer namespaces enforce modular-monolith dependency direction (ADR-0001).

pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod interface;
