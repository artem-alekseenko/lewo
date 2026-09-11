//! Module-owned construction of identity deletion without exposing SQL adapters.

use std::sync::Arc;
use std::time::Duration;

use shared_kernel::ServerClock;
use sqlx::PgPool;

use super::identity_runtime::{IdentityRuntimeError, deleted_identity_digest};
use crate::application::{DeletionContribution, IdentityAuditPolicy};
use crate::infrastructure::repositories::SqlxIdentityDeletionRepository;

/// Construct owner-scoped identity deletion from a prepared identity-capability pool.
pub fn deletion_contribution(
    pool: PgPool,
    deleted_identity_secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    non_rebinding_horizon: Duration,
    audit_policy: IdentityAuditPolicy,
) -> Result<DeletionContribution, IdentityRuntimeError> {
    let digest = deleted_identity_digest(deleted_identity_secret, clock)?;
    let repository = SqlxIdentityDeletionRepository::new(pool, digest, non_rebinding_horizon)
        .map_err(|_| IdentityRuntimeError::InvalidConfiguration)?;
    Ok(DeletionContribution::new(
        Arc::new(repository),
        audit_policy,
    ))
}
