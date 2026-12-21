//! Owner-scoped `learning` deletion contribution (FR-022).
//!
//! Removes the owner's units, selections and operations, unlinks the owner from audit
//! records and appends one `LearningUnitDeletedV1` per removed unit, so `knowledge` can
//! release its reference counts (research R8). Knowledge records are never changed.

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;

use super::ports::PortUnavailable;

/// What one deletion changed. A repeat, like an unknown owner, changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningDeletionContribution {
    /// Removed units, each with one `LearningUnitDeletedV1` event.
    pub deleted_units: u64,
    pub deleted_operations: u64,
    /// Audit records kept without their owner link.
    pub unlinked_audit_records: u64,
}

/// Deletes the data of one owner in schema `learning`.
#[async_trait]
pub trait LearningDeletionRepository: Send + Sync {
    /// Applies the whole deletion in one transaction, serialized with the owner's
    /// mutations. On an error nothing is changed.
    async fn delete_owner_data(
        &self,
        owner: ProductUserId,
    ) -> Result<LearningDeletionContribution, PortUnavailable>;
}

/// Applies the module-owned deletion contribution.
#[derive(Clone)]
pub struct DeletionContribution {
    repository: Arc<dyn LearningDeletionRepository>,
}

impl DeletionContribution {
    #[must_use]
    pub fn new(repository: Arc<dyn LearningDeletionRepository>) -> Self {
        Self { repository }
    }

    /// Deletes the data of `owner`; repeating it succeeds.
    pub async fn contribute(
        &self,
        owner: ProductUserId,
    ) -> Result<LearningDeletionContribution, PortUnavailable> {
        self.repository.delete_owner_data(owner).await
    }
}
