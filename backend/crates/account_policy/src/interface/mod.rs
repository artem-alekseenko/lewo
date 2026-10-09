//! Module-owned construction boundary for account policy.
//!
//! Cross-crate composition can supply a prepared `account_policy` capability pool
//! and the public identity_access [`ProvisionPolicyPrincipal`] port without importing
//! this module's private infrastructure namespace. Secrets and SQL remain private.
//! Policy principals are written only through that provision port (FR-008, ADR-0001).

use crate::application::{
    Mutation, PolicyError, PolicyState, SynchronizePolicy,
    rights::{CleanupRetention, CleanupRetentionError, PolicyDataRights},
};
use crate::infrastructure::{digest::PrincipalDigest, repository::Repository};
use identity_access::application::ports::{ProvisionPolicyPrincipal, VerifiedExternalPrincipal};
use shared_kernel::ServerClock;
use sqlx::PgPool;
use std::fmt;
use std::sync::Arc;

/// Account-policy facade with private adapter and digest construction.
#[derive(Clone)]
pub struct AccountPolicyRuntime {
    digest: PrincipalDigest,
    sync: Arc<SynchronizePolicy>,
}

impl fmt::Debug for AccountPolicyRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountPolicyRuntime")
            .field("digest", &self.digest)
            .field("sync", &"SynchronizePolicy(REDACTED)")
            .finish()
    }
}

impl AccountPolicyRuntime {
    /// Construct the module facade from a prepared account-policy capability pool.
    ///
    /// `secret` is purpose-separated HMAC material derived from protected
    /// operation-digest key material. `provisioner` MUST be the public
    /// identity_access provisioning port; this module never writes identity
    /// tables directly.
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

    /// Synchronize durable policy for a verified principal through owned schema and
    /// the injected provision port. Raw issuer/subject never leave the digest encoder.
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

/// Construct owner export/deletion for authorized platform data-rights orchestration.
#[must_use]
pub fn data_rights(pool: PgPool) -> PolicyDataRights {
    PolicyDataRights::new(Arc::new(Repository(pool)))
}

/// Construct time-based security-audit cleanup. Evidence is never expired here.
pub fn cleanup_retention(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    security_audit_retention_micros: i64,
) -> Result<CleanupRetention, CleanupRetentionError> {
    CleanupRetention::new(
        Arc::new(Repository(pool)),
        clock,
        security_audit_retention_micros,
    )
}

pub async fn administer(
    pool: &PgPool,
    secret: Vec<u8>,
    operator: &str,
    command: crate::application::admin::AdminCommand,
) -> Result<serde_json::Value, PolicyError> {
    crate::infrastructure::admin::execute(pool, secret, operator, command).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use identity_access::application::ports::{
        ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError,
        ProvisionPolicyPrincipalResult,
    };
    use sqlx::postgres::PgPoolOptions;

    const SECRET: [u8; 32] = [0x5a; 32];

    struct ClosedProvisioner;

    #[async_trait]
    impl ProvisionPolicyPrincipal for ClosedProvisioner {
        async fn provision(
            &self,
            _command: ProvisionPolicyPrincipalCommand,
        ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable)
        }
    }

    fn lazy_pool() -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy("postgres://account-policy-runtime-test")
            .expect("lazy pool")
    }

    #[tokio::test]
    async fn runtime_constructs_from_owned_pool_and_public_provision_port() {
        let runtime =
            AccountPolicyRuntime::new(lazy_pool(), SECRET.to_vec(), Arc::new(ClosedProvisioner))
                .expect("runtime");
        let rendered = format!("{runtime:?}");
        assert!(rendered.contains("AccountPolicyRuntime"));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.to_ascii_lowercase().contains("5a5a5a"));
        assert!(!rendered.contains(&hex::encode(SECRET)));
    }

    #[tokio::test]
    async fn runtime_rejects_invalid_digest_secret_without_echoing_bytes() {
        let secret = b"too-short-secret".to_vec();
        let error =
            AccountPolicyRuntime::new(lazy_pool(), secret.clone(), Arc::new(ClosedProvisioner))
                .expect_err("short secret");
        assert!(matches!(error, PolicyError::Unavailable));
        let rendered = format!("{error:?} {error}");
        let secret_text = std::str::from_utf8(&secret).expect("ascii secret");
        assert!(!rendered.contains(secret_text));
    }

    struct FixedClock;

    impl ServerClock for FixedClock {
        fn now(&self) -> shared_kernel::ServerInstant {
            shared_kernel::ServerInstant::from_unix_micros(1)
        }
    }

    #[tokio::test]
    async fn rights_constructors_redact_store_identity_and_reject_invalid_horizon() {
        let rights = data_rights(lazy_pool());
        let cleanup = cleanup_retention(
            lazy_pool(),
            Arc::new(FixedClock),
            crate::application::rights::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup");
        let rendered = format!("{rights:?} {cleanup:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("fixture-secret"));
        assert_eq!(
            cleanup_retention(lazy_pool(), Arc::new(FixedClock), 0).err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
    }
}
