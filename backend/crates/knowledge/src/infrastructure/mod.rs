//! Infrastructure adapters for `knowledge`.
//!
//! Persistence adapters for schema `knowledge`. Must not define domain rules;
//! those belong in `domain`.

pub mod coverage_store;
pub mod frequency_files;
pub mod frequency_store;
pub mod import_audit;
pub mod knowledge_repository;
pub mod l0_repository;
pub mod lookup_store;
pub mod quota_ledger;
pub mod reference_store;
pub mod retention_store;
mod revalidation_store;
pub mod wiktextract;
pub mod wiktionary_source;
