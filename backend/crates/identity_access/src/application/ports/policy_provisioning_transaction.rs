//! Atomic policy provisioning with mandatory audit persistence.
//!
//! A `Created` or `Updated` provisioning outcome and its required audit fact must commit
//! together or roll back together. An idempotent `Unchanged` replay is not a change and
//! must not emit a duplicate provisioning audit.

use async_trait::async_trait;
use thiserror::Error;

use super::identity_audit::{IdentityAuditCorrelationId, IdentityAuditLabel, IdentityAuditVersion};
use super::provision_policy_principal::{ProvisionPolicyPrincipalResult, ValidatedPolicyProvision};
use crate::application::audit_policy::PolicyProvisioningAudit;

/// Audit attributes collected before the write; `result` is filled after persistence.
#[derive(Debug, Clone)]
pub struct ProvisioningAuditPlan {
    pub template: PolicyProvisioningAudit,
    pub actor_kind: IdentityAuditLabel,
    pub rule_version: IdentityAuditVersion,
    pub correlation_id: Option<IdentityAuditCorrelationId>,
}

/// Fail-closed transactional provisioning failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PolicyProvisioningTransactionError {
    #[error("policy principal repository is unavailable")]
    RepositoryUnavailable,
    #[error("policy principal persistence conflict")]
    PersistenceConflict,
    #[error("stored policy principal state is invalid")]
    StoredStateInvalid,
    #[error("identity audit persistence is unavailable")]
    AuditUnavailable,
}

/// Atomic policy write plus optional provisioning audit in one PostgreSQL transaction.
#[async_trait]
pub trait PolicyProvisioningTransaction: Send + Sync {
    /// Persist one validated provisioning command and, when the write is `Created` or
    /// `Updated`, append the audit derived from `audit_plan` in the same commit.
    async fn provision(
        &self,
        provision: &ValidatedPolicyProvision,
        audit_plan: ProvisioningAuditPlan,
    ) -> Result<ProvisionPolicyPrincipalResult, PolicyProvisioningTransactionError>;
}
