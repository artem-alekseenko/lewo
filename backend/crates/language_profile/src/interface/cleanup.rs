//! Module-owned construction of language-profile cleanup without exposing SQL adapters.

use std::sync::Arc;

use shared_kernel::ServerClock;
use sqlx::PgPool;

use super::profile_runtime::ProfileRuntimeError;
use crate::application::CleanupRetention;
use crate::infrastructure::repositories::SqlxLanguageProfileRetentionRepository;

/// Construct language-profile time-based cleanup from a prepared profile-capability pool.
pub fn cleanup_retention(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    full_operation_retention_micros: i64,
    security_audit_retention_micros: i64,
) -> Result<CleanupRetention, ProfileRuntimeError> {
    CleanupRetention::new(
        Arc::new(SqlxLanguageProfileRetentionRepository::new(pool)),
        clock,
        full_operation_retention_micros,
        security_audit_retention_micros,
    )
    .map_err(|_| ProfileRuntimeError::InvalidConfiguration)
}
