//! Application ports for `identity_access`.
//!
//! Provider-neutral ports are defined here; infrastructure types never enter their
//! signatures.

pub mod external_token_verifier;
pub mod identity_audit;
pub mod identity_resolution_unit_of_work;
pub mod mapping_repository;
pub mod policy_provisioning_transaction;
pub mod policy_repository;
pub mod provision_policy_principal;
pub mod retention_repository;
pub mod tombstone_repository;

#[cfg(feature = "firebase-test-support")]
pub use external_token_verifier::SyntheticExternalIdentityError;
pub use external_token_verifier::{
    ExternalIdentity, ExternalIssuer, ExternalSubject, ExternalTokenVerificationError,
    ExternalTokenVerifier, MAX_EXTERNAL_ISSUER_CHARS, MAX_EXTERNAL_SUBJECT_CHARS,
    MAX_SECRET_BEARER_TOKEN_BYTES, SecretBearerToken, SecretBearerTokenError,
    VerifiedExternalPrincipal, VerifiedTrustedClaims,
};
pub use identity_audit::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended, IdentityAuditCorrelationId,
    IdentityAuditDetail, IdentityAuditDetailValue, IdentityAuditError, IdentityAuditLabel,
    IdentityAuditVersion,
};
pub use identity_resolution_unit_of_work::{
    IdentityResolutionApplicationError, IdentityResolutionExecutionContext,
    IdentityResolutionTransaction, IdentityResolutionUnitOfWork, LockedPolicyView,
    MappingConflictRecordBuilder, MappingResolutionState, MappingWriteResult,
    TombstoneDecisionInput,
};
pub use mapping_repository::{
    MappingCreateOutcome, MappingRepository, MappingRepositoryError, MappingRepositoryFailure,
    MappingResolution, MappingRuleVersion, classify_create_error, classify_find_error,
};
pub use policy_provisioning_transaction::{
    PolicyProvisioningTransaction, PolicyProvisioningTransactionError, ProvisioningAuditPlan,
};
pub use policy_repository::{
    PolicyPrincipalId, PolicyPrincipalSnapshot, PolicyRepository, PolicyRepositoryError,
    PolicyRepositoryWriteResult,
};
pub use provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, PolicyLifecycle, PolicyLifecycleTransition,
    ProductAccessDecision, ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult, RequiredConsentDecision,
    ValidatedPolicyProvision,
};
pub use retention_repository::{
    IdentityRetentionRepository, IdentityRetentionRepositoryError, RetentionBatchOutcome,
};
pub use tombstone_repository::{
    TombstoneLookupResult, TombstoneRepository, TombstoneRepositoryError, TombstoneWriteResult,
};
