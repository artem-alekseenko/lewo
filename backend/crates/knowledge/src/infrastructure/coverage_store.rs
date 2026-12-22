//! PostgreSQL reads of the coverage report (feature 020 FR-019, data-model.md
//! "Coverage report").
//!
//! One read-only snapshot on the `lewo_knowledge_import` pool: the currency query
//! of [`super::frequency_store`] (FR-017) names the current build, whose version is
//! the active one; then the first positioned units of that build with the concepts
//! of their English senses, the rows of those concepts in the report languages,
//! their meaning ranks and their Serbian forms. Counting is done by
//! [`crate::application::coverage`].

use sqlx::PgPool;

use super::frequency_store::{READ_ONLY_SNAPSHOT_SQL, current_build, store_error};
use crate::application::build_queue::QueueReadError;
use crate::application::coverage::{CoverageData, CoverageUnit, SerbianForm, serbian_languages};
use crate::domain::language::LanguageTag;

/// Positioned units in queue order, with whether the unit has an English sense
/// and the distinct concepts of its English senses. English match and search
/// keys are equal, so the unit key matches the sense key. The unit key is
/// compared in the collation of the L0 column (`queue_units.lookup_key` is
/// `"C"`), so `l0_entry_senses_lookup_idx` serves the match; both collations are
/// deterministic, so equality is unchanged (feature 021 FR-006).
const UNITS_SQL: &str = "\
SELECT u.lookup_key,
       EXISTS (SELECT 1 FROM knowledge.l0_entry_senses s
               WHERE s.source_version_id = u.source_version_id
                 AND s.lang = 'en'
                 AND s.lookup_key = u.lookup_key COLLATE pg_catalog.\"default\"),
       COALESCE((SELECT array_agg(DISTINCT s.concept_key)
                 FROM knowledge.l0_entry_senses s
                 WHERE s.source_version_id = u.source_version_id
                   AND s.lang = 'en'
                   AND s.lookup_key = u.lookup_key COLLATE pg_catalog.\"default\"
                   AND s.concept_key IS NOT NULL), '{}')
FROM knowledge.queue_units u
WHERE u.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND u.position IS NOT NULL
ORDER BY u.position
LIMIT $2";

/// One row per filled cell: whether every row of the cell is derived.
const CELLS_SQL: &str = "\
SELECT concept_key, lang, bool_and(derivation IS NOT NULL)
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY($2::text[]) AND lang = ANY($3::text[])
GROUP BY concept_key, lang";

const RANKED_SQL: &str = "\
SELECT concept_key
FROM knowledge.meaning_ranks
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND prefix_rank IS NOT NULL AND concept_key = ANY($2::text[])";

/// Serbian rows with their rule 2 search key, which is the match key where none
/// is stored.
const SERBIAN_SQL: &str = r#"
SELECT concept_key, lang, display_form, COALESCE(search_key, lookup_key), variant_tags,
       derivation IS NOT NULL
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY($2::text[]) AND lang = ANY($3::text[])
ORDER BY concept_key, lang, lookup_key COLLATE "C""#;

/// Concept key, language, display form, search key, variant tags, derived.
type SerbianRow = (String, String, String, String, Vec<String>, bool);

/// Coverage reads over the operator import pool.
#[derive(Debug, Clone)]
pub struct PgCoverageStore {
    pool: PgPool,
}

impl PgCoverageStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Reads the first `top` units of the current build and the rows of their
    /// meanings in `languages`, or the reason no current build exists (FR-017).
    pub async fn read_coverage(
        &self,
        top: u32,
        languages: &[LanguageTag],
    ) -> Result<CoverageData, QueueReadError> {
        let mut transaction = self.pool.begin().await.map_err(store_error)?;
        sqlx::query(READ_ONLY_SNAPSHOT_SQL)
            .execute(&mut *transaction)
            .await
            .map_err(store_error)?;
        let version = current_build(&mut transaction)
            .await?
            .map_err(QueueReadError::Stale)?;
        let version = version.as_bytes().as_slice();
        let units: Vec<(String, bool, Vec<String>)> = sqlx::query_as(UNITS_SQL)
            .bind(version)
            .bind(i64::from(top))
            .fetch_all(&mut *transaction)
            .await
            .map_err(store_error)?;
        let concepts: Vec<&str> = units
            .iter()
            .flat_map(|(_, _, meanings)| meanings.iter().map(String::as_str))
            .collect();
        let tags: Vec<&str> = languages.iter().map(LanguageTag::as_str).collect();
        let serbian = serbian_languages(languages);
        let serbian: Vec<&str> = serbian.iter().map(LanguageTag::as_str).collect();

        let cells: Vec<(String, String, bool)> = sqlx::query_as(CELLS_SQL)
            .bind(version)
            .bind(&concepts)
            .bind(&tags)
            .fetch_all(&mut *transaction)
            .await
            .map_err(store_error)?;
        let ranked: Vec<String> = sqlx::query_scalar(RANKED_SQL)
            .bind(version)
            .bind(&concepts)
            .fetch_all(&mut *transaction)
            .await
            .map_err(store_error)?;
        let forms: Vec<SerbianRow> = sqlx::query_as(SERBIAN_SQL)
            .bind(version)
            .bind(&concepts)
            .bind(&serbian)
            .fetch_all(&mut *transaction)
            .await
            .map_err(store_error)?;
        transaction.commit().await.map_err(store_error)?;

        let mut data = CoverageData::default();
        for (concept, language, derived_only) in cells {
            data.meanings
                .entry(concept)
                .or_default()
                .languages
                .insert(language, derived_only);
        }
        for concept in ranked {
            data.meanings.entry(concept).or_default().ranked = true;
        }
        for (concept, language, display_form, search_key, variant_tags, derived) in forms {
            data.meanings
                .entry(concept)
                .or_default()
                .serbian_forms
                .push(SerbianForm {
                    language,
                    display_form,
                    search_key,
                    variant_tags,
                    derived,
                });
        }
        data.units = units
            .into_iter()
            .map(|(key, english_sense, meanings)| CoverageUnit {
                key,
                english_sense,
                meanings,
            })
            .collect();
        Ok(data)
    }
}
