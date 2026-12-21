//! Module-owned construction of `learning` deletion without exposing SQL adapters.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::deletion_contribution::DeletionContribution;
use crate::infrastructure::unit_store::PgUnitStore;

/// Construct owner-scoped deletion from a prepared `lewo_learning` pool.
#[must_use]
pub fn deletion_contribution(pool: PgPool) -> DeletionContribution {
    DeletionContribution::new(Arc::new(PgUnitStore::new(pool)))
}
