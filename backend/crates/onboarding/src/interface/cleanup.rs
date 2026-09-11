//! Module-owned construction of onboarding cleanup without exposing SQL adapters.

use std::sync::Arc;

use shared_kernel::ServerClock;
use sqlx::PgPool;

use super::onboarding_runtime::OnboardingRuntimeError;
use crate::application::CleanupRetention;
use crate::infrastructure::repositories::SqlxOnboardingRetentionRepository;

/// Construct onboarding time-based cleanup from a prepared onboarding-capability pool.
pub fn cleanup_retention(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    analytics_dedup_retention_micros: i64,
    security_audit_retention_micros: i64,
) -> Result<CleanupRetention, OnboardingRuntimeError> {
    CleanupRetention::new(
        Arc::new(SqlxOnboardingRetentionRepository::new(pool)),
        clock,
        analytics_dedup_retention_micros,
        security_audit_retention_micros,
    )
    .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)
}
