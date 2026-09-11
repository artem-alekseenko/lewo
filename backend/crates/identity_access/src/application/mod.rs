//! Application layer for `identity_access`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod audit_policy;
pub mod authorize_active_user;
pub mod cleanup_retention;
pub mod deletion_contribution;
pub mod export_contribution;
pub mod mapping_conflict_alert;
pub mod ports;
pub mod provision_policy_principal;
pub mod resolve_product_user;

#[cfg(feature = "phase10-test-support")]
pub use audit_policy::ForcedAuditBuildFailure;
pub use audit_policy::{
    IdentityAuditPolicy, IdentityDeletionActionOutcome, PolicyProvisioningAudit,
};
pub use authorize_active_user::{
    AuthorizeActiveUser, AuthorizeActiveUserError, LifecycleAuthorizationPlan,
};
pub use cleanup_retention::{
    CleanupRetention, CleanupRetentionCommand, CleanupRetentionError,
    DEFAULT_SECURITY_AUDIT_RETENTION_MICROS, IdentityCleanupOutcome,
};
pub use deletion_contribution::{
    DeletionCleanupOutcome, DeletionContribution, DeletionContributionCommand,
    DeletionContributionError, IdentityDeletionContribution, IdentityDeletionRepository,
    IdentityDeletionRepositoryError, ImmediateAccessDenial,
};
pub use export_contribution::{
    ExportContribution, ExportContributionCommand, ExportContributionError, ExportedAccountPolicy,
    ExportedIdentityAuditRecord, ExportedIdentityMapping, IdentityExportContribution,
    IdentityExportRepository, IdentityExportRepositoryError, IdentityMappingId,
};
pub use mapping_conflict_alert::MappingConflictAlert;
pub use provision_policy_principal::PolicyPrincipalProvisioner;
pub use resolve_product_user::{ResolveProductUser, ResolveProductUserError, ResolvedProductUser};
