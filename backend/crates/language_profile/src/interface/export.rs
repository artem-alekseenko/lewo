//! Module-owned construction of language-profile export without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::{ExportContribution, ProfileAuditPolicy};
use crate::infrastructure::repositories::export_repository::SqlxLanguageProfileExportRepository;

/// Construct owner-scoped language-profile export from a prepared profile-capability pool.
#[must_use]
pub fn export_contribution(pool: PgPool, audit_policy: ProfileAuditPolicy) -> ExportContribution {
    ExportContribution::new(
        Arc::new(SqlxLanguageProfileExportRepository::new(pool)),
        audit_policy,
    )
}
