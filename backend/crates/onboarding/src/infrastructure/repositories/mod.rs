//! SQLx repositories owned by `onboarding`.

mod analysis_snapshot_read_adapter;
pub(crate) mod analysis_snapshot_repository;
pub(crate) mod assignment_repository;
mod completion_projection_adapter;
pub(crate) mod completion_repository;
pub(crate) mod deletion_repository;
pub(crate) mod event_ingestion_adapter;
pub(crate) mod event_repository;
pub(crate) mod experiment_config_repository;
mod experiment_config_stop_adapter;
pub(crate) mod export_repository;
pub(crate) mod exposure_repository;
pub(crate) mod feature_configuration_repository;
pub(crate) mod onboarding_audit_repository;
pub(crate) mod product_fact_repository;
pub(crate) mod retention_repository;
mod session_document_port_adapter;
pub(crate) mod session_document_repository;

#[expect(
    unused_imports,
    reason = "registered before cleanup services construct this adapter"
)]
pub use retention_repository::SqlxOnboardingRetentionRepository;
