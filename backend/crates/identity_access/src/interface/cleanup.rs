//! Module-owned construction of identity cleanup without exposing SQL adapters.

use std::sync::Arc;

use shared_kernel::ServerClock;
use sqlx::PgPool;

use super::identity_runtime::IdentityRuntimeError;
use crate::application::CleanupRetention;
use crate::infrastructure::repositories::SqlxIdentityRetentionRepository;

/// Construct identity time-based cleanup from a prepared identity-capability pool.
pub fn cleanup_retention(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    security_audit_retention_micros: i64,
) -> Result<CleanupRetention, IdentityRuntimeError> {
    CleanupRetention::new(
        Arc::new(SqlxIdentityRetentionRepository::new(pool)),
        clock,
        security_audit_retention_micros,
    )
    .map_err(|_| IdentityRuntimeError::InvalidConfiguration)
}
