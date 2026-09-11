//! SQLx repositories owned by `language_profile`.

mod authorize_profile_operation_adapter;
pub(crate) mod catalogue_repository;
mod compact_operations_adapter;
pub(crate) mod deletion_repository;
pub(crate) mod export_repository;
pub(crate) mod mutate_language_profile_adapter;
pub(crate) mod operation_repository;
pub(crate) mod outbox_repository;
pub(crate) mod profile_audit_repository;
pub(crate) mod profile_outbox_adapter;
pub(crate) mod profile_repository;
pub(crate) mod read_language_profile_adapter;
pub(crate) mod retention_repository;

#[expect(
    unused_imports,
    reason = "registered before cleanup services construct this adapter"
)]
pub use retention_repository::SqlxLanguageProfileRetentionRepository;
