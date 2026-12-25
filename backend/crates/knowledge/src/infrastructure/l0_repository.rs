//! PostgreSQL L0 import store (FR-015, FR-016, FM-011, research R5, feature ADR 0001).
//!
//! One import is one transaction on the `lewo_knowledge_import` pool. The version
//! row and every batch are written inside it, so a failed or abandoned import
//! rolls back and leaves no version. Activation is a second transaction that
//! revalidates L2 and switches the active version. Identifiers and times come from
//! PostgreSQL.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::{PgPool, Postgres, Transaction};

use super::revalidation_store::PgActivationSession;
use crate::application::activate_version::{
    Activation, ActivationSession, ActivationStoreError, SupersededVersion, VersionActivationStore,
};
use crate::application::import_snapshot::{
    ImportStoreError, L0ImportSession, L0ImportStore, LanguageCountMap, SnapshotDigest,
    SnapshotRows, StartedVersion, TargetPair, TargetPresence, VersionLabel, WordKey,
};
use crate::domain::provenance::{SourceId, SourceVersionId};

/// Creates the version under the latest declaration of the source.
const BEGIN_SQL: &str = "\
INSERT INTO knowledge.source_versions
    (source_version_id, source_id, declaration_version, version_label, file_digest,
     status, imported_at)
SELECT pg_catalog.uuidv7(), d.source_id, d.declaration_version, $2, $3,
       'imported', pg_catalog.now()
FROM knowledge.source_declarations AS d
WHERE d.source_id = $1
ORDER BY d.declaration_version DESC
LIMIT 1
RETURNING pg_catalog.uuid_send(source_version_id),
          (extract(epoch FROM imported_at) * 1000000)::bigint";

/// Sense keys are unique per line and index, so a conflict is a defect and fails.
const INSERT_ENTRY_SENSES_SQL: &str = "\
INSERT INTO knowledge.l0_entry_senses
    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss, concept_key,
     base_form, alternative_of, alternative_rule)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.sense_key, r.lang, r.lookup_key,
       r.display_form, r.pos, r.gloss, r.concept_key, r.base_form, r.alternative_of,
       r.alternative_rule
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::text[], $6::text[], $7::text[],
            $8::text[], $9::text[], $10::text[], $11::text[])
     AS r (sense_key, lang, lookup_key, display_form, pos, gloss, concept_key, base_form,
           alternative_of, alternative_rule)
RETURNING lang";

/// For each (language, match key, category) pair, in input order: whether the
/// version holds an entry sense with the match key, and one in the category
/// (feature 027 FR-003). Uses `l0_entry_senses_lookup_idx`.
const FIND_TARGETS_SQL: &str = "\
SELECT EXISTS (SELECT 1 FROM knowledge.l0_entry_senses AS e
                WHERE e.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
                  AND e.lang = p.lang AND e.lookup_key = p.match_key),
       EXISTS (SELECT 1 FROM knowledge.l0_entry_senses AS e
                WHERE e.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
                  AND e.lang = p.lang AND e.lookup_key = p.match_key
                  AND e.pos = p.category)
FROM UNNEST($2::text[], $3::text[], $4::text[]) WITH ORDINALITY
     AS p (lang, match_key, category, ordinal)
ORDER BY p.ordinal";

/// For each (language, match key) word, in input order: the distinct full words that
/// its entry senses link to (feature 027 FR-009). Uses `l0_entry_senses_lookup_idx`.
const FIND_ALTERNATIVES_SQL: &str = "\
SELECT ARRAY(SELECT DISTINCT e.alternative_of FROM knowledge.l0_entry_senses AS e
              WHERE e.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
                AND e.lang = p.lang AND e.lookup_key = p.match_key
                AND e.alternative_of IS NOT NULL
              ORDER BY e.alternative_of)
FROM UNNEST($2::text[], $3::text[]) WITH ORDINALITY AS p (lang, match_key, ordinal)
ORDER BY p.ordinal";

/// For each (language, match key) word, in input order: whether one of its entry
/// senses has a concept with at least one translation (feature 027 FR-009).
const FIND_TRANSLATED_SQL: &str = "\
SELECT EXISTS (SELECT 1 FROM knowledge.l0_entry_senses AS e
               JOIN knowledge.l0_translations AS t
                 ON t.source_version_id = e.source_version_id
                AND t.concept_key = e.concept_key
                WHERE e.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
                  AND e.lang = p.lang AND e.lookup_key = p.match_key)
FROM UNNEST($2::text[], $3::text[]) WITH ORDINALITY AS p (lang, match_key, ordinal)
ORDER BY p.ordinal";

/// The same translation can appear on two entry lines of one word and part of
/// speech; it is stored once. Variant tags contain no comma. The search key is NULL
/// where it equals the match key (020 FR-004). A derived row carries its rule and
/// Cyrillic form; other rows have NULL in both (020 FR-008).
const INSERT_TRANSLATIONS_SQL: &str = "\
INSERT INTO knowledge.l0_translations
    (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags,
     position, search_key, derivation, derived_from)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.concept_key, r.lang, r.lookup_key,
       r.display_form, pg_catalog.string_to_array(r.tags, ','), r.position, r.search_key,
       r.derivation, r.derived_from
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::text[], $6::text[], $7::int4[],
            $8::text[], $9::text[], $10::text[])
     AS r (concept_key, lang, lookup_key, display_form, tags, position, search_key,
           derivation, derived_from)
ON CONFLICT DO NOTHING
RETURNING lang";

/// Name of the advisory lock that an activation holds exclusively and a lookup write
/// transaction holds shared, so no lookup stores records while they are revalidated
/// (FM-012).
pub(super) const ACTIVATION_LOCK: &str = "knowledge.activation";

const LOCK_ACTIVATION_SQL: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1, 0))";

/// Locks the version to activate so a concurrent activation of it waits.
const LOCK_VERSION_SQL: &str = "\
SELECT pg_catalog.uuid_send(source_version_id), status
FROM knowledge.source_versions
WHERE source_id = $1 AND version_label = $2
FOR UPDATE";

/// Whether the current role may analyse both L0 tables. Without `MAINTAIN`,
/// PostgreSQL only warns and skips the table in `ANALYZE` (022 FR-003).
const MAINTAIN_L0_SQL: &str = "\
SELECT pg_catalog.has_table_privilege('knowledge.l0_entry_senses', 'MAINTAIN')
   AND pg_catalog.has_table_privilege('knowledge.l0_translations', 'MAINTAIN')";

/// Refreshes the planner statistics of both L0 tables so neither revalidation nor the
/// link checks of an import plan on estimates that predate the import (021 FR-005,
/// research R1; 029 FR-001). `ANALYZE` also samples the uncommitted rows of its own
/// transaction. The import role
/// holds `MAINTAIN` on both tables (migration 6010).
const ANALYZE_L0_SQL: &str = "ANALYZE knowledge.l0_entry_senses, knowledge.l0_translations";

/// Supersedes the active version. `now()` is the transaction start, so the deadline
/// is measured from the activation time written by [`ACTIVATE_SQL`].
const SUPERSEDE_SQL: &str = "\
UPDATE knowledge.source_versions
SET status = 'superseded',
    delete_after = pg_catalog.now() + pg_catalog.make_interval(days => $2)
WHERE source_id = $1 AND status = 'active'
RETURNING pg_catalog.uuid_send(source_version_id), version_label,
          (extract(epoch FROM delete_after) * 1000000)::bigint";

const ACTIVATE_SQL: &str = "\
UPDATE knowledge.source_versions
SET status = 'active', activated_at = pg_catalog.now()
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
RETURNING (extract(epoch FROM activated_at) * 1000000)::bigint";

const UNIQUE_VIOLATION: &str = "23505";
/// SQLSTATE class 23: a row violates a table constraint.
const INTEGRITY_CONSTRAINT_CLASS: &str = "23";

/// L0 import store over the operator import pool.
#[derive(Debug, Clone)]
pub struct PgL0ImportStore {
    pool: PgPool,
}

impl PgL0ImportStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl L0ImportStore for PgL0ImportStore {
    async fn begin(
        &self,
        source_id: &SourceId,
        label: &VersionLabel,
        expected_digest: &SnapshotDigest,
    ) -> Result<Box<dyn L0ImportSession>, ImportStoreError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let row: Option<(Vec<u8>, i64)> = sqlx::query_as(BEGIN_SQL)
            .bind(source_id.as_str())
            .bind(label.as_str())
            .bind(expected_digest.as_bytes().as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|error| match &error {
                sqlx::Error::Database(database)
                    if database.code().as_deref() == Some(UNIQUE_VIOLATION) =>
                {
                    ImportStoreError::VersionLabelExists
                }
                _ => unavailable(error),
            })?;
        let (id, imported_at) = row.ok_or(ImportStoreError::UnknownSource)?;
        let id: [u8; 16] = id.try_into().map_err(|_| ImportStoreError::Unavailable)?;
        Ok(Box::new(PgL0ImportSession {
            transaction,
            version: StartedVersion {
                source_version_id: SourceVersionId::from_bytes(id),
                imported_at: ServerInstant::from_unix_micros(imported_at),
            },
        }))
    }
}

#[async_trait]
impl VersionActivationStore for PgL0ImportStore {
    async fn begin_activation(
        &self,
        source_id: &SourceId,
        label: &VersionLabel,
    ) -> Result<Box<dyn ActivationSession>, ActivationStoreError> {
        let mut transaction = self.pool.begin().await.map_err(activation_unavailable)?;
        sqlx::query(LOCK_ACTIVATION_SQL)
            .bind(ACTIVATION_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(activation_unavailable)?;
        let (id, status): (Vec<u8>, String) = sqlx::query_as(LOCK_VERSION_SQL)
            .bind(source_id.as_str())
            .bind(label.as_str())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(activation_unavailable)?
            .ok_or(ActivationStoreError::UnknownVersion)?;
        if status != "imported" {
            return Err(ActivationStoreError::NotImported);
        }
        let may_maintain: bool = sqlx::query_scalar(MAINTAIN_L0_SQL)
            .fetch_one(&mut *transaction)
            .await
            .map_err(activation_unavailable)?;
        if !may_maintain {
            return Err(ActivationStoreError::MissingMaintain);
        }
        sqlx::query(ANALYZE_L0_SQL)
            .execute(&mut *transaction)
            .await
            .map_err(activation_unavailable)?;
        Ok(Box::new(PgActivationSession {
            transaction,
            source_id: source_id.clone(),
            version_id: version_id(id)?,
            label: label.clone(),
        }))
    }
}

#[async_trait]
impl ActivationSession for PgActivationSession {
    async fn switch(
        self: Box<Self>,
        retention_days: u32,
    ) -> Result<Activation, ActivationStoreError> {
        let Self {
            mut transaction,
            source_id,
            version_id: activated,
            label,
        } = *self;
        let retention_days =
            i32::try_from(retention_days).map_err(|_| ActivationStoreError::Unavailable)?;
        let superseded: Option<(Vec<u8>, String, i64)> = sqlx::query_as(SUPERSEDE_SQL)
            .bind(source_id.as_str())
            .bind(retention_days)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(activation_unavailable)?;
        let activated_at: i64 = sqlx::query_scalar(ACTIVATE_SQL)
            .bind(activated.as_bytes().as_slice())
            .fetch_one(&mut *transaction)
            .await
            .map_err(|error| match &error {
                sqlx::Error::Database(database)
                    if database.code().as_deref() == Some(UNIQUE_VIOLATION) =>
                {
                    ActivationStoreError::ConcurrentActivation
                }
                _ => activation_unavailable(error),
            })?;
        transaction.commit().await.map_err(activation_unavailable)?;

        let superseded = superseded
            .map(|(id, label, delete_after)| {
                Ok::<_, ActivationStoreError>(SupersededVersion {
                    source_version_id: version_id(id)?,
                    version_label: VersionLabel::parse(&label)
                        .map_err(|_| ActivationStoreError::Unavailable)?,
                    delete_after: ServerInstant::from_unix_micros(delete_after),
                })
            })
            .transpose()?;
        Ok(Activation {
            source_version_id: activated,
            version_label: label,
            activated_at: ServerInstant::from_unix_micros(activated_at),
            superseded,
        })
    }
}

fn version_id(bytes: Vec<u8>) -> Result<SourceVersionId, ActivationStoreError> {
    let bytes: [u8; 16] = bytes
        .try_into()
        .map_err(|_| ActivationStoreError::Unavailable)?;
    Ok(SourceVersionId::from_bytes(bytes))
}

fn activation_unavailable(_: sqlx::Error) -> ActivationStoreError {
    ActivationStoreError::Unavailable
}

struct PgL0ImportSession {
    transaction: Transaction<'static, Postgres>,
    version: StartedVersion,
}

#[async_trait]
impl L0ImportSession for PgL0ImportSession {
    fn version(&self) -> StartedVersion {
        self.version
    }

    async fn insert_batch(
        &mut self,
        batch: &SnapshotRows,
    ) -> Result<LanguageCountMap, ImportStoreError> {
        let id = self.version.source_version_id.as_bytes().as_slice();
        let mut counts = LanguageCountMap::new();
        if !batch.entry_senses.is_empty() {
            let rows = &batch.entry_senses;
            let langs: Vec<String> = sqlx::query_scalar(INSERT_ENTRY_SENSES_SQL)
                .bind(id)
                .bind(column(rows, |r| &r.sense_key))
                .bind(column(rows, |r| &r.lang))
                .bind(column(rows, |r| &r.lookup_key))
                .bind(column(rows, |r| &r.display_form))
                .bind(column(rows, |r| &r.pos))
                .bind(column(rows, |r| &r.gloss))
                .bind(column(rows, |r| &r.concept_key))
                .bind(
                    rows.iter()
                        .map(|r| r.base_form.as_deref())
                        .collect::<Vec<Option<&str>>>(),
                )
                .bind(
                    rows.iter()
                        .map(|r| r.alternative_of.as_deref())
                        .collect::<Vec<Option<&str>>>(),
                )
                .bind(
                    rows.iter()
                        .map(|r| r.alternative_rule)
                        .collect::<Vec<Option<&str>>>(),
                )
                .fetch_all(&mut *self.transaction)
                .await
                .map_err(rejected_or_unavailable)?;
            for lang in langs {
                counts.entry(lang).or_default().entry_senses += 1;
            }
        }
        if !batch.translations.is_empty() {
            let rows = &batch.translations;
            let tags: Vec<String> = rows.iter().map(|r| r.variant_tags.join(",")).collect();
            let langs: Vec<String> = sqlx::query_scalar(INSERT_TRANSLATIONS_SQL)
                .bind(id)
                .bind(column(rows, |r| &r.concept_key))
                .bind(column(rows, |r| &r.lang))
                .bind(column(rows, |r| &r.lookup_key))
                .bind(column(rows, |r| &r.display_form))
                .bind(tags)
                .bind(rows.iter().map(|r| r.position).collect::<Vec<i32>>())
                .bind(
                    rows.iter()
                        .map(|r| r.search_key.as_deref())
                        .collect::<Vec<Option<&str>>>(),
                )
                .bind(
                    rows.iter()
                        .map(|r| r.derivation.as_deref())
                        .collect::<Vec<Option<&str>>>(),
                )
                .bind(
                    rows.iter()
                        .map(|r| r.derived_from.as_deref())
                        .collect::<Vec<Option<&str>>>(),
                )
                .fetch_all(&mut *self.transaction)
                .await
                .map_err(rejected_or_unavailable)?;
            for lang in langs {
                counts.entry(lang).or_default().translations += 1;
            }
        }
        Ok(counts)
    }

    async fn refresh_statistics(&mut self) -> Result<(), ImportStoreError> {
        let may_maintain: bool = sqlx::query_scalar(MAINTAIN_L0_SQL)
            .fetch_one(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        if !may_maintain {
            return Err(ImportStoreError::MissingMaintain);
        }
        sqlx::query(ANALYZE_L0_SQL)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn find_targets(
        &mut self,
        pairs: &[TargetPair],
    ) -> Result<Vec<TargetPresence>, ImportStoreError> {
        let found: Vec<(bool, bool)> = sqlx::query_as(FIND_TARGETS_SQL)
            .bind(self.version.source_version_id.as_bytes().as_slice())
            .bind(column(pairs, |p| &p.lang))
            .bind(column(pairs, |p| &p.match_key))
            .bind(column(pairs, |p| &p.category))
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(found
            .into_iter()
            .map(|(word, category)| match (word, category) {
                (_, true) => TargetPresence::Present,
                (true, false) => TargetPresence::OtherCategory,
                (false, false) => TargetPresence::Missing,
            })
            .collect())
    }

    async fn find_alternatives(
        &mut self,
        words: &[WordKey],
    ) -> Result<Vec<Vec<String>>, ImportStoreError> {
        sqlx::query_scalar(FIND_ALTERNATIVES_SQL)
            .bind(self.version.source_version_id.as_bytes().as_slice())
            .bind(column(words, |w| &w.lang))
            .bind(column(words, |w| &w.match_key))
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)
    }

    async fn find_translated(&mut self, words: &[WordKey]) -> Result<Vec<bool>, ImportStoreError> {
        sqlx::query_scalar(FIND_TRANSLATED_SQL)
            .bind(self.version.source_version_id.as_bytes().as_slice())
            .bind(column(words, |w| &w.lang))
            .bind(column(words, |w| &w.match_key))
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)
    }

    async fn commit(self: Box<Self>) -> Result<(), ImportStoreError> {
        self.transaction.commit().await.map_err(unavailable)
    }
}

fn column<T>(rows: &[T], field: impl Fn(&T) -> &String) -> Vec<&str> {
    rows.iter().map(|row| field(row).as_str()).collect()
}

fn rejected_or_unavailable(error: sqlx::Error) -> ImportStoreError {
    match &error {
        sqlx::Error::Database(database)
            if database
                .code()
                .is_some_and(|code| code.starts_with(INTEGRITY_CONSTRAINT_CLASS)) =>
        {
            ImportStoreError::RowRejected
        }
        _ => unavailable(error),
    }
}

fn unavailable(_: sqlx::Error) -> ImportStoreError {
    ImportStoreError::Unavailable
}
