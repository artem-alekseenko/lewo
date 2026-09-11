//! Module-owned construction of language-profile deletion without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::{DeletionContribution, ProfileAuditPolicy};
use crate::infrastructure::repositories::deletion_repository::SqlxLanguageProfileDeletionRepository;

/// Construct owner-scoped language-profile deletion from a prepared profile-capability pool.
#[must_use]
pub fn deletion_contribution(
    pool: PgPool,
    audit_policy: ProfileAuditPolicy,
) -> DeletionContribution {
    DeletionContribution::new(
        Arc::new(SqlxLanguageProfileDeletionRepository::new(pool)),
        audit_policy,
    )
}
