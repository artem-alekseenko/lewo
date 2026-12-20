//! Infrastructure adapters for `knowledge`.
//!
//! Persistence adapters for schema `knowledge`. Must not define domain rules;
//! those belong in `domain`.

pub mod quota_ledger;
pub mod wiktextract;
