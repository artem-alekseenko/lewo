//! Module-owned construction of onboarding deletion without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::{DeletionContribution, OnboardingAuditPolicy};
use crate::infrastructure::repositories::deletion_repository::SqlxOnboardingDeletionRepository;

/// Construct owner-scoped onboarding deletion from a prepared onboarding-capability pool.
#[must_use]
pub fn deletion_contribution(
    pool: PgPool,
    audit_policy: OnboardingAuditPolicy,
) -> DeletionContribution {
    DeletionContribution::new(
        Arc::new(SqlxOnboardingDeletionRepository::new(pool)),
        audit_policy,
    )
}
