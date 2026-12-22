//! PostgreSQL adapter of the lookup store ports (research R6, ADR 0003 sections 3
//! and 7, FM-013).
//!
//! The write session is one transaction that first takes a transaction-scoped
//! advisory lock on (language, lookup key), so concurrent misses of one key are
//! serialized. L2 writes go through [`PgKnowledgeRepository`]; the L1 record holds
//! no user identifier. Times come from PostgreSQL `now()`.
//!
//! A version activation revalidates L2 and switches the version in one commit
//! (FM-012). So a read uses one snapshot for all of its statements, and a write
//! session waits for a running activation and stores only answers of active versions.

use std::collections::BTreeMap;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use super::frequency_store::current_build;
use super::knowledge_repository::{PgKnowledgeRepository, unavailable};
use super::l0_repository::ACTIVATION_LOCK;
use super::wiktionary_source::WIKTIONARY_SOURCE_ID;
use crate::application::data_sources::{ActiveSourceStore, SourceSummary};
use crate::application::ports::store::{
    ConceptSenseStore, KnowledgeStoreError, LexemeRecord, LookupRecord, LookupSession, LookupStore,
    SourceQuery, StoredSense,
};
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::LexemeId;
use crate::domain::normalization::NormalizedForm;
use crate::domain::provenance::{Licence, ProvenanceEntry, SourceId};
use crate::domain::sense::{Gloss, SenseId};

const BEGIN_SNAPSHOT_SQL: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY";

const SHARE_ACTIVATION_LOCK_SQL: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock_shared(pg_catalog.hashtextextended($1, 0))";

const LOCK_SQL: &str = "\
SELECT pg_catalog.pg_advisory_xact_lock(
    pg_catalog.hashtextextended('knowledge.lookup:' || $1 || ':' || $2, 0))";

const NOW_SQL: &str = "SELECT (extract(epoch FROM now()) * 1000000)::bigint";

/// Whether the L1 records of one source at its active version, together, cover
/// every language in `$4`.
const SOURCE_ANSWERED_SQL: &str = "\
SELECT NOT EXISTS (
    SELECT wanted FROM unnest($4::text[]) AS wanted
    EXCEPT
    SELECT asked
    FROM knowledge.lookup_records AS r
    JOIN knowledge.source_versions AS v ON v.source_version_id = r.source_version_id
    CROSS JOIN LATERAL unnest(r.requested_langs) AS asked
    WHERE v.status = 'active' AND v.source_id = $1 AND r.lang = $2 AND r.lookup_key = $3)";

/// Inserts nothing when the source version is not active.
const INSERT_LOOKUP_RECORD_SQL: &str = "\
INSERT INTO knowledge.lookup_records
    (lookup_record_id, source_version_id, lang, lookup_key, requested_langs, outcome,
     created_at)
SELECT pg_catalog.uuidv7(), v.source_version_id, $2, $3, $4::text[], $5, now()
FROM knowledge.source_versions AS v
WHERE v.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND v.status = 'active'";

/// Active versions with the declaration they were imported under (FR-020).
const ACTIVE_SOURCES_SQL: &str = "\
SELECT d.source_id, d.source_name, v.version_label,
       (extract(epoch FROM v.activated_at) * 1000000)::bigint,
       d.licence_spdx, d.licence_url, d.attribution_change_notice
FROM knowledge.source_versions AS v
JOIN knowledge.source_declarations AS d
  ON d.source_id = v.source_id AND d.declaration_version = v.declaration_version
WHERE v.status = 'active'";

/// Loaded frequency sources in the shape of [`ACTIVE_SOURCES_SQL`], the import time
/// standing for the activation time (feature 020 FR-020).
const FREQUENCY_SOURCES_SQL: &str = "\
SELECT source_id, source_name, version_label,
       (extract(epoch FROM imported_at) * 1000000)::bigint,
       licence_spdx, licence_url, change_notice
FROM knowledge.frequency_sources
ORDER BY source_id";

/// Prefix ranks of the concepts `$3` that belong to the English word `$2` in the
/// build `$1` (data-model.md "Order of meanings in lookup"). Read by concept key.
const MEANING_RANKS_SQL: &str = "\
SELECT concept_key, prefix_rank
FROM knowledge.meaning_ranks
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY($3::text[]) AND english_key = $2 AND prefix_rank IS NOT NULL";

/// (source id, name, version label, activated at, licence, licence URL, change notice).
type ActiveSourceRow = (String, String, String, i64, String, String, String);

/// Lookup store over the runtime `lewo_knowledge` pool.
#[derive(Debug, Clone)]
pub struct PgLookupStore {
    pool: PgPool,
}

impl PgLookupStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// A read transaction whose statements all see the same commits.
async fn snapshot(pool: &PgPool) -> Result<Transaction<'static, Postgres>, KnowledgeStoreError> {
    pool.begin_with(BEGIN_SNAPSHOT_SQL)
        .await
        .map_err(unavailable)
}

/// Senses of the key and every sense of the concepts they belong to.
async fn read_key(
    conn: &mut PgConnection,
    language: &LanguageTag,
    form: &NormalizedForm,
) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
    let repository = PgKnowledgeRepository;
    let hits = repository
        .senses_by_lookup_key(conn, language, form)
        .await?;
    let mut concepts: Vec<ConceptId> = hits.iter().map(|sense| sense.concept_id).collect();
    concepts.sort_unstable();
    concepts.dedup();
    let mut senses = Vec::new();
    for concept_id in concepts {
        senses.extend(repository.senses_by_concept(conn, concept_id).await?);
    }
    Ok(senses)
}

/// Sources of `queries` whose active-version L1 records cover their languages.
async fn answered(
    conn: &mut PgConnection,
    language: &LanguageTag,
    lookup_key: &str,
    queries: &[SourceQuery],
) -> Result<Vec<SourceId>, KnowledgeStoreError> {
    let mut sources = Vec::new();
    for query in queries {
        let covered: bool = sqlx::query_scalar(SOURCE_ANSWERED_SQL)
            .bind(query.source_id.as_str())
            .bind(language.as_str())
            .bind(lookup_key)
            .bind(tags(&query.languages))
            .fetch_one(&mut *conn)
            .await
            .map_err(unavailable)?;
        if covered {
            sources.push(query.source_id.clone());
        }
    }
    Ok(sources)
}

fn tags(languages: &[LanguageTag]) -> Vec<&str> {
    languages.iter().map(LanguageTag::as_str).collect()
}

#[async_trait]
impl ConceptSenseStore for PgLookupStore {
    async fn senses_of_concept(
        &self,
        concept_id: ConceptId,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
        let mut conn = snapshot(&self.pool).await?;
        PgKnowledgeRepository
            .senses_by_concept(&mut conn, concept_id)
            .await
    }
}

/// Source summaries of the rows of `sql`, each shaped as [`ActiveSourceRow`].
async fn source_summaries(
    pool: &PgPool,
    sql: &'static str,
) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
    let rows: Vec<ActiveSourceRow> = sqlx::query_as(sql)
        .fetch_all(pool)
        .await
        .map_err(unavailable)?;
    rows.into_iter()
        .map(
            |(id, source_name, label, activated_at, licence, licence_url, change_notice)| {
                let invalid = |_| KnowledgeStoreError::InvalidStoredRow;
                Ok(SourceSummary {
                    source_id: SourceId::parse(&id).map_err(invalid)?,
                    source_name,
                    active_version_label: label,
                    activated_at: ServerInstant::from_unix_micros(activated_at),
                    licence: Licence::parse(&licence).map_err(invalid)?,
                    licence_url,
                    change_notice,
                })
            },
        )
        .collect()
}

#[async_trait]
impl ActiveSourceStore for PgLookupStore {
    async fn active_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        source_summaries(&self.pool, ACTIVE_SOURCES_SQL).await
    }

    async fn frequency_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        source_summaries(&self.pool, FREQUENCY_SOURCES_SQL).await
    }
}

#[async_trait]
impl LookupStore for PgLookupStore {
    async fn read(
        &self,
        language: &LanguageTag,
        form: &NormalizedForm,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
        let mut conn = snapshot(&self.pool).await?;
        read_key(&mut conn, language, form).await
    }

    async fn answered_sources(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
        queries: &[SourceQuery],
    ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        answered(&mut conn, language, lookup_key, queries).await
    }

    async fn begin(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
    ) -> Result<Box<dyn LookupSession>, KnowledgeStoreError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query(SHARE_ACTIVATION_LOCK_SQL)
            .bind(ACTIVATION_LOCK)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        sqlx::query(LOCK_SQL)
            .bind(language.as_str())
            .bind(lookup_key)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let now: i64 = sqlx::query_scalar(NOW_SQL)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        Ok(Box::new(PgLookupSession {
            tx,
            now: ServerInstant::from_unix_micros(now),
        }))
    }

    async fn meaning_ranks(
        &self,
        english_key: &str,
        senses: &[StoredSense],
    ) -> Result<BTreeMap<ConceptId, u32>, KnowledgeStoreError> {
        // Builds rank concepts of the dictionary source only.
        let concepts: BTreeMap<&str, ConceptId> = senses
            .iter()
            .filter(|sense| sense.concept_source_id.as_str() == WIKTIONARY_SOURCE_ID)
            .map(|sense| (sense.concept_key.as_str(), sense.concept_id))
            .collect();
        if concepts.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut conn = snapshot(&self.pool).await?;
        let current = current_build(&mut conn)
            .await
            .map_err(|_| KnowledgeStoreError::Unavailable)?;
        let Ok(version) = current else {
            return Ok(BTreeMap::new());
        };
        let keys: Vec<&str> = concepts.keys().copied().collect();
        let rows: Vec<(String, i32)> = sqlx::query_as(MEANING_RANKS_SQL)
            .bind(version.as_bytes().as_slice())
            .bind(english_key)
            .bind(keys)
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        rows.into_iter()
            .filter_map(|(key, rank)| {
                let concept_id = *concepts.get(key.as_str())?;
                Some(
                    u32::try_from(rank)
                        .map(|rank| (concept_id, rank))
                        .map_err(|_| KnowledgeStoreError::InvalidStoredRow),
                )
            })
            .collect()
    }
}

/// One lookup transaction holding the advisory lock of its key.
struct PgLookupSession {
    tx: Transaction<'static, Postgres>,
    now: ServerInstant,
}

#[async_trait]
impl LookupSession for PgLookupSession {
    fn now(&self) -> ServerInstant {
        self.now
    }

    async fn read(
        &mut self,
        language: &LanguageTag,
        form: &NormalizedForm,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
        read_key(&mut self.tx, language, form).await
    }

    async fn answered_sources(
        &mut self,
        language: &LanguageTag,
        lookup_key: &str,
        queries: &[SourceQuery],
    ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
        answered(&mut self.tx, language, lookup_key, queries).await
    }

    async fn upsert_concept(
        &mut self,
        source_id: &SourceId,
        concept_key: &str,
        provenance: &[ProvenanceEntry],
    ) -> Result<ConceptId, KnowledgeStoreError> {
        PgKnowledgeRepository
            .upsert_concept(&mut self.tx, source_id, concept_key, provenance)
            .await
    }

    async fn upsert_lexeme(
        &mut self,
        lexeme: LexemeRecord<'_>,
        provenance: &[ProvenanceEntry],
    ) -> Result<LexemeId, KnowledgeStoreError> {
        PgKnowledgeRepository
            .upsert_lexeme(&mut self.tx, lexeme, provenance)
            .await
    }

    async fn upsert_sense(
        &mut self,
        lexeme_id: LexemeId,
        concept_id: ConceptId,
        gloss: &Gloss,
        provenance: &[ProvenanceEntry],
    ) -> Result<SenseId, KnowledgeStoreError> {
        PgKnowledgeRepository
            .upsert_sense(&mut self.tx, lexeme_id, concept_id, gloss, provenance)
            .await
    }

    async fn record_lookup(&mut self, record: &LookupRecord) -> Result<(), KnowledgeStoreError> {
        let inserted = sqlx::query(INSERT_LOOKUP_RECORD_SQL)
            .bind(record.source_version_id.as_bytes().as_slice())
            .bind(record.language.as_str())
            .bind(record.lookup_key.as_str())
            .bind(tags(&record.requested_languages))
            .bind(record.outcome.as_str())
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        if inserted.rows_affected() == 0 {
            return Err(KnowledgeStoreError::SourceVersionReplaced);
        }
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
        self.tx.commit().await.map_err(unavailable)
    }

    async fn rollback(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
        self.tx.rollback().await.map_err(unavailable)
    }
}
