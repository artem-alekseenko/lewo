//! PostgreSQL revalidation of L2 (ADR 0003 section 8, FM-012).
//!
//! Every statement runs in the activation transaction of the `lewo_knowledge_import`
//! pool, so `now()` is the activation time and nothing is visible before the switch
//! commits.

use std::collections::HashMap;

use async_trait::async_trait;
use sqlx::{Postgres, Transaction};

use super::wiktextract::mapping::WIKTEXTRACT_MAPPING_RULE;
use super::wiktionary_source::attribution_url;
use crate::application::activate_version::ActivationStoreError;
use crate::application::combine::KNOWLEDGE_COMBINING_RULE;
use crate::application::import_snapshot::VersionLabel;
use crate::application::revalidate::{
    ConfirmedLexeme, ConfirmedSense, RevalidationSession, SnapshotConcept, StoredEntry,
    StoredLexeme,
};
use crate::domain::lexeme::LexemeId;
use crate::domain::normalization::LEXEME_NORMALIZATION_RULE;
use crate::domain::provenance::{Derivation, RuleVersion, SourceId, SourceVersionId};
use crate::domain::sense::SenseId;

const DELETE_WITHDRAWN_SQL: &str = "\
DELETE FROM knowledge.senses AS s
WHERE s.status = 'withdrawn'
  AND NOT EXISTS (SELECT 1 FROM knowledge.sense_references AS r WHERE r.sense_id = s.sense_id)";

/// `pairs` holds, for each headword and category of a stored concept whose key the new
/// version `$2` dropped, every (dropped key, added key) with an equal translation. The
/// pair is followed only when it is the single one for both keys. The key is the whole
/// content of a concept, so a followed concept gets a new retrieval time here, and
/// [`CONFIRM_PARENTS_SQL`] keeps it.
const FOLLOW_EDITED_SQL: &str = "\
WITH versions AS (
    SELECT source_version_id AS old_id, pg_catalog.encode($2::bytea, 'hex')::uuid AS new_id
    FROM knowledge.source_versions
    WHERE source_id = $1 AND status = 'active'
), words AS (
    SELECT DISTINCT v.old_id, v.new_id, o.lookup_key, o.pos
    FROM versions AS v
    JOIN knowledge.concepts AS c ON c.source_id = $1
    JOIN knowledge.l0_entry_senses AS o
      ON o.source_version_id = v.old_id AND o.concept_key = c.concept_key AND o.lang = 'en'
    WHERE NOT EXISTS (
        SELECT 1 FROM knowledge.l0_entry_senses AS k
        WHERE k.source_version_id = v.new_id AND k.concept_key = c.concept_key)
), pairs AS (
    SELECT DISTINCT o.concept_key AS old_key, n.concept_key AS new_key
    FROM words AS w
    JOIN knowledge.l0_entry_senses AS o
      ON o.source_version_id = w.old_id AND o.lang = 'en'
     AND o.lookup_key = w.lookup_key AND o.pos = w.pos
    JOIN knowledge.l0_entry_senses AS n
      ON n.source_version_id = w.new_id AND n.lang = 'en'
     AND n.lookup_key = w.lookup_key AND n.pos = w.pos
    WHERE NOT EXISTS (
        SELECT 1 FROM knowledge.l0_entry_senses AS k
        WHERE k.source_version_id = w.new_id AND k.concept_key = o.concept_key)
      AND NOT EXISTS (
        SELECT 1 FROM knowledge.l0_entry_senses AS k
        WHERE k.source_version_id = w.old_id AND k.concept_key = n.concept_key)
      AND EXISTS (
        SELECT 1
        FROM knowledge.l0_translations AS a
        JOIN knowledge.l0_translations AS b
          ON b.source_version_id = w.new_id AND b.concept_key = n.concept_key
         AND b.lang = a.lang AND b.lookup_key = a.lookup_key
        WHERE a.source_version_id = w.old_id AND a.concept_key = o.concept_key)
), counted AS (
    SELECT old_key, new_key,
           count(*) OVER (PARTITION BY old_key) AS new_keys,
           count(*) OVER (PARTITION BY new_key) AS old_keys
    FROM pairs
), changed AS (
    UPDATE knowledge.concepts AS c
    SET concept_key = p.new_key
    FROM counted AS p
    WHERE c.source_id = $1 AND c.concept_key = p.old_key AND p.new_keys = 1 AND p.old_keys = 1
      AND NOT EXISTS (
        SELECT 1 FROM knowledge.concepts AS k
        WHERE k.source_id = $1 AND k.concept_key = p.new_key)
    RETURNING c.concept_id
)
UPDATE knowledge.provenance_entries AS e
SET retrieved_at = pg_catalog.now()
FROM changed
WHERE e.record_kind = 'concept' AND e.record_id = changed.concept_id AND e.source_id = $1";

const LEXEMES_SQL: &str = "\
SELECT pg_catalog.uuid_send(lexeme_id), lang, normalized_form, display_form, search_key
FROM knowledge.lexemes
WHERE lexeme_id > pg_catalog.encode($1::bytea, 'hex')::uuid
ORDER BY lexeme_id
LIMIT $2";

const LEXEME_SENSES_SQL: &str = "\
SELECT pg_catalog.uuid_send(s.lexeme_id), pg_catalog.uuid_send(s.sense_id), c.concept_key,
       s.gloss, p.attribution_url
FROM knowledge.senses AS s
JOIN knowledge.concepts AS c ON c.concept_id = s.concept_id AND c.source_id = $1
JOIN knowledge.provenance_entries AS p
  ON p.record_kind = 'sense' AND p.record_id = s.sense_id AND p.source_id = $1
WHERE s.lexeme_id = ANY (ARRAY(
    SELECT pg_catalog.encode(b, 'hex')::uuid FROM UNNEST($2::bytea[]) AS b))
ORDER BY s.sense_id";

const SNAPSHOT_HEADS_SQL: &str = "\
SELECT concept_key, lang, display_form, gloss
FROM knowledge.l0_entry_senses
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY ($2::text[]) AND lang = 'en'
ORDER BY concept_key, sense_key";

/// A derived translation carries its rule and Cyrillic form (020 FR-008).
const SNAPSHOT_TRANSLATIONS_SQL: &str = "\
SELECT concept_key, lang, display_form, derivation, derived_from
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY ($2::text[])
ORDER BY concept_key, lang, lookup_key";

/// A new display form is new content of the lexeme, so its entry is new as well.
const UPDATE_LEXEMES_SQL: &str = "\
WITH changed AS (
    UPDATE knowledge.lexemes AS l
    SET display_form = r.display_form
    FROM UNNEST($2::bytea[], $3::text[]) AS r (id, display_form)
    WHERE l.lexeme_id = pg_catalog.encode(r.id, 'hex')::uuid
    RETURNING l.lexeme_id
)
UPDATE knowledge.provenance_entries AS e
SET retrieved_at = pg_catalog.now()
FROM changed
WHERE e.record_kind = 'lexeme' AND e.record_id = changed.lexeme_id AND e.source_id = $1";

/// The search key is derived from the stored normalized form, so it is no new content
/// and keeps the provenance (feature 020 FR-004).
const UPDATE_SEARCH_KEYS_SQL: &str = "\
UPDATE knowledge.lexemes AS l
SET search_key = r.search_key
FROM UNNEST($1::bytea[], $2::text[]) AS r (id, search_key)
WHERE l.lexeme_id = pg_catalog.encode(r.id, 'hex')::uuid";

const UPDATE_GLOSSES_SQL: &str = "\
UPDATE knowledge.senses AS s
SET gloss = r.gloss
FROM UNNEST($1::bytea[], $2::text[]) AS r (id, gloss)
WHERE s.sense_id = pg_catalog.encode(r.id, 'hex')::uuid AND s.gloss <> r.gloss";

/// Moves sense entries to the new version `$1`. An entry with unchanged content,
/// licence, declaration, rules and derivation keeps its retrieval time. The derivation
/// is set from the new version, so a sense gains or loses the mark (020 FR-008).
const CONFIRM_SENSES_SQL: &str = "\
UPDATE knowledge.provenance_entries AS e
SET source_version_id = v.source_version_id,
    declaration_version = v.declaration_version,
    licence_spdx = d.licence_spdx,
    attribution_url = r.url,
    normalization_rule_version = $5,
    mapping_rule_version = $6,
    combining_rule_version = $7,
    derivation = r.derivation,
    derived_from = r.derived_from,
    retrieved_at = CASE
        WHEN r.changed
          OR (e.declaration_version, e.licence_spdx, e.normalization_rule_version,
              e.mapping_rule_version, e.combining_rule_version, e.derivation,
              e.derived_from)
             IS DISTINCT FROM
             (v.declaration_version, d.licence_spdx, $5, $6, $7, r.derivation,
              r.derived_from)
        THEN pg_catalog.now() ELSE e.retrieved_at END
FROM UNNEST($2::bytea[], $3::text[], $4::boolean[], $8::text[], $9::text[])
         AS r (id, url, changed, derivation, derived_from),
     knowledge.source_versions AS v
JOIN knowledge.source_declarations AS d
  ON d.source_id = v.source_id AND d.declaration_version = v.declaration_version
WHERE v.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND e.record_kind = 'sense' AND e.source_id = v.source_id
  AND e.record_id = pg_catalog.encode(r.id, 'hex')::uuid";

/// Moves the entries of record kind `$3` (`concept` or `lexeme`) that have a confirmed
/// sense. The stored attribution URL is kept while one of those senses still has it.
/// An entry whose record content changed already has its new retrieval time from
/// [`FOLLOW_EDITED_SQL`] or [`UPDATE_LEXEMES_SQL`].
const CONFIRM_PARENTS_SQL: &str = "\
UPDATE knowledge.provenance_entries AS e
SET source_version_id = n.source_version_id,
    declaration_version = n.declaration_version,
    licence_spdx = n.licence_spdx,
    attribution_url = n.attribution_url,
    normalization_rule_version = n.normalization_rule_version,
    mapping_rule_version = n.mapping_rule_version,
    combining_rule_version = n.combining_rule_version,
    retrieved_at = CASE
        WHEN (e.declaration_version, e.licence_spdx, e.attribution_url,
              e.normalization_rule_version, e.mapping_rule_version, e.combining_rule_version)
             IS DISTINCT FROM
             (n.declaration_version, n.licence_spdx, n.attribution_url,
              n.normalization_rule_version, n.mapping_rule_version, n.combining_rule_version)
        THEN pg_catalog.now() ELSE e.retrieved_at END
FROM (
    SELECT DISTINCT ON (o.record_id) o.record_id AS parent_id, p.*
    FROM knowledge.provenance_entries AS p
    JOIN knowledge.senses AS s ON s.sense_id = p.record_id
    JOIN knowledge.provenance_entries AS o
      ON o.record_kind = $3 AND o.source_id = p.source_id
     AND o.record_id = CASE $3 WHEN 'lexeme' THEN s.lexeme_id ELSE s.concept_id END
    WHERE p.record_kind = 'sense' AND p.source_id = $1
      AND p.source_version_id = pg_catalog.encode($2::bytea, 'hex')::uuid
    ORDER BY o.record_id, (p.attribution_url = o.attribution_url) DESC, p.attribution_url
) AS n
WHERE e.record_kind = $3 AND e.source_id = $1 AND e.record_id = n.parent_id";

const DELETE_STALE_ENTRIES_SQL: &str = "\
DELETE FROM knowledge.provenance_entries
WHERE source_id = $1
  AND source_version_id <> pg_catalog.encode($2::bytea, 'hex')::uuid";

const WITHDRAW_SQL: &str = "\
UPDATE knowledge.senses AS s
SET status = 'withdrawn'
WHERE s.status = 'candidate'
  AND NOT EXISTS (
    SELECT 1 FROM knowledge.provenance_entries AS p
    WHERE p.record_kind = 'sense' AND p.record_id = s.sense_id)";

const DELETE_LEXEMES_SQL: &str = "\
DELETE FROM knowledge.lexemes AS l
WHERE NOT EXISTS (SELECT 1 FROM knowledge.senses AS s WHERE s.lexeme_id = l.lexeme_id)
  AND NOT EXISTS (
    SELECT 1 FROM knowledge.provenance_entries AS p
    WHERE p.record_kind = 'lexeme' AND p.record_id = l.lexeme_id)";

const DELETE_CONCEPTS_SQL: &str = "\
DELETE FROM knowledge.concepts AS c
WHERE NOT EXISTS (SELECT 1 FROM knowledge.senses AS s WHERE s.concept_id = c.concept_id)
  AND NOT EXISTS (
    SELECT 1 FROM knowledge.provenance_entries AS p
    WHERE p.record_kind = 'concept' AND p.record_id = c.concept_id)";

/// lexeme, lang, normalized form, display form, search key.
type LexemeRow = (Vec<u8>, String, String, String, Option<String>);

/// concept key, lang, display form, derivation rule, derived-from form.
type TranslationRow = (String, String, String, Option<String>, Option<String>);

/// The activation transaction of one `imported` version.
pub(super) struct PgActivationSession {
    pub(super) transaction: Transaction<'static, Postgres>,
    pub(super) source_id: SourceId,
    pub(super) version_id: SourceVersionId,
    pub(super) label: VersionLabel,
}

#[async_trait]
impl RevalidationSession for PgActivationSession {
    async fn delete_unreferenced_withdrawn(&mut self) -> Result<(), ActivationStoreError> {
        sqlx::query(DELETE_WITHDRAWN_SQL)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn follow_edited_concepts(&mut self) -> Result<(), ActivationStoreError> {
        sqlx::query(FOLLOW_EDITED_SQL)
            .bind(self.source_id.as_str())
            .bind(self.version_id.as_bytes().as_slice())
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn lexemes_after(
        &mut self,
        after: LexemeId,
        limit: u32,
    ) -> Result<Vec<StoredLexeme>, ActivationStoreError> {
        let rows: Vec<LexemeRow> = sqlx::query_as(LEXEMES_SQL)
            .bind(after.as_bytes().as_slice())
            .bind(i64::from(limit))
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        let ids: Vec<&[u8]> = rows.iter().map(|row| row.0.as_slice()).collect();
        let entries: Vec<(Vec<u8>, Vec<u8>, String, String, String)> =
            sqlx::query_as(LEXEME_SENSES_SQL)
                .bind(self.source_id.as_str())
                .bind(ids)
                .fetch_all(&mut *self.transaction)
                .await
                .map_err(unavailable)?;
        let mut senses: HashMap<Vec<u8>, Vec<StoredEntry>> = HashMap::new();
        for (lexeme_id, sense_id, concept_key, gloss, attribution_url) in entries {
            senses.entry(lexeme_id).or_default().push(StoredEntry {
                sense_id: SenseId::from_bytes(uuid_bytes(sense_id)?),
                concept_key,
                gloss,
                attribution_url,
            });
        }
        rows.into_iter()
            .map(
                |(id, language, normalized_form, display_form, search_key)| {
                    Ok(StoredLexeme {
                        senses: senses.remove(&id).unwrap_or_default(),
                        lexeme_id: LexemeId::from_bytes(uuid_bytes(id)?),
                        language,
                        normalized_form,
                        display_form,
                        search_key,
                    })
                },
            )
            .collect()
    }

    async fn snapshot_concepts(
        &mut self,
        keys: &[&str],
    ) -> Result<HashMap<String, SnapshotConcept>, ActivationStoreError> {
        let heads: Vec<(String, String, String, String)> = sqlx::query_as(SNAPSHOT_HEADS_SQL)
            .bind(self.version_id.as_bytes().as_slice())
            .bind(keys)
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        let translations: Vec<TranslationRow> = sqlx::query_as(SNAPSHOT_TRANSLATIONS_SQL)
            .bind(self.version_id.as_bytes().as_slice())
            .bind(keys)
            .fetch_all(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        let mut concepts: HashMap<String, SnapshotConcept> = HashMap::new();
        for (key, language, title, gloss) in heads {
            let url = attribution_url(&title).map_err(|_| ActivationStoreError::Unavailable)?;
            let concept = concepts.entry(key).or_default();
            concept.glosses.push((gloss, url.as_str().to_owned()));
            concept.forms.push((language, title, None));
        }
        for (key, language, form, rule, derived_from) in translations {
            let derivation = match (rule, derived_from) {
                (None, None) => None,
                (Some(rule), Some(derived_from)) => Some(Derivation {
                    rule: RuleVersion::parse(&rule)
                        .map_err(|_| ActivationStoreError::Unavailable)?,
                    derived_from,
                }),
                _ => return Err(ActivationStoreError::Unavailable),
            };
            concepts
                .entry(key)
                .or_default()
                .forms
                .push((language, form, derivation));
        }
        Ok(concepts)
    }

    async fn confirm(&mut self, lexemes: &[ConfirmedLexeme]) -> Result<(), ActivationStoreError> {
        let (ids, forms): (Vec<&[u8]>, Vec<&str>) = lexemes
            .iter()
            .filter_map(|lexeme| {
                let form = lexeme.new_display_form.as_deref()?;
                Some((lexeme.lexeme_id.as_bytes().as_slice(), form))
            })
            .unzip();
        sqlx::query(UPDATE_LEXEMES_SQL)
            .bind(self.source_id.as_str())
            .bind(ids)
            .bind(forms)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;

        let senses: Vec<&ConfirmedSense> = lexemes.iter().flat_map(|l| &l.senses).collect();
        let ids: Vec<&[u8]> = senses
            .iter()
            .map(|sense| sense.sense_id.as_bytes().as_slice())
            .collect();
        let glosses: Vec<&str> = senses.iter().map(|sense| sense.gloss.as_str()).collect();
        sqlx::query(UPDATE_GLOSSES_SQL)
            .bind(&ids)
            .bind(glosses)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        let urls: Vec<&str> = senses.iter().map(|s| s.attribution_url.as_str()).collect();
        let changed: Vec<bool> = senses.iter().map(|sense| sense.changed).collect();
        let (rules, derived_from): (Vec<Option<&str>>, Vec<Option<&str>>) = senses
            .iter()
            .map(|sense| match &sense.derivation {
                Some(d) => (Some(d.rule.as_str()), Some(d.derived_from.as_str())),
                None => (None, None),
            })
            .unzip();
        sqlx::query(CONFIRM_SENSES_SQL)
            .bind(self.version_id.as_bytes().as_slice())
            .bind(&ids)
            .bind(urls)
            .bind(changed)
            .bind(LEXEME_NORMALIZATION_RULE)
            .bind(WIKTEXTRACT_MAPPING_RULE)
            .bind(KNOWLEDGE_COMBINING_RULE)
            .bind(rules)
            .bind(derived_from)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn store_search_keys(
        &mut self,
        keys: &[(LexemeId, String)],
    ) -> Result<(), ActivationStoreError> {
        let (ids, keys): (Vec<&[u8]>, Vec<&str>) = keys
            .iter()
            .map(|(id, key)| (id.as_bytes().as_slice(), key.as_str()))
            .unzip();
        sqlx::query(UPDATE_SEARCH_KEYS_SQL)
            .bind(ids)
            .bind(keys)
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn remove_unconfirmed(&mut self) -> Result<(), ActivationStoreError> {
        for kind in ["concept", "lexeme"] {
            sqlx::query(CONFIRM_PARENTS_SQL)
                .bind(self.source_id.as_str())
                .bind(self.version_id.as_bytes().as_slice())
                .bind(kind)
                .execute(&mut *self.transaction)
                .await
                .map_err(unavailable)?;
        }
        sqlx::query(DELETE_STALE_ENTRIES_SQL)
            .bind(self.source_id.as_str())
            .bind(self.version_id.as_bytes().as_slice())
            .execute(&mut *self.transaction)
            .await
            .map_err(unavailable)?;
        for sql in [WITHDRAW_SQL, DELETE_LEXEMES_SQL, DELETE_CONCEPTS_SQL] {
            sqlx::query(sql)
                .execute(&mut *self.transaction)
                .await
                .map_err(unavailable)?;
        }
        Ok(())
    }
}

fn uuid_bytes(bytes: Vec<u8>) -> Result<[u8; 16], ActivationStoreError> {
    bytes
        .try_into()
        .map_err(|_| ActivationStoreError::Unavailable)
}

fn unavailable(_: sqlx::Error) -> ActivationStoreError {
    ActivationStoreError::Unavailable
}
