//! Infrastructure adapters for `learning`.
//!
//! Persistence adapters for schema `learning`. Must not define domain rules;
//! those belong in `domain`. Must not read `knowledge` tables (ADR 0002).

pub mod outbox_store;
pub mod unit_store;

pub use outbox_store::PgLearningOutbox;
pub use unit_store::PgUnitStore;
