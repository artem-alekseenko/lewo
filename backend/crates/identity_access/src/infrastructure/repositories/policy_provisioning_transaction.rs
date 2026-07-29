//! SQLx adapter for atomic policy provisioning with mandatory audit persistence.

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ServerClock;
use sqlx::PgPool;

use crate::application::audit_policy::build_provisioning_audit_record;
use crate::application::ports::policy_provisioning_transaction::{
    PolicyProvisioningTransaction, PolicyProvisioningTransactionError, ProvisioningAuditPlan,
};
use crate::application::ports::policy_repository::{
    PolicyRepositoryError, PolicyRepositoryWriteResult,
};
use crate::application::ports::provision_policy_principal::{
    ProvisionPolicyPrincipalResult, ValidatedPolicyProvision,
};

use super::identity_audit_repository::append_audit_in_connection;
use super::policy_repository::provision_within_transaction;

#[cfg(feature = "phase10-test-support")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "phase10-test-support")]
use tokio::sync::Notify;

/// Deterministic coordination hooks for provisioning/integration lock races.
///
/// Available only with `phase10-test-support`. Production builds never expose these seams.
#[cfg(feature = "phase10-test-support")]
#[derive(Default, Clone)]
pub struct PolicyProvisioningTestHooks {
    /// Signaled after the provisioning transaction begins.
    pub transaction_started: Arc<Notify>,
    /// Signaled immediately before the conflicting `FOR UPDATE` row-lock attempt.
    pub reached_policy_lock_attempt: Arc<Notify>,
    /// Signaled after the policy principal row lock has been acquired.
    pub policy_lock_acquired: Arc<Notify>,
    /// Set to `true` only after the policy row lock has been acquired.
    pub policy_lock_held: Arc<AtomicBool>,
}

/// PostgreSQL transactional policy provisioning adapter.
#[derive(Clone)]
pub struct SqlxPolicyProvisioningTransaction {
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    #[cfg(feature = "phase10-test-support")]
    test_hooks: Option<PolicyProvisioningTestHooks>,
}

impl SqlxPolicyProvisioningTransaction {
    #[must_use]
    pub fn new(pool: PgPool, clock: Arc<dyn ServerClock + Send + Sync>) -> Self {
        Self {
            pool,
            clock,
            #[cfg(feature = "phase10-test-support")]
            test_hooks: None,
        }
    }

    #[cfg(feature = "phase10-test-support")]
    #[must_use]
    pub fn with_test_hooks(mut self, test_hooks: PolicyProvisioningTestHooks) -> Self {
        self.test_hooks = Some(test_hooks);
        self
    }
}

#[async_trait]
impl PolicyProvisioningTransaction for SqlxPolicyProvisioningTransaction {
    async fn provision(
        &self,
        provision: &ValidatedPolicyProvision,
        audit_plan: ProvisioningAuditPlan,
    ) -> Result<ProvisionPolicyPrincipalResult, PolicyProvisioningTransactionError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| PolicyProvisioningTransactionError::RepositoryUnavailable)?;

        #[cfg(feature = "phase10-test-support")]
        if let Some(hooks) = &self.test_hooks {
            hooks.policy_lock_held.store(false, Ordering::SeqCst);
            hooks.transaction_started.notify_one();
        }

        #[cfg(feature = "phase10-test-support")]
        let write_result = provision_within_transaction(
            &mut transaction,
            provision,
            self.test_hooks.as_ref().map(|hooks| {
                super::policy_repository::PolicyRowLockCoordination {
                    before_attempt: hooks.reached_policy_lock_attempt.clone(),
                    after_acquired: hooks.policy_lock_acquired.clone(),
                    held: hooks.policy_lock_held.clone(),
                }
            }),
        )
        .await?;

        #[cfg(not(feature = "phase10-test-support"))]
        let write_result = provision_within_transaction(&mut transaction, provision).await?;

        match write_result {
            PolicyRepositoryWriteResult::Created | PolicyRepositoryWriteResult::Updated => {
                let mut template = audit_plan.template;
                template.result = map_provision_result(write_result);
                if let Some(record) = build_provisioning_audit_record(
                    &template,
                    audit_plan.actor_kind,
                    audit_plan.rule_version,
                    audit_plan.correlation_id,
                )
                .map_err(map_audit_build_error)?
                {
                    append_audit_in_connection(&mut transaction, &*self.clock, record)
                        .await
                        .map_err(map_audit_error)?;
                }
            }
            PolicyRepositoryWriteResult::Unchanged => {}
        }

        transaction
            .commit()
            .await
            .map_err(|_| PolicyProvisioningTransactionError::RepositoryUnavailable)?;

        Ok(map_provision_result(write_result))
    }
}

fn map_provision_result(result: PolicyRepositoryWriteResult) -> ProvisionPolicyPrincipalResult {
    match result {
        PolicyRepositoryWriteResult::Created => ProvisionPolicyPrincipalResult::Created,
        PolicyRepositoryWriteResult::Updated => ProvisionPolicyPrincipalResult::Updated,
        PolicyRepositoryWriteResult::Unchanged => ProvisionPolicyPrincipalResult::Unchanged,
    }
}

fn map_audit_error(
    error: crate::application::ports::identity_audit::IdentityAuditError,
) -> PolicyProvisioningTransactionError {
    match error {
        crate::application::ports::identity_audit::IdentityAuditError::InvalidRecord => {
            PolicyProvisioningTransactionError::StoredStateInvalid
        }
        crate::application::ports::identity_audit::IdentityAuditError::Unavailable => {
            PolicyProvisioningTransactionError::AuditUnavailable
        }
    }
}

fn map_audit_build_error(
    error: crate::application::ports::identity_audit::IdentityAuditError,
) -> PolicyProvisioningTransactionError {
    map_audit_error(error)
}

impl From<PolicyRepositoryError> for PolicyProvisioningTransactionError {
    fn from(error: PolicyRepositoryError) -> Self {
        match error {
            PolicyRepositoryError::Unavailable => Self::RepositoryUnavailable,
            PolicyRepositoryError::Conflict => Self::PersistenceConflict,
            PolicyRepositoryError::CorruptStoredState => Self::StoredStateInvalid,
        }
    }
}
