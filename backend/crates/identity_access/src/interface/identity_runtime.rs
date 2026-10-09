//! Module-owned construction boundary for identity resolution.
//!
//! Cross-crate composition can supply a prepared `identity_access` capability pool
//! without importing this module's private infrastructure namespace. Consent and
//! product-access gating stay inside [`ResolveProductUser`]. Policy principals are
//! written only through [`IdentityRuntime`] as the [`ProvisionPolicyPrincipal`] port
//! facade ([`IdentityRuntime::provision_policy_principal`]).

use std::sync::Arc;
use std::time::Duration;

use shared_kernel::ServerClock;
use sqlx::PgPool;
use thiserror::Error;

use crate::application::PolicyPrincipalProvisioner;
use crate::application::audit_policy::IdentityAuditPolicy;
use crate::application::authorize_active_user::AuthorizeActiveUser;
use crate::application::mapping_conflict_alert::MappingConflictAlert;
use crate::application::ports::IdentityAudit;
use crate::application::ports::MappingRuleVersion;
use crate::application::ports::TombstoneRepository;
use crate::application::ports::{
    ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError,
    ProvisionPolicyPrincipalResult,
};
use crate::application::resolve_product_user::ResolveProductUser;
use crate::infrastructure::crypto::deleted_identity_digest::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest,
    DeletedIdentityKeyRing, DigestKeyMaterial, DigestKeyPurpose,
};
use crate::infrastructure::repositories::SqlxIdentityAuditRepository;
use crate::infrastructure::repositories::SqlxIdentityResolutionUnitOfWork;
use crate::infrastructure::repositories::SqlxPolicyProvisioningTransaction;
use crate::infrastructure::repositories::SqlxTombstoneRepository;

const IDENTITY_AUDIT_ACTOR_KIND: &str = "guided_runtime";
const IDENTITY_AUDIT_RULE_VERSION: &str = "identity-audit-v1";
const IDENTITY_MAPPING_RULE_VERSION: &str = "identity-mapping-v1";
const POLICY_PROVISIONING_ACTOR_KIND: &str = "policy_principal_provisioner";
const POLICY_PROVISIONING_RULE_VERSION: &str = "identity-audit-v1";

/// Bounded construction failure. Adapter, digest, and credential details are omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityRuntimeError {
    #[error("identity runtime configuration is invalid")]
    InvalidConfiguration,
    #[error("identity runtime dependency is unavailable")]
    Unavailable,
}

/// Identity-resolution facade with private adapter construction.
#[derive(Clone)]
pub struct IdentityRuntime {
    resolve: ResolveProductUser,
    tombstone: SqlxTombstoneRepository,
    provisioner: PolicyPrincipalProvisioner,
}

impl IdentityRuntime {
    /// Construct the module facade from a prepared identity-capability pool.
    ///
    /// `deleted_identity_secret` is purpose-separated HMAC material for the
    /// non-rebinding digest family. Callers that persist tombstones against
    /// PostgreSQL time MUST supply a clock aligned with that server time.
    pub fn new(
        pool: PgPool,
        deleted_identity_secret: Vec<u8>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        non_rebinding_horizon: Duration,
    ) -> Result<Self, IdentityRuntimeError> {
        let digest = deleted_identity_digest(deleted_identity_secret, Arc::clone(&clock))?;
        let tombstone = SqlxTombstoneRepository::new(pool.clone(), digest, non_rebinding_horizon)
            .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
        let unit_of_work = Arc::new(SqlxIdentityResolutionUnitOfWork::new(
            pool.clone(),
            Arc::clone(&clock),
            tombstone.digest(),
            tombstone.coverage_validated_handle(),
        ));
        let audit: Arc<dyn IdentityAudit> = Arc::new(SqlxIdentityAuditRepository::new(
            pool.clone(),
            Arc::clone(&clock),
        ));
        let audit_policy = IdentityAuditPolicy::new(
            Arc::clone(&audit),
            IDENTITY_AUDIT_ACTOR_KIND,
            IDENTITY_AUDIT_RULE_VERSION,
        )
        .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
        let provisioning_audit_policy = IdentityAuditPolicy::new(
            audit,
            POLICY_PROVISIONING_ACTOR_KIND,
            POLICY_PROVISIONING_RULE_VERSION,
        )
        .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
        let mapping_rule_version =
            MappingRuleVersion::new(IDENTITY_MAPPING_RULE_VERSION.to_owned())
                .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
        let resolve = ResolveProductUser::new(
            unit_of_work,
            AuthorizeActiveUser::new(audit_policy.clone()),
            audit_policy.clone(),
            MappingConflictAlert::new(audit_policy),
            mapping_rule_version,
        );
        let provisioner = PolicyPrincipalProvisioner::new(
            Arc::new(SqlxPolicyProvisioningTransaction::new(
                pool,
                Arc::clone(&clock),
            )),
            clock,
            provisioning_audit_policy,
        );
        Ok(Self {
            resolve,
            tombstone,
            provisioner,
        })
    }

    /// Fail-closed deleted-identity key coverage check required before resolution.
    pub async fn validate_tombstone_coverage(&self) -> Result<(), IdentityRuntimeError> {
        self.tombstone
            .validate_active_key_coverage()
            .await
            .map_err(|_| IdentityRuntimeError::Unavailable)
    }

    /// Identity/access/consent resolution use case.
    #[must_use]
    pub fn resolve_product_user(&self) -> ResolveProductUser {
        self.resolve.clone()
    }

    /// Provider-neutral policy-principal provisioning port.
    ///
    /// Writes only through [`PolicyPrincipalProvisioner`]. Production guided HTTP
    /// must not invent access or consent; callers are the external Policy Principal
    /// Provisioning Boundary or an explicit non-production synthetic fixture.
    /// `account_policy` composes this facade as [`ProvisionPolicyPrincipal`].
    pub async fn provision_policy_principal(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        ProvisionPolicyPrincipal::provision(self, command).await
    }
}

#[async_trait::async_trait]
impl ProvisionPolicyPrincipal for IdentityRuntime {
    async fn provision(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        self.provisioner.provision(command).await
    }
}

pub(crate) fn deleted_identity_digest(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<DeletedIdentityDigest, IdentityRuntimeError> {
    let material = DigestKeyMaterial::new(
        DigestKeyPurpose::deleted_identity(),
        DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
        secret,
    )
    .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
    let active = ActiveDeletedIdentityKey::new(material)
        .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
    let key_ring = DeletedIdentityKeyRing::new(active, Vec::new())
        .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
    Ok(DeletedIdentityDigest::new(key_ring, clock))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_runtime_is_the_provision_policy_principal_facade() {
        fn assert_port<T: ProvisionPolicyPrincipal + Send + Sync>() {}
        assert_port::<IdentityRuntime>();
    }
}
