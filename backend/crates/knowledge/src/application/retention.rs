//! Time-based deletion of L1 and L0 rows (FR-014, FR-016, ADR 0003 section 7).
//!
//! One run deletes a bounded batch per layer, so the caller repeats it until nothing is
//! left. Deadlines are measured in storage server time. L2 is never deleted here.

use async_trait::async_trait;

use super::ports::store::KnowledgeStoreError;

/// Days after creation until an L1 lookup record is deleted (FR-014).
pub const LOOKUP_RECORD_RETENTION_DAYS: u32 = 60;

/// L0 rows deleted per run. A version holds a whole dictionary, so its batch is larger
/// than that of the other retention targets.
pub const L0_BATCH_LIMIT: u32 = 10_000;

/// Deletes expired rows.
#[async_trait]
pub trait RetentionStore: Send + Sync {
    /// Deletes at most `limit` L1 records created at least `retention_days` ago.
    async fn delete_lookup_records(
        &self,
        retention_days: u32,
        limit: u32,
    ) -> Result<u64, KnowledgeStoreError>;

    /// Deletes at most `limit` L0 rows of a superseded version past its `delete_after`
    /// and marks the version `deleted` when no row is left.
    async fn delete_expired_l0_rows(&self, limit: u32) -> Result<u64, KnowledgeStoreError>;
}

/// Rows deleted by one run. Counts only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RetentionOutcome {
    pub lookup_records_deleted: u64,
    pub l0_rows_deleted: u64,
}

impl RetentionOutcome {
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.lookup_records_deleted == 0 && self.l0_rows_deleted == 0
    }
}

/// Deletes one batch of at most `lookup_record_limit` expired L1 records and one of at
/// most [`L0_BATCH_LIMIT`] expired L0 rows.
pub async fn run_retention(
    store: &dyn RetentionStore,
    lookup_record_limit: u32,
) -> Result<RetentionOutcome, KnowledgeStoreError> {
    Ok(RetentionOutcome {
        lookup_records_deleted: store
            .delete_lookup_records(LOOKUP_RECORD_RETENTION_DAYS, lookup_record_limit)
            .await?,
        l0_rows_deleted: store.delete_expired_l0_rows(L0_BATCH_LIMIT).await?,
    })
}
