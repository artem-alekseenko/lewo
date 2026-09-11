//! Module-owned construction of identity export without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::ExportContribution;
use crate::infrastructure::repositories::SqlxIdentityExportRepository;

/// Construct owner-scoped identity export from a prepared identity-capability pool.
#[must_use]
pub fn export_contribution(pool: PgPool) -> ExportContribution {
    ExportContribution::new(Arc::new(SqlxIdentityExportRepository::new(pool)))
}
