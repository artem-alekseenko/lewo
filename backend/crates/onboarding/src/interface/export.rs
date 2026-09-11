//! Module-owned construction of onboarding export without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::{ExportContribution, OnboardingAuditPolicy};
use crate::infrastructure::repositories::export_repository::SqlxOnboardingExportRepository;

/// Construct owner-scoped onboarding export from a prepared onboarding-capability pool.
#[must_use]
pub fn export_contribution(
    pool: PgPool,
    audit_policy: OnboardingAuditPolicy,
) -> ExportContribution {
    ExportContribution::new(
        Arc::new(SqlxOnboardingExportRepository::new(pool)),
        audit_policy,
    )
}
