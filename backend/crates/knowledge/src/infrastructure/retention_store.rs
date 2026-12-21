//! PostgreSQL deletion of expired L1 and L0 rows (FR-014, FR-016).
//!
//! The runtime role deletes L1 directly. It has no write grant on L0, so expired L0 rows
//! go through the function of migration 6005. Deadlines use PostgreSQL `now()`.

use async_trait::async_trait;
use sqlx::PgPool;

use crate::application::ports::store::KnowledgeStoreError;
use crate::application::retention::RetentionStore;

const DELETE_LOOKUP_RECORDS_SQL: &str = "\
DELETE FROM knowledge.lookup_records
WHERE lookup_record_id IN (
    SELECT lookup_record_id
    FROM knowledge.lookup_records
    WHERE created_at <= pg_catalog.now() - pg_catalog.make_interval(days => $1)
    ORDER BY created_at
    LIMIT $2)";

const DELETE_EXPIRED_L0_SQL: &str = "SELECT knowledge.delete_expired_l0($1)";

/// Retention store over the runtime `lewo_knowledge` pool.
#[derive(Debug, Clone)]
pub struct PgRetentionStore {
    pool: PgPool,
}

impl PgRetentionStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RetentionStore for PgRetentionStore {
    async fn delete_lookup_records(
        &self,
        retention_days: u32,
        limit: u32,
    ) -> Result<u64, KnowledgeStoreError> {
        let deleted = sqlx::query(DELETE_LOOKUP_RECORDS_SQL)
            .bind(integer(retention_days)?)
            .bind(i64::from(limit))
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(deleted.rows_affected())
    }

    async fn delete_expired_l0_rows(&self, limit: u32) -> Result<u64, KnowledgeStoreError> {
        let deleted: i64 = sqlx::query_scalar(DELETE_EXPIRED_L0_SQL)
            .bind(integer(limit)?)
            .fetch_one(&self.pool)
            .await
            .map_err(unavailable)?;
        u64::try_from(deleted).map_err(|_| KnowledgeStoreError::InvalidStoredRow)
    }
}

fn integer(value: u32) -> Result<i32, KnowledgeStoreError> {
    i32::try_from(value).map_err(|_| KnowledgeStoreError::Unavailable)
}

fn unavailable(_: sqlx::Error) -> KnowledgeStoreError {
    KnowledgeStoreError::Unavailable
}
