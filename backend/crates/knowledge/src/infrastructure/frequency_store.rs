//! PostgreSQL frequency source store (feature 020 FR-010, data-model.md "New
//! tables (6009)", "Retention" and "Locks").
//!
//! One import is one transaction on the `lewo_knowledge_import` pool that first
//! takes `pg_advisory_xact_lock` on `knowledge.frequency`, so an import and a queue
//! build never overlap (FM-007). Replacing a source deletes its source row, whose
//! rows cascade, and every queue build in the same transaction.

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, Transaction};

use crate::application::import_frequency::{
    FormFrequencyRow, FrequencySession, FrequencySource, FrequencyStore, FrequencyStoreError,
    SenseCountRow, StoredSource,
};
use crate::application::import_snapshot::{SnapshotDigest, VersionLabel};

/// Name of the advisory lock held by a frequency import and a queue build.
const FREQUENCY_LOCK: &str = "knowledge.frequency";

const LOCK_SQL: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1, 0))";

const STORED_DIGEST_SQL: &str = "\
SELECT file_digest FROM knowledge.frequency_sources WHERE source_id = $1";

/// Form and sense rows reference the source row with `ON DELETE CASCADE`.
const DELETE_SOURCE_SQL: &str = "DELETE FROM knowledge.frequency_sources WHERE source_id = $1";

const INSERT_SOURCE_SQL: &str = "\
INSERT INTO knowledge.frequency_sources
    (source_id, source_name, version_label, file_digest, licence_spdx, licence_url,
     change_notice, imported_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, pg_catalog.now())";

/// Keys are unique within one batch; a key of an earlier batch keeps the higher value.
const INSERT_FORMS_SQL: &str = "\
INSERT INTO knowledge.form_frequencies AS f (source_id, lookup_key, zipf)
SELECT $1, r.lookup_key, r.hundredths / 100.0
FROM UNNEST($2::text[], $3::int4[]) AS r (lookup_key, hundredths)
ON CONFLICT (source_id, lookup_key)
DO UPDATE SET zipf = GREATEST(f.zipf, EXCLUDED.zipf)";

/// Sense keys are unique in `index.sense`, so a conflict is a defect and fails.
const INSERT_SENSES_SQL: &str = "\
INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss, tag_count)
SELECT $1, r.sense_key, r.lookup_key, r.pos, r.gloss, r.tag_count
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::text[], $6::int4[])
     AS r (sense_key, lookup_key, pos, gloss, tag_count)";

const COUNT_ROWS_SQL: &str = "\
SELECT (SELECT COUNT(*) FROM knowledge.form_frequencies WHERE source_id = $1)
     + (SELECT COUNT(*) FROM knowledge.sense_counts WHERE source_id = $1)";

/// Queue units and meaning ranks reference their build with `ON DELETE CASCADE`.
const DELETE_BUILDS_SQL: &str = "DELETE FROM knowledge.frequency_builds";

/// SQLSTATE class 23: a row violates a table constraint.
const INTEGRITY_CONSTRAINT_CLASS: &str = "23";

/// Frequency source store over the operator import pool.
#[derive(Debug, Clone)]
pub struct PgFrequencyStore {
    pool: PgPool,
}

impl PgFrequencyStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FrequencyStore for PgFrequencyStore {
    async fn begin(
        &self,
        source: FrequencySource,
    ) -> Result<Box<dyn FrequencySession>, FrequencyStoreError> {
        let mut transaction = self.pool.begin().await.map_err(store_error)?;
        sqlx::query(LOCK_SQL)
            .bind(FREQUENCY_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(store_error)?;
        let stored: Option<Vec<u8>> = sqlx::query_scalar(STORED_DIGEST_SQL)
            .bind(source.as_str())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(store_error)?;
        let stored_digest = stored
            .map(|bytes| {
                let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
                SnapshotDigest::parse_hex(&hex).map_err(|_| FrequencyStoreError::Unavailable)
            })
            .transpose()?;
        Ok(Box::new(PgFrequencySession {
            transaction,
            source,
            stored_digest,
        }))
    }
}

/// Open import transaction; dropping it rolls back.
struct PgFrequencySession {
    transaction: Transaction<'static, Postgres>,
    source: FrequencySource,
    stored_digest: Option<SnapshotDigest>,
}

#[async_trait]
impl FrequencySession for PgFrequencySession {
    fn stored_digest(&self) -> Option<SnapshotDigest> {
        self.stored_digest
    }

    async fn replace_source(
        &mut self,
        label: &VersionLabel,
        digest: &SnapshotDigest,
    ) -> Result<(), FrequencyStoreError> {
        let source = self.source;
        sqlx::query(DELETE_SOURCE_SQL)
            .bind(source.as_str())
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        sqlx::query(INSERT_SOURCE_SQL)
            .bind(source.as_str())
            .bind(source.source_name())
            .bind(label.as_str())
            .bind(digest.as_bytes().as_slice())
            .bind(source.licence_spdx())
            .bind(source.licence_url())
            .bind(source.change_notice())
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    async fn insert_forms(&mut self, rows: &[FormFrequencyRow]) -> Result<(), FrequencyStoreError> {
        let keys: Vec<&str> = rows.iter().map(|row| row.lookup_key.as_str()).collect();
        let hundredths: Vec<i32> = rows
            .iter()
            .map(|row| i32::from(row.zipf.hundredths()))
            .collect();
        sqlx::query(INSERT_FORMS_SQL)
            .bind(self.source.as_str())
            .bind(keys)
            .bind(hundredths)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    async fn insert_senses(&mut self, rows: &[SenseCountRow]) -> Result<(), FrequencyStoreError> {
        let tag_counts = rows
            .iter()
            .map(|row| {
                row.tag_count
                    .map(i32::try_from)
                    .transpose()
                    .map_err(|_| FrequencyStoreError::RowRejected)
            })
            .collect::<Result<Vec<Option<i32>>, _>>()?;
        sqlx::query(INSERT_SENSES_SQL)
            .bind(self.source.as_str())
            .bind(
                rows.iter()
                    .map(|row| row.sense_key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| row.lookup_key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(rows.iter().map(|row| row.pos.as_str()).collect::<Vec<_>>())
            .bind(
                rows.iter()
                    .map(|row| row.gloss.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(tag_counts)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<StoredSource, FrequencyStoreError> {
        let Self {
            mut transaction,
            source,
            ..
        } = *self;
        let rows: i64 = sqlx::query_scalar(COUNT_ROWS_SQL)
            .bind(source.as_str())
            .fetch_one(&mut *transaction)
            .await
            .map_err(store_error)?;
        let builds_deleted = sqlx::query(DELETE_BUILDS_SQL)
            .execute(&mut *transaction)
            .await
            .map_err(store_error)?
            .rows_affected();
        transaction.commit().await.map_err(store_error)?;
        Ok(StoredSource {
            rows: u64::try_from(rows).map_err(|_| FrequencyStoreError::Unavailable)?,
            builds_deleted,
        })
    }
}

fn store_error(error: sqlx::Error) -> FrequencyStoreError {
    match &error {
        sqlx::Error::Database(database)
            if database
                .code()
                .is_some_and(|code| code.starts_with(INTEGRITY_CONSTRAINT_CLASS)) =>
        {
            FrequencyStoreError::RowRejected
        }
        _ => FrequencyStoreError::Unavailable,
    }
}
