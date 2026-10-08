//! Public module construction boundary. Secrets and SQL remain private.
use crate::application::{Mutation, PolicyError, PolicyState, SynchronizePolicy};
use crate::infrastructure::{digest::PrincipalDigest, repository::Repository};
use identity_access::application::ports::{ProvisionPolicyPrincipal, VerifiedExternalPrincipal};
use sqlx::PgPool;
use std::sync::Arc;

pub async fn administer(
    pool: &PgPool,
    secret: Vec<u8>,
    operator: &str,
    command: crate::application::admin::AdminCommand,
) -> Result<serde_json::Value, PolicyError> {
    crate::infrastructure::admin::execute(pool, secret, operator, command).await
}

#[derive(Clone)]
pub struct AccountPolicyRuntime {
    digest: PrincipalDigest,
    sync: Arc<SynchronizePolicy>,
}

/// Construct the module contribution for authorized platform data-rights orchestration.
pub fn data_rights(pool: PgPool) -> Arc<dyn crate::application::rights::PolicyDataRights> {
    Arc::new(Repository(pool))
}
impl AccountPolicyRuntime {
    pub fn new(
        pool: PgPool,
        secret: Vec<u8>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
    ) -> Result<Self, PolicyError> {
        Ok(Self {
            digest: PrincipalDigest::new(secret)?,
            sync: Arc::new(SynchronizePolicy::new(
                Arc::new(Repository(pool)),
                provisioner,
            )),
        })
    }
    pub async fn synchronize(
        &self,
        principal: &VerifiedExternalPrincipal,
        mutation: Option<(&str, Mutation)>,
    ) -> Result<PolicyState, PolicyError> {
        let identity = principal.external_identity();
        let key = self
            .digest
            .key(identity.issuer().as_str(), identity.subject().as_str())?;
        self.sync.execute(&key, principal, mutation).await
    }
}
