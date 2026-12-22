//! PostgreSQL frequency source store (feature 020 FR-010, data-model.md "New
//! tables (6009)", "Retention" and "Locks").
//!
//! One import is one transaction on the `lewo_knowledge_import` pool that first
//! takes `pg_advisory_xact_lock` on `knowledge.frequency`, so an import and a queue
//! build never overlap (FM-007). Replacing a source deletes its source row, whose
//! rows cascade, and every queue build in the same transaction.
//!
//! A queue build is one transaction under the same lock. It reads the active
//! dictionary version only after taking the lock, deletes builds of other
//! versions, replaces the build of its own version and writes the units
//! (FR-018). It also writes the meaning ranks of the build (FR-014, FR-015).

use async_trait::async_trait;
use sqlx::{PgPool, Postgres, Transaction};

use super::wiktionary_source::WIKTIONARY_SOURCE_ID;
use crate::application::build_queue::{
    BuildRow, EnglishMeaning, Headword, MeaningRankRow, QueueSession, QueueStore, QueueUnitRow,
};
use crate::application::import_frequency::{
    FormFrequencyRow, FrequencySession, FrequencySource, FrequencyStore, FrequencyStoreError,
    SenseCountRow, StoredSource,
};
use crate::application::import_snapshot::{SnapshotDigest, VersionLabel};
use crate::domain::frequency::{Placement, Zipf};
use crate::domain::lexeme::LexicalCategory;
use crate::domain::provenance::SourceVersionId;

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

const ACTIVE_VERSION_SQL: &str = "\
SELECT pg_catalog.uuid_send(source_version_id)
FROM knowledge.source_versions
WHERE source_id = $1 AND status = 'active'";

const SOURCE_DIGESTS_SQL: &str = "\
SELECT source_id, file_digest FROM knowledge.frequency_sources";

const WORDFREQ_FORMS_SQL: &str = "\
SELECT lookup_key, (zipf * 100)::int4
FROM knowledge.form_frequencies
WHERE source_id = 'wordfreq-en'";

/// One row per English search key: the display form equal to the key if any,
/// else the first in byte order; whether a sense has no base word; the distinct
/// base words of the other senses.
const HEADWORDS_SQL: &str = r#"
SELECT lookup_key,
       CASE WHEN bool_or(display_form = lookup_key) THEN lookup_key
            ELSE min(display_form COLLATE "C") END,
       bool_or(base_form IS NULL),
       COALESCE(array_agg(DISTINCT base_form COLLATE "C")
                FILTER (WHERE base_form IS NOT NULL), '{}')
FROM knowledge.l0_entry_senses
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid AND lang = 'en'
GROUP BY lookup_key"#;

const WORDNET_SENSES_SQL: &str = "\
SELECT sense_key, lookup_key, pos, gloss, tag_count
FROM knowledge.sense_counts
WHERE source_id = 'wordnet-3'
ORDER BY lookup_key, sense_key";

const ENGLISH_MEANINGS_SQL: &str = r#"
SELECT lookup_key, concept_key, pos, gloss
FROM knowledge.l0_entry_senses
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid AND lang = 'en'
ORDER BY lookup_key COLLATE "C", sense_key"#;

/// Queue units and meaning ranks of a deleted build cascade.
const DELETE_OTHER_BUILDS_SQL: &str = "\
DELETE FROM knowledge.frequency_builds
WHERE source_version_id <> pg_catalog.encode($1::bytea, 'hex')::uuid";

const DELETE_OWN_BUILD_SQL: &str = "\
DELETE FROM knowledge.frequency_builds
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid";

const INSERT_BUILD_SQL: &str = "\
INSERT INTO knowledge.frequency_builds
    (source_version_id, wordfreq_digest, wordnet_digest, normalization_rule, queue_rule,
     link_rule, built_at)
VALUES (pg_catalog.encode($1::bytea, 'hex')::uuid, $2, $3, $4, $5, $6, pg_catalog.now())";

const INSERT_UNITS_SQL: &str = "\
INSERT INTO knowledge.queue_units
    (source_version_id, lookup_key, display_form, form_zipf, lemma_zipf, position, folded_into)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.lookup_key, r.display_form,
       r.form_zipf / 100.0, r.lemma_zipf / 100.0, r.position, r.folded_into
FROM UNNEST($2::text[], $3::text[], $4::int4[], $5::int4[], $6::int4[], $7::text[])
     AS r (lookup_key, display_form, form_zipf, lemma_zipf, position, folded_into)";

const INSERT_MEANING_RANKS_SQL: &str = "\
INSERT INTO knowledge.meaning_ranks
    (source_version_id, concept_key, english_key, wordnet_sense_key, tag_count, prefix_rank)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.concept_key, r.english_key,
       r.wordnet_sense_key, r.tag_count, r.prefix_rank
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::int4[], $6::int4[])
     AS r (concept_key, english_key, wordnet_sense_key, tag_count, prefix_rank)";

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

/// Queue build store over the operator import pool.
#[derive(Debug, Clone)]
pub struct PgQueueStore {
    pool: PgPool,
}

impl PgQueueStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl QueueStore for PgQueueStore {
    async fn begin(&self) -> Result<Box<dyn QueueSession>, FrequencyStoreError> {
        let mut transaction = self.pool.begin().await.map_err(store_error)?;
        sqlx::query(LOCK_SQL)
            .bind(FREQUENCY_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(store_error)?;
        // Read only after the lock: a build that waited for an import sees the
        // version active when it starts (FR-018).
        let version: Option<Vec<u8>> = sqlx::query_scalar(ACTIVE_VERSION_SQL)
            .bind(WIKTIONARY_SOURCE_ID)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(store_error)?;
        let active_version = version
            .map(|bytes| {
                <[u8; 16]>::try_from(bytes)
                    .map(SourceVersionId::from_bytes)
                    .map_err(|_| FrequencyStoreError::Unavailable)
            })
            .transpose()?;
        let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(SOURCE_DIGESTS_SQL)
            .fetch_all(&mut *transaction)
            .await
            .map_err(store_error)?;
        let mut wordfreq = None;
        let mut wordnet = None;
        for (source_id, bytes) in rows {
            let digest = Some(digest_from_bytes(&bytes)?);
            match FrequencySource::parse(&source_id) {
                Ok(FrequencySource::WordfreqEn) => wordfreq = digest,
                Ok(FrequencySource::Wordnet3) => wordnet = digest,
                Err(_) => return Err(FrequencyStoreError::Unavailable),
            }
        }
        Ok(Box::new(PgQueueSession {
            transaction,
            active_version,
            wordfreq,
            wordnet,
        }))
    }
}

/// Open build transaction; dropping it rolls back.
struct PgQueueSession {
    transaction: Transaction<'static, Postgres>,
    active_version: Option<SourceVersionId>,
    wordfreq: Option<SnapshotDigest>,
    wordnet: Option<SnapshotDigest>,
}

#[async_trait]
impl QueueSession for PgQueueSession {
    fn active_version(&self) -> Option<SourceVersionId> {
        self.active_version
    }

    fn source_digest(&self, source: FrequencySource) -> Option<SnapshotDigest> {
        match source {
            FrequencySource::WordfreqEn => self.wordfreq,
            FrequencySource::Wordnet3 => self.wordnet,
        }
    }

    async fn form_frequencies(&mut self) -> Result<Vec<FormFrequencyRow>, FrequencyStoreError> {
        let rows: Vec<(String, i32)> = sqlx::query_as(WORDFREQ_FORMS_SQL)
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        rows.into_iter()
            .map(|(lookup_key, hundredths)| {
                u16::try_from(hundredths)
                    .ok()
                    .and_then(Zipf::from_hundredths)
                    .map(|zipf| FormFrequencyRow { lookup_key, zipf })
                    .ok_or(FrequencyStoreError::Unavailable)
            })
            .collect()
    }

    async fn headwords(
        &mut self,
        version: SourceVersionId,
    ) -> Result<Vec<Headword>, FrequencyStoreError> {
        let rows: Vec<(String, String, bool, Vec<String>)> = sqlx::query_as(HEADWORDS_SQL)
            .bind(version.as_bytes().as_slice())
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(rows
            .into_iter()
            .map(|(key, display_form, own_meaning, base_forms)| Headword {
                key,
                display_form,
                own_meaning,
                base_forms,
            })
            .collect())
    }

    async fn sense_counts(&mut self) -> Result<Vec<SenseCountRow>, FrequencyStoreError> {
        let rows: Vec<(String, String, String, String, Option<i32>)> =
            sqlx::query_as(WORDNET_SENSES_SQL)
                .fetch_all(&mut *self.transaction)
                .await
                .map_err(store_error)?;
        rows.into_iter()
            .map(|(sense_key, lookup_key, pos, gloss, tag_count)| {
                Ok(SenseCountRow {
                    sense_key,
                    lookup_key,
                    pos,
                    gloss,
                    tag_count: tag_count
                        .map(u32::try_from)
                        .transpose()
                        .map_err(|_| FrequencyStoreError::Unavailable)?,
                })
            })
            .collect()
    }

    async fn english_meanings(
        &mut self,
        version: SourceVersionId,
    ) -> Result<Vec<EnglishMeaning>, FrequencyStoreError> {
        let rows: Vec<(String, Option<String>, String, String)> =
            sqlx::query_as(ENGLISH_MEANINGS_SQL)
                .bind(version.as_bytes().as_slice())
                .fetch_all(&mut *self.transaction)
                .await
                .map_err(store_error)?;
        Ok(rows
            .into_iter()
            .map(|(key, concept_key, pos, gloss)| EnglishMeaning {
                key,
                concept_key,
                category: LexicalCategory::from_source(&pos),
                gloss,
            })
            .collect())
    }

    async fn replace_build(&mut self, build: &BuildRow) -> Result<u64, FrequencyStoreError> {
        let version = build.source_version_id.as_bytes().as_slice();
        let deleted = sqlx::query(DELETE_OTHER_BUILDS_SQL)
            .bind(version)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?
            .rows_affected();
        sqlx::query(DELETE_OWN_BUILD_SQL)
            .bind(version)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        sqlx::query(INSERT_BUILD_SQL)
            .bind(version)
            .bind(build.wordfreq_digest.as_bytes().as_slice())
            .bind(build.wordnet_digest.as_bytes().as_slice())
            .bind(build.normalization_rule)
            .bind(build.queue_rule)
            .bind(build.link_rule)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(deleted)
    }

    async fn insert_units(
        &mut self,
        version: SourceVersionId,
        rows: &[QueueUnitRow],
    ) -> Result<(), FrequencyStoreError> {
        let hundredths = |zipf: Option<Zipf>| zipf.map(|value| i32::from(value.hundredths()));
        let mut positions: Vec<Option<i32>> = Vec::with_capacity(rows.len());
        let mut folded_into: Vec<Option<&str>> = Vec::with_capacity(rows.len());
        for row in rows {
            match &row.unit.placement {
                Placement::Position(position) => {
                    let position =
                        i32::try_from(*position).map_err(|_| FrequencyStoreError::RowRejected)?;
                    positions.push(Some(position));
                    folded_into.push(None);
                }
                Placement::FoldedInto(lemma) => {
                    positions.push(None);
                    folded_into.push(Some(lemma.as_str()));
                }
            }
        }
        sqlx::query(INSERT_UNITS_SQL)
            .bind(version.as_bytes().as_slice())
            .bind(
                rows.iter()
                    .map(|row| row.unit.key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| row.display_form.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| hundredths(row.unit.form_zipf))
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| hundredths(row.unit.lemma_zipf))
                    .collect::<Vec<_>>(),
            )
            .bind(positions)
            .bind(folded_into)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    async fn insert_meaning_ranks(
        &mut self,
        version: SourceVersionId,
        rows: &[MeaningRankRow],
    ) -> Result<(), FrequencyStoreError> {
        let to_int =
            |value: u32| i32::try_from(value).map_err(|_| FrequencyStoreError::RowRejected);
        let tag_counts = rows
            .iter()
            .map(|row| to_int(row.tag_count))
            .collect::<Result<Vec<i32>, _>>()?;
        let prefix_ranks = rows
            .iter()
            .map(|row| row.prefix_rank.map(to_int).transpose())
            .collect::<Result<Vec<Option<i32>>, _>>()?;
        sqlx::query(INSERT_MEANING_RANKS_SQL)
            .bind(version.as_bytes().as_slice())
            .bind(
                rows.iter()
                    .map(|row| row.concept_key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| row.english_key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(
                rows.iter()
                    .map(|row| row.wordnet_sense_key.as_str())
                    .collect::<Vec<_>>(),
            )
            .bind(tag_counts)
            .bind(prefix_ranks)
            .execute(&mut *self.transaction)
            .await
            .map_err(store_error)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), FrequencyStoreError> {
        self.transaction.commit().await.map_err(store_error)
    }
}

fn digest_from_bytes(bytes: &[u8]) -> Result<SnapshotDigest, FrequencyStoreError> {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    SnapshotDigest::parse_hex(&hex).map_err(|_| FrequencyStoreError::Unavailable)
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
