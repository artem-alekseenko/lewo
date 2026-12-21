//! Module-owned construction of `learning` export without exposing SQL adapters.

use sqlx::PgPool;

use super::unit_store;
use crate::application::export_contribution::ExportContribution;

/// Construct owner-scoped export from a prepared `lewo_learning` pool.
#[must_use]
pub fn export_contribution(pool: PgPool) -> ExportContribution {
    ExportContribution::new(unit_store(pool))
}
