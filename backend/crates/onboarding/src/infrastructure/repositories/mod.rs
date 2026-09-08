//! SQLx repositories owned by `onboarding`.

#[expect(
    dead_code,
    reason = "registered before experiment application services consume this adapter"
)]
pub(crate) mod assignment_repository;
#[expect(
    dead_code,
    reason = "registered before experiment application services consume this adapter"
)]
pub(crate) mod experiment_config_repository;
pub(crate) mod feature_configuration_repository;
pub(crate) mod onboarding_audit_repository;
mod session_document_port_adapter;
pub(crate) mod session_document_repository;
