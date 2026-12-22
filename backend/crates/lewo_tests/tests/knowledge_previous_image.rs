//! Feature 020 rollback to the previous image (T003, FM-006, research R9).
//!
//! The 018 image must keep working on the 6008/6009 schema. Its L0 import, lexeme,
//! sense, provenance, lookup and activation statements are copied verbatim from commit
//! d59653e below, so later changes to the `knowledge` crate do not change what is
//! proven here. They run under their 018 roles on a database that already holds rows
//! of the new image: search keys, a derived Latin row with its derivation and a
//! frequency build. Every statement succeeds, no row is lost, and the new columns
//! keep their values; rows written by the previous image leave them empty.

use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};
use test_support::{IsolatedDatabase, PostgresTestEnv};

// ---------------------------------------------------------------------------------------
// Statements of the 018 image, copied verbatim from commit d59653e.
// ---------------------------------------------------------------------------------------

// backend/crates/knowledge/src/infrastructure/l0_repository.rs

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

const INSERT_ENTRY_SENSES_SQL: &str = "\
INSERT INTO knowledge.l0_entry_senses
    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss, concept_key,
     base_form)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.sense_key, r.lang, r.lookup_key,
       r.display_form, r.pos, r.gloss, r.concept_key, r.base_form
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::text[], $6::text[], $7::text[],
            $8::text[], $9::text[])
     AS r (sense_key, lang, lookup_key, display_form, pos, gloss, concept_key, base_form)
RETURNING lang";

const INSERT_TRANSLATIONS_SQL: &str = "\
INSERT INTO knowledge.l0_translations
    (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags,
     position)
SELECT pg_catalog.encode($1::bytea, 'hex')::uuid, r.concept_key, r.lang, r.lookup_key,
       r.display_form, pg_catalog.string_to_array(r.tags, ','), r.position
FROM UNNEST($2::text[], $3::text[], $4::text[], $5::text[], $6::text[], $7::int4[])
     AS r (concept_key, lang, lookup_key, display_form, tags, position)
ON CONFLICT DO NOTHING
RETURNING lang";

const ACTIVATION_LOCK: &str = "knowledge.activation";

const LOCK_ACTIVATION_SQL: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1, 0))";

const LOCK_VERSION_SQL: &str = "\
SELECT pg_catalog.uuid_send(source_version_id), status
FROM knowledge.source_versions
WHERE source_id = $1 AND version_label = $2
FOR UPDATE";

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

// backend/crates/knowledge/src/infrastructure/knowledge_repository.rs

const INSERT_LEXEME_SQL: &str = "\
INSERT INTO knowledge.lexemes
    (lexeme_id, lang, normalized_form, subject_type, lexical_category, display_form)
VALUES (pg_catalog.uuidv7(), $1, $2, $3, $4, $5)
ON CONFLICT ON CONSTRAINT lexemes_identity_key DO NOTHING
RETURNING pg_catalog.uuid_send(lexeme_id)";

const SELECT_LEXEME_SQL: &str = "\
SELECT pg_catalog.uuid_send(lexeme_id)
FROM knowledge.lexemes
WHERE lang = $1 AND normalized_form = $2 AND subject_type = $3
  AND lexical_category IS NOT DISTINCT FROM $4";

const INSERT_CONCEPT_SQL: &str = "\
INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
VALUES (pg_catalog.uuidv7(), $1, $2, 'candidate')
ON CONFLICT ON CONSTRAINT concepts_source_key_key DO NOTHING
RETURNING pg_catalog.uuid_send(concept_id)";

const SELECT_CONCEPT_SQL: &str = "\
SELECT pg_catalog.uuid_send(concept_id)
FROM knowledge.concepts
WHERE source_id = $1 AND concept_key = $2";

const UPSERT_SENSE_SQL: &str = "\
INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
VALUES (pg_catalog.uuidv7(), pg_catalog.encode($1::bytea, 'hex')::uuid,
        pg_catalog.encode($2::bytea, 'hex')::uuid, $3, 'candidate')
ON CONFLICT ON CONSTRAINT senses_lexeme_concept_key
DO UPDATE SET status = 'candidate'
RETURNING pg_catalog.uuid_send(sense_id)";

const UPSERT_PROVENANCE_SQL: &str = "\
INSERT INTO knowledge.provenance_entries
    (record_kind, record_id, source_id, declaration_version, source_version_id,
     licence_spdx, attribution_url, retrieved_at, normalization_rule_version,
     mapping_rule_version, combining_rule_version)
VALUES ($1, pg_catalog.encode($2::bytea, 'hex')::uuid, $3, $4,
        pg_catalog.encode($5::bytea, 'hex')::uuid, $6, $7,
        'epoch'::timestamptz + $8::bigint * interval '1 microsecond', $9, $10, $11)
ON CONFLICT ON CONSTRAINT provenance_entries_pkey DO UPDATE
SET declaration_version = EXCLUDED.declaration_version,
    source_version_id = EXCLUDED.source_version_id,
    licence_spdx = EXCLUDED.licence_spdx,
    attribution_url = EXCLUDED.attribution_url,
    retrieved_at = EXCLUDED.retrieved_at,
    normalization_rule_version = EXCLUDED.normalization_rule_version,
    mapping_rule_version = EXCLUDED.mapping_rule_version,
    combining_rule_version = EXCLUDED.combining_rule_version";

macro_rules! select_senses {
    () => {
        "\
SELECT pg_catalog.uuid_send(s.sense_id), pg_catalog.uuid_send(s.concept_id),
       pg_catalog.uuid_send(s.lexeme_id), s.gloss, s.status, c.source_id, c.concept_key,
       l.lang, l.normalized_form, l.display_form, l.subject_type, l.lexical_category
FROM knowledge.senses AS s
JOIN knowledge.lexemes AS l ON l.lexeme_id = s.lexeme_id
JOIN knowledge.concepts AS c ON c.concept_id = s.concept_id
"
    };
}

const SENSES_BY_FORM_SQL: &str = concat!(
    select_senses!(),
    "WHERE l.lang = $1 AND l.normalized_form = $2
ORDER BY s.sense_id"
);

const SENSES_BY_LANGUAGE_SQL: &str = concat!(
    select_senses!(),
    "WHERE l.lang = $1
ORDER BY s.sense_id"
);

const SENSES_BY_CONCEPT_SQL: &str = concat!(
    select_senses!(),
    "WHERE s.concept_id = pg_catalog.encode($1::bytea, 'hex')::uuid
ORDER BY s.sense_id"
);

const SENSE_PROVENANCE_SQL: &str = "\
SELECT pg_catalog.uuid_send(record_id), source_id, declaration_version,
       pg_catalog.uuid_send(source_version_id), licence_spdx, attribution_url,
       (extract(epoch FROM retrieved_at) * 1000000)::bigint, normalization_rule_version,
       mapping_rule_version, combining_rule_version
FROM knowledge.provenance_entries
WHERE record_kind = 'sense'
  AND record_id = ANY (ARRAY(
      SELECT pg_catalog.encode(b, 'hex')::uuid FROM UNNEST($1::bytea[]) AS b))
ORDER BY record_id, source_id";

// backend/crates/knowledge/src/infrastructure/lookup_store.rs

const BEGIN_SNAPSHOT_SQL: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY";

const SHARE_ACTIVATION_LOCK_SQL: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock_shared(pg_catalog.hashtextextended($1, 0))";

const LOCK_SQL: &str = "\
SELECT pg_catalog.pg_advisory_xact_lock(
    pg_catalog.hashtextextended('knowledge.lookup:' || $1 || ':' || $2, 0))";

const NOW_SQL: &str = "SELECT (extract(epoch FROM now()) * 1000000)::bigint";

const SOURCE_ANSWERED_SQL: &str = "\
SELECT NOT EXISTS (
    SELECT wanted FROM unnest($4::text[]) AS wanted
    EXCEPT
    SELECT asked
    FROM knowledge.lookup_records AS r
    JOIN knowledge.source_versions AS v ON v.source_version_id = r.source_version_id
    CROSS JOIN LATERAL unnest(r.requested_langs) AS asked
    WHERE v.status = 'active' AND v.source_id = $1 AND r.lang = $2 AND r.lookup_key = $3)";

const INSERT_LOOKUP_RECORD_SQL: &str = "\
INSERT INTO knowledge.lookup_records
    (lookup_record_id, source_version_id, lang, lookup_key, requested_langs, outcome,
     created_at)
SELECT pg_catalog.uuidv7(), v.source_version_id, $2, $3, $4::text[], $5, now()
FROM knowledge.source_versions AS v
WHERE v.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND v.status = 'active'";

const ACTIVE_SOURCES_SQL: &str = "\
SELECT d.source_id, d.source_name, v.version_label,
       (extract(epoch FROM v.activated_at) * 1000000)::bigint,
       d.licence_spdx, d.licence_url, d.attribution_change_notice
FROM knowledge.source_versions AS v
JOIN knowledge.source_declarations AS d
  ON d.source_id = v.source_id AND d.declaration_version = v.declaration_version
WHERE v.status = 'active'";

// backend/crates/knowledge/src/infrastructure/wiktionary_source.rs

const ACTIVE_VERSION_SQL: &str = "\
SELECT pg_catalog.uuid_send(source_version_id)
FROM knowledge.source_versions
WHERE source_id = $1 AND status = 'active'";

const SENSES_SQL: &str = "\
WITH hits AS (
    SELECT concept_key, display_form
    FROM knowledge.l0_entry_senses
    WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND lang = $2 AND lookup_key = $3 AND concept_key IS NOT NULL
    UNION ALL
    SELECT concept_key, display_form
    FROM knowledge.l0_translations
    WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND lang = $2 AND lookup_key = $3
)
SELECT concept_key, form, title, pos, gloss
FROM (
SELECT DISTINCT ON (h.concept_key)
       h.concept_key, h.display_form AS form, s.display_form AS title, s.pos, s.gloss,
       pg_catalog.split_part(s.sense_key, ':', 1)::bigint AS line,
       pg_catalog.substr(pg_catalog.split_part(s.sense_key, ':', 2), 2)::bigint AS idx
FROM hits AS h
JOIN knowledge.l0_entry_senses AS s
  ON s.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
 AND s.concept_key = h.concept_key
 AND s.lang = 'en'
ORDER BY h.concept_key, h.display_form, s.sense_key
) AS found
ORDER BY line, idx, concept_key";

const TRANSLATIONS_SQL: &str = "\
SELECT concept_key, lang, display_form
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY($2::text[])
  AND lang = ANY($3::text[])
ORDER BY concept_key, lang, position, lookup_key";

const BASE_FORMS_SQL: &str = "\
SELECT base_form
FROM knowledge.l0_entry_senses
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND lang = $2 AND lookup_key = $3 AND base_form IS NOT NULL
GROUP BY base_form
ORDER BY count(*) DESC, min(pg_catalog.split_part(sense_key, ':', 1)::bigint), base_form";

// backend/crates/knowledge/src/infrastructure/revalidation_store.rs

const DELETE_WITHDRAWN_SQL: &str = "\
DELETE FROM knowledge.senses AS s
WHERE s.status = 'withdrawn'
  AND NOT EXISTS (SELECT 1 FROM knowledge.sense_references AS r WHERE r.sense_id = s.sense_id)";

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
SELECT pg_catalog.uuid_send(lexeme_id), lang, normalized_form, display_form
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

const SNAPSHOT_TRANSLATIONS_SQL: &str = "\
SELECT concept_key, lang, display_form
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY ($2::text[])
ORDER BY concept_key, lang, lookup_key";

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

const UPDATE_GLOSSES_SQL: &str = "\
UPDATE knowledge.senses AS s
SET gloss = r.gloss
FROM UNNEST($1::bytea[], $2::text[]) AS r (id, gloss)
WHERE s.sense_id = pg_catalog.encode(r.id, 'hex')::uuid AND s.gloss <> r.gloss";

const CONFIRM_SENSES_SQL: &str = "\
UPDATE knowledge.provenance_entries AS e
SET source_version_id = v.source_version_id,
    declaration_version = v.declaration_version,
    licence_spdx = d.licence_spdx,
    attribution_url = r.url,
    normalization_rule_version = $5,
    mapping_rule_version = $6,
    combining_rule_version = $7,
    retrieved_at = CASE
        WHEN r.changed
          OR (e.declaration_version, e.licence_spdx, e.normalization_rule_version,
              e.mapping_rule_version, e.combining_rule_version)
             IS DISTINCT FROM (v.declaration_version, d.licence_spdx, $5, $6, $7)
        THEN pg_catalog.now() ELSE e.retrieved_at END
FROM UNNEST($2::bytea[], $3::text[], $4::boolean[]) AS r (id, url, changed),
     knowledge.source_versions AS v
JOIN knowledge.source_declarations AS d
  ON d.source_id = v.source_id AND d.declaration_version = v.declaration_version
WHERE v.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND e.record_kind = 'sense' AND e.source_id = v.source_id
  AND e.record_id = pg_catalog.encode(r.id, 'hex')::uuid";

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

// Rule versions and attribution of the 018 image (domain/normalization.rs,
// wiktextract/mapping.rs, application/combine.rs, wiktionary_source.rs at d59653e).
const OLD_NORMALIZATION_RULE: &str = "lexeme-normalization/1";
const OLD_MAPPING_RULE: &str = "wiktextract-mapping/1";
const OLD_COMBINING_RULE: &str = "knowledge-combining/1";
const LICENCE: &str = "CC-BY-SA-4.0";
const DOG_URL: &str = "https://en.wiktionary.org/wiki/dog";

// ---------------------------------------------------------------------------------------
// Fixture: rows of the new image.
// ---------------------------------------------------------------------------------------

const SOURCE: &str = "wiktionary-en-wiktextract";
const V1_ID: &str = "0190f5d2-0000-7000-8000-0000000000a1";
const V2_LABEL: &str = "fixture-v2";
const DOG_KEY: &str = "dog\u{1f}noun\u{1f}a domesticated canine.";
const DOG_GLOSS: &str = "A domesticated canine.";
const CONCEPT_ID: &str = "0190f5d2-0000-7000-8000-0000000000c1";
/// Senses of the new image; the Serbian Latin one was derived from `пас`.
const SR_SENSE_ID: &str = "0190f5d2-0000-7000-8000-0000000000e3";
const RU_LEXEME_ID: &str = "0190f5d2-0000-7000-8000-0000000000d2";

/// Rows of the new image: active version 1 with search keys and a derived Latin row,
/// stored L2 records with search keys and a derived sense, and a frequency build.
const SEED_SQL: &[&str] = &[
    "INSERT INTO knowledge.source_versions (source_version_id, source_id,
         declaration_version, version_label, file_digest, status, imported_at, activated_at)
     VALUES ('0190f5d2-0000-7000-8000-0000000000a1', 'wiktionary-en-wiktextract', 1,
             'fixture-v1', decode(repeat('ab', 32), 'hex'), 'active', now(), now())",
    "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang, lookup_key,
         display_form, pos, gloss, concept_key, base_form)
     VALUES ('0190f5d2-0000-7000-8000-0000000000a1', '1:#0', 'en', 'dog', 'dog', 'noun',
             'A domesticated canine.', 'dog' || chr(31) || 'noun' || chr(31)
             || 'a domesticated canine.', NULL),
            ('0190f5d2-0000-7000-8000-0000000000a1', '2:#0', 'en', 'dogs', 'dogs', 'noun',
             'plural of dog', NULL, 'dog')",
    "INSERT INTO knowledge.l0_translations (source_version_id, concept_key, lang,
         lookup_key, display_form, variant_tags, position, search_key, derivation,
         derived_from)
     SELECT '0190f5d2-0000-7000-8000-0000000000a1'::uuid,
            'dog' || chr(31) || 'noun' || chr(31) || 'a domesticated canine.', t.*
     FROM (VALUES
         ('ru', 'соба́ка', 'соба́ка', '{}'::text[], 0, 'собака', NULL, NULL),
         ('sr', 'пас', 'пас', '{}'::text[], 1, NULL, NULL, NULL),
         ('sr', 'pas', 'pas', '{}'::text[], 2, NULL, 'sr-cyrl-latn/1', 'пас'),
         ('fr', 'chien', 'chien', '{}'::text[], 3, NULL, NULL, NULL)) AS t",
    "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
     VALUES ('0190f5d2-0000-7000-8000-0000000000c1', 'wiktionary-en-wiktextract',
             'dog' || chr(31) || 'noun' || chr(31) || 'a domesticated canine.', 'candidate')",
    "INSERT INTO knowledge.lexemes (lexeme_id, lang, normalized_form, subject_type,
         lexical_category, display_form, search_key)
     VALUES ('0190f5d2-0000-7000-8000-0000000000d1', 'en', 'dog', 'word', 'noun', 'dog',
             'dog'),
            ('0190f5d2-0000-7000-8000-0000000000d2', 'ru', 'соба́ка', 'word', 'noun',
             'соба́ка', 'собака'),
            ('0190f5d2-0000-7000-8000-0000000000d3', 'sr', 'pas', 'word', 'noun', 'pas',
             'pas')",
    "INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
     VALUES ('0190f5d2-0000-7000-8000-0000000000e1', '0190f5d2-0000-7000-8000-0000000000d1',
             '0190f5d2-0000-7000-8000-0000000000c1', 'A domesticated canine.', 'candidate'),
            ('0190f5d2-0000-7000-8000-0000000000e2', '0190f5d2-0000-7000-8000-0000000000d2',
             '0190f5d2-0000-7000-8000-0000000000c1', 'A domesticated canine.', 'candidate'),
            ('0190f5d2-0000-7000-8000-0000000000e3', '0190f5d2-0000-7000-8000-0000000000d3',
             '0190f5d2-0000-7000-8000-0000000000c1', 'A domesticated canine.', 'candidate')",
    "INSERT INTO knowledge.provenance_entries (record_kind, record_id, source_id,
         declaration_version, source_version_id, licence_spdx, attribution_url, retrieved_at,
         normalization_rule_version, mapping_rule_version, combining_rule_version,
         derivation, derived_from)
     SELECT r.kind, r.id::uuid, 'wiktionary-en-wiktextract', 1,
            '0190f5d2-0000-7000-8000-0000000000a1'::uuid, 'CC-BY-SA-4.0',
            'https://en.wiktionary.org/wiki/dog', now() - interval '1 day',
            'lexeme-normalization/2', 'wiktextract-mapping/2', 'knowledge-combining/1',
            r.derivation, r.derived_from
     FROM (VALUES
         ('concept', '0190f5d2-0000-7000-8000-0000000000c1', NULL, NULL),
         ('lexeme', '0190f5d2-0000-7000-8000-0000000000d1', NULL, NULL),
         ('lexeme', '0190f5d2-0000-7000-8000-0000000000d2', NULL, NULL),
         ('lexeme', '0190f5d2-0000-7000-8000-0000000000d3', NULL, NULL),
         ('sense', '0190f5d2-0000-7000-8000-0000000000e1', NULL, NULL),
         ('sense', '0190f5d2-0000-7000-8000-0000000000e2', NULL, NULL),
         ('sense', '0190f5d2-0000-7000-8000-0000000000e3', 'sr-cyrl-latn/1', 'пас'))
         AS r (kind, id, derivation, derived_from)",
    "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
         file_digest, licence_spdx, licence_url, change_notice, imported_at)
     VALUES ('wordfreq-en', 'Wordfreq', '3.1.1', decode(repeat('cd', 32), 'hex'),
             'CC-BY-SA-4.0', 'https://github.com/rspeer/wordfreq', 'unchanged', now()),
            ('wordnet-3', 'WordNet', '3.0', decode(repeat('ef', 32), 'hex'),
             'LicenseRef-WordNet', 'https://wordnet.princeton.edu/license-and-commercial-use',
             'unchanged', now())",
    "INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
     VALUES ('wordfreq-en', 'dog', 5.10)",
    "INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
         tag_count)
     VALUES ('wordnet-3', 'dog%1:05:00::', 'dog', 'n', 'a domesticated canine', 42)",
    "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
         wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
     VALUES ('0190f5d2-0000-7000-8000-0000000000a1', decode(repeat('cd', 32), 'hex'),
             decode(repeat('ef', 32), 'hex'), 'lexeme-normalization/2',
             'frequency-queue/1', 'wordnet-link/1', now())",
    "INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
         form_zipf, lemma_zipf, position, folded_into)
     VALUES ('0190f5d2-0000-7000-8000-0000000000a1', 'dog', 'dog', 5.10, 5.20, 1, NULL),
            ('0190f5d2-0000-7000-8000-0000000000a1', 'dogs', 'dogs', 4.00, NULL, NULL,
             'dog')",
    "INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
         wordnet_sense_key, tag_count, prefix_rank)
     VALUES ('0190f5d2-0000-7000-8000-0000000000a1',
             'dog' || chr(31) || 'noun' || chr(31) || 'a domesticated canine.', 'dog',
             'dog%1:05:00::', 42, 1)",
];

/// One line per row of every table the two images share or add: its key and the values
/// of the 6008 columns. A lost row or a changed new column removes a line.
const ROW_IMAGE_SQL: &str = "\
SELECT 'source_version ' || source_version_id::text FROM knowledge.source_versions
UNION ALL
SELECT concat_ws(' ', 'l0_entry_sense', source_version_id::text, sense_key)
FROM knowledge.l0_entry_senses
UNION ALL
SELECT concat_ws(' ', 'l0_translation', source_version_id::text, concept_key, lang,
                 lookup_key, coalesce(search_key, '-'), coalesce(derivation, '-'),
                 coalesce(derived_from, '-'))
FROM knowledge.l0_translations
UNION ALL
SELECT concat_ws(' ', 'lexeme', lexeme_id::text, coalesce(search_key, '-'))
FROM knowledge.lexemes
UNION ALL
SELECT 'concept ' || concept_id::text FROM knowledge.concepts
UNION ALL
SELECT 'sense ' || sense_id::text FROM knowledge.senses
UNION ALL
SELECT concat_ws(' ', 'provenance', record_kind, record_id::text, source_id,
                 coalesce(derivation, '-'), coalesce(derived_from, '-'))
FROM knowledge.provenance_entries
UNION ALL
SELECT 'lookup_record ' || lookup_record_id::text FROM knowledge.lookup_records
UNION ALL
SELECT 'frequency_source ' || source_id FROM knowledge.frequency_sources
UNION ALL
SELECT concat_ws(' ', 'form_frequency', source_id, lookup_key)
FROM knowledge.form_frequencies
UNION ALL
SELECT concat_ws(' ', 'sense_count', source_id, sense_key) FROM knowledge.sense_counts
UNION ALL
SELECT 'frequency_build ' || source_version_id::text FROM knowledge.frequency_builds
UNION ALL
SELECT concat_ws(' ', 'queue_unit', source_version_id::text, lookup_key)
FROM knowledge.queue_units
UNION ALL
SELECT concat_ws(' ', 'meaning_rank', source_version_id::text, concept_key)
FROM knowledge.meaning_ranks";

/// sense, concept, lexeme, gloss, status, concept source, concept key, lang,
/// normalized form, display form, subject type, category (knowledge_repository.rs).
type SenseRow = (
    Vec<u8>,
    Vec<u8>,
    Vec<u8>,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
);

/// Provenance row of [`SENSE_PROVENANCE_SQL`].
type ProvenanceRow = (
    Vec<u8>,
    String,
    i32,
    Vec<u8>,
    String,
    String,
    i64,
    String,
    String,
    String,
);

/// lexeme, sense, concept key, gloss, attribution URL of [`LEXEME_SENSES_SQL`].
type LexemeSenseRow = (Vec<u8>, Vec<u8>, String, String, String);

/// Pool whose sessions first run `set_role`, as the 018 runtime and import pools do.
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                sqlx::query(set_role).execute(&mut *connection).await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect pool after {set_role}"))
}

async fn row_image(pool: &PgPool) -> Result<BTreeSet<String>> {
    let rows: Vec<String> = sqlx::query_scalar(ROW_IMAGE_SQL).fetch_all(pool).await?;
    Ok(rows.into_iter().collect())
}

async fn uuid_bytes(pool: &PgPool, id: &str) -> Result<Vec<u8>> {
    Ok(sqlx::query_scalar("SELECT pg_catalog.uuid_send($1::uuid)")
        .bind(id)
        .fetch_one(pool)
        .await?)
}

/// The previous image's lexeme upsert (`upsert_lexeme`): insert or reread.
async fn upsert_lexeme(
    conn: &mut PgConnection,
    lang: &str,
    form: &str,
    category: Option<&str>,
) -> Result<Vec<u8>> {
    let inserted: Option<Vec<u8>> = sqlx::query_scalar(INSERT_LEXEME_SQL)
        .bind(lang)
        .bind(form)
        .bind("word")
        .bind(category)
        .bind(form)
        .fetch_optional(&mut *conn)
        .await
        .context("INSERT_LEXEME_SQL")?;
    Ok(match inserted {
        Some(id) => id,
        None => sqlx::query_scalar(SELECT_LEXEME_SQL)
            .bind(lang)
            .bind(form)
            .bind("word")
            .bind(category)
            .fetch_one(&mut *conn)
            .await
            .context("SELECT_LEXEME_SQL")?,
    })
}

/// The previous image's provenance upsert (`write_provenance`) for one record.
async fn upsert_provenance(
    conn: &mut PgConnection,
    kind: &str,
    record_id: &[u8],
    version_id: &[u8],
    retrieved_at: i64,
) -> Result<()> {
    sqlx::query(UPSERT_PROVENANCE_SQL)
        .bind(kind)
        .bind(record_id)
        .bind(SOURCE)
        .bind(1_i32)
        .bind(version_id)
        .bind(LICENCE)
        .bind(DOG_URL)
        .bind(retrieved_at)
        .bind(OLD_NORMALIZATION_RULE)
        .bind(OLD_MAPPING_RULE)
        .bind(OLD_COMBINING_RULE)
        .execute(&mut *conn)
        .await
        .with_context(|| format!("UPSERT_PROVENANCE_SQL {kind}"))?;
    Ok(())
}

/// Reads of the previous image's Wiktionary source on the active version: the derived
/// Latin row and the row with a search key are served by their match keys.
async fn previous_source_reads(runtime: &PgPool, v1: &[u8]) -> Result<()> {
    let active: Vec<u8> = sqlx::query_scalar(ACTIVE_VERSION_SQL)
        .bind(SOURCE)
        .fetch_one(runtime)
        .await
        .context("ACTIVE_VERSION_SQL")?;
    assert_eq!(active, v1, "version 1 is active");
    for (lang, key, form) in [
        ("en", "dog", "dog"),
        ("ru", "соба́ка", "соба́ка"),
        ("sr", "pas", "pas"),
    ] {
        let senses: Vec<(String, String, String, String, String)> = sqlx::query_as(SENSES_SQL)
            .bind(v1)
            .bind(lang)
            .bind(key)
            .fetch_all(runtime)
            .await
            .with_context(|| format!("SENSES_SQL {lang}"))?;
        assert_eq!(
            senses,
            [(
                DOG_KEY.to_owned(),
                form.to_owned(),
                "dog".to_owned(),
                "noun".to_owned(),
                DOG_GLOSS.to_owned()
            )],
            "{lang} {key} reaches the dog concept"
        );
    }
    let translations: Vec<(String, String, String)> = sqlx::query_as(TRANSLATIONS_SQL)
        .bind(v1)
        .bind([DOG_KEY])
        .bind(["fr", "ru", "sr"])
        .fetch_all(runtime)
        .await
        .context("TRANSLATIONS_SQL")?;
    let forms: Vec<&str> = translations.iter().map(|row| row.2.as_str()).collect();
    assert_eq!(forms, ["chien", "соба́ка", "пас", "pas"]);
    let bases: Vec<String> = sqlx::query_scalar(BASE_FORMS_SQL)
        .bind(v1)
        .bind("en")
        .bind("dogs")
        .fetch_all(runtime)
        .await
        .context("BASE_FORMS_SQL")?;
    assert_eq!(bases, ["dog"]);
    let sources: Vec<(String, String, String, i64, String, String, String)> =
        sqlx::query_as(ACTIVE_SOURCES_SQL)
            .fetch_all(runtime)
            .await
            .context("ACTIVE_SOURCES_SQL")?;
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].2, "fixture-v1");
    Ok(())
}

/// Whether the active version answered `соба́ка` for both requested languages.
async fn source_answered(conn: &mut PgConnection) -> Result<bool> {
    sqlx::query_scalar(SOURCE_ANSWERED_SQL)
        .bind(SOURCE)
        .bind("ru")
        .bind("соба́ка")
        .bind(vec!["en", "fr"])
        .fetch_one(conn)
        .await
        .context("SOURCE_ANSWERED_SQL")
}

/// The previous image's lookup write session for `соба́ка`: stored records are reused,
/// a new lexeme and sense are added, and the L1 record is written.
async fn previous_lookup_session(runtime: &PgPool, v1: &[u8]) -> Result<()> {
    let mut tx = runtime.begin().await?;
    sqlx::query(SHARE_ACTIVATION_LOCK_SQL)
        .bind(ACTIVATION_LOCK)
        .execute(&mut *tx)
        .await
        .context("SHARE_ACTIVATION_LOCK_SQL")?;
    sqlx::query(LOCK_SQL)
        .bind("ru")
        .bind("соба́ка")
        .execute(&mut *tx)
        .await
        .context("LOCK_SQL")?;
    let now: i64 = sqlx::query_scalar(NOW_SQL)
        .fetch_one(&mut *tx)
        .await
        .context("NOW_SQL")?;
    assert!(!source_answered(&mut tx).await?);

    let inserted: Option<Vec<u8>> = sqlx::query_scalar(INSERT_CONCEPT_SQL)
        .bind(SOURCE)
        .bind(DOG_KEY)
        .fetch_optional(&mut *tx)
        .await
        .context("INSERT_CONCEPT_SQL")?;
    assert!(inserted.is_none(), "the stored concept is reused");
    let concept: Vec<u8> = sqlx::query_scalar(SELECT_CONCEPT_SQL)
        .bind(SOURCE)
        .bind(DOG_KEY)
        .fetch_one(&mut *tx)
        .await
        .context("SELECT_CONCEPT_SQL")?;
    assert_eq!(concept, uuid_bytes(runtime, CONCEPT_ID).await?);
    upsert_provenance(&mut tx, "concept", &concept, v1, now).await?;

    let ru = upsert_lexeme(&mut tx, "ru", "соба́ка", Some("noun")).await?;
    assert_eq!(
        ru,
        uuid_bytes(runtime, RU_LEXEME_ID).await?,
        "the lexeme with a search key is reused"
    );
    let fr = upsert_lexeme(&mut tx, "fr", "chien", Some("noun")).await?;
    let sr = upsert_lexeme(&mut tx, "sr", "pas", Some("noun")).await?;
    for (kind, lexeme) in [("ru", &ru), ("fr", &fr), ("sr", &sr)] {
        upsert_provenance(&mut tx, "lexeme", lexeme, v1, now).await?;
        let sense: Vec<u8> = sqlx::query_scalar(UPSERT_SENSE_SQL)
            .bind(lexeme.as_slice())
            .bind(concept.as_slice())
            .bind(DOG_GLOSS)
            .fetch_one(&mut *tx)
            .await
            .with_context(|| format!("UPSERT_SENSE_SQL {kind}"))?;
        upsert_provenance(&mut tx, "sense", &sense, v1, now).await?;
    }

    let inserted = sqlx::query(INSERT_LOOKUP_RECORD_SQL)
        .bind(v1)
        .bind("ru")
        .bind("соба́ка")
        .bind(["en", "fr"])
        .bind("found")
        .execute(&mut *tx)
        .await
        .context("INSERT_LOOKUP_RECORD_SQL")?;
    assert_eq!(inserted.rows_affected(), 1);
    assert!(source_answered(&mut tx).await?);

    let by_form: Vec<SenseRow> = sqlx::query_as(SENSES_BY_FORM_SQL)
        .bind("ru")
        .bind("соба́ка")
        .fetch_all(&mut *tx)
        .await
        .context("SENSES_BY_FORM_SQL")?;
    assert_eq!(by_form.len(), 1);
    let by_language: Vec<SenseRow> = sqlx::query_as(SENSES_BY_LANGUAGE_SQL)
        .bind("sr")
        .fetch_all(&mut *tx)
        .await
        .context("SENSES_BY_LANGUAGE_SQL")?;
    assert_eq!(by_language.len(), 1, "the derived sense is read as before");
    let by_concept: Vec<SenseRow> = sqlx::query_as(SENSES_BY_CONCEPT_SQL)
        .bind(concept.as_slice())
        .fetch_all(&mut *tx)
        .await
        .context("SENSES_BY_CONCEPT_SQL")?;
    assert_eq!(by_concept.len(), 4, "en, ru, sr and the new fr sense");
    let ids: Vec<&[u8]> = by_concept.iter().map(|row| row.0.as_slice()).collect();
    let provenance: Vec<ProvenanceRow> = sqlx::query_as(SENSE_PROVENANCE_SQL)
        .bind(ids)
        .fetch_all(&mut *tx)
        .await
        .context("SENSE_PROVENANCE_SQL")?;
    assert_eq!(provenance.len(), 4, "one entry per sense");
    tx.commit().await?;

    // Reads of a lookup run in a read-only snapshot.
    let mut snapshot = runtime.begin_with(BEGIN_SNAPSHOT_SQL).await?;
    let rows: Vec<SenseRow> = sqlx::query_as(SENSES_BY_FORM_SQL)
        .bind("sr")
        .bind("pas")
        .fetch_all(&mut *snapshot)
        .await
        .context("SENSES_BY_FORM_SQL in snapshot")?;
    assert_eq!(rows.len(), 1);
    snapshot.rollback().await?;
    Ok(())
}

/// The previous image's L0 import of version 2: the same entries and translations, one
/// translation listed twice. Returns the new version id.
async fn previous_import(import: &PgPool) -> Result<Vec<u8>> {
    let mut tx = import.begin().await?;
    let (v2, _imported_at): (Vec<u8>, i64) = sqlx::query_as(BEGIN_SQL)
        .bind(SOURCE)
        .bind(V2_LABEL)
        .bind([0xcd_u8; 32].as_slice())
        .fetch_one(&mut *tx)
        .await
        .context("BEGIN_SQL")?;
    let langs: Vec<String> = sqlx::query_scalar(INSERT_ENTRY_SENSES_SQL)
        .bind(v2.as_slice())
        .bind(["1:#0", "2:#0"])
        .bind(["en", "en"])
        .bind(["dog", "dogs"])
        .bind(["dog", "dogs"])
        .bind(["noun", "noun"])
        .bind([DOG_GLOSS, "plural of dog"])
        .bind([Some(DOG_KEY), None])
        .bind([None, Some("dog")])
        .fetch_all(&mut *tx)
        .await
        .context("INSERT_ENTRY_SENSES_SQL")?;
    assert_eq!(langs, ["en", "en"]);
    let langs: Vec<String> = sqlx::query_scalar(INSERT_TRANSLATIONS_SQL)
        .bind(v2.as_slice())
        .bind([DOG_KEY; 5])
        .bind(["ru", "sr", "sr", "fr", "ru"])
        .bind(["соба́ка", "пас", "pas", "chien", "соба́ка"])
        .bind(["соба́ка", "пас", "pas", "chien", "соба́ка"])
        .bind(["", "", "", "", ""])
        .bind([0_i32, 1, 2, 3, 4])
        .fetch_all(&mut *tx)
        .await
        .context("INSERT_TRANSLATIONS_SQL")?;
    assert_eq!(langs.len(), 4, "a repeated translation is stored once");
    tx.commit().await?;
    Ok(v2)
}

/// The previous image's activation of version 2. Every stored sense is confirmed with
/// unchanged content, as 018 revalidation decides for an equal snapshot.
async fn previous_activation(import: &PgPool, v2: &[u8]) -> Result<()> {
    let mut tx = import.begin().await?;
    sqlx::query(LOCK_ACTIVATION_SQL)
        .bind(ACTIVATION_LOCK)
        .execute(&mut *tx)
        .await
        .context("LOCK_ACTIVATION_SQL")?;
    let (locked, status): (Vec<u8>, String) = sqlx::query_as(LOCK_VERSION_SQL)
        .bind(SOURCE)
        .bind(V2_LABEL)
        .fetch_one(&mut *tx)
        .await
        .context("LOCK_VERSION_SQL")?;
    assert_eq!((locked.as_slice(), status.as_str()), (v2, "imported"));
    sqlx::query(DELETE_WITHDRAWN_SQL)
        .execute(&mut *tx)
        .await
        .context("DELETE_WITHDRAWN_SQL")?;
    sqlx::query(FOLLOW_EDITED_SQL)
        .bind(SOURCE)
        .bind(v2)
        .execute(&mut *tx)
        .await
        .context("FOLLOW_EDITED_SQL")?;

    let lexemes: Vec<(Vec<u8>, String, String, String)> = sqlx::query_as(LEXEMES_SQL)
        .bind([0_u8; 16].as_slice())
        .bind(100_i64)
        .fetch_all(&mut *tx)
        .await
        .context("LEXEMES_SQL")?;
    assert_eq!(lexemes.len(), 4, "en, ru, sr and fr lexemes");
    let ids: Vec<&[u8]> = lexemes.iter().map(|row| row.0.as_slice()).collect();
    let senses: Vec<LexemeSenseRow> = sqlx::query_as(LEXEME_SENSES_SQL)
        .bind(SOURCE)
        .bind(ids)
        .fetch_all(&mut *tx)
        .await
        .context("LEXEME_SENSES_SQL")?;
    assert_eq!(senses.len(), 4);
    let heads: Vec<(String, String, String, String)> = sqlx::query_as(SNAPSHOT_HEADS_SQL)
        .bind(v2)
        .bind([DOG_KEY])
        .fetch_all(&mut *tx)
        .await
        .context("SNAPSHOT_HEADS_SQL")?;
    assert_eq!(heads.len(), 1);
    let forms: Vec<(String, String, String)> = sqlx::query_as(SNAPSHOT_TRANSLATIONS_SQL)
        .bind(v2)
        .bind([DOG_KEY])
        .fetch_all(&mut *tx)
        .await
        .context("SNAPSHOT_TRANSLATIONS_SQL")?;
    assert_eq!(forms.len(), 4);

    // confirm(): the Russian lexeme keeps its display form; glosses are unchanged.
    let ru = lexemes
        .iter()
        .find(|row| row.1 == "ru")
        .context("ru lexeme")?;
    sqlx::query(UPDATE_LEXEMES_SQL)
        .bind(SOURCE)
        .bind([ru.0.as_slice()])
        .bind([ru.3.as_str()])
        .execute(&mut *tx)
        .await
        .context("UPDATE_LEXEMES_SQL")?;
    let sense_ids: Vec<&[u8]> = senses.iter().map(|row| row.1.as_slice()).collect();
    let glosses: Vec<&str> = senses.iter().map(|row| row.3.as_str()).collect();
    let urls: Vec<&str> = senses.iter().map(|row| row.4.as_str()).collect();
    sqlx::query(UPDATE_GLOSSES_SQL)
        .bind(&sense_ids)
        .bind(glosses)
        .execute(&mut *tx)
        .await
        .context("UPDATE_GLOSSES_SQL")?;
    sqlx::query(CONFIRM_SENSES_SQL)
        .bind(v2)
        .bind(&sense_ids)
        .bind(urls)
        .bind(vec![false; sense_ids.len()])
        .bind(OLD_NORMALIZATION_RULE)
        .bind(OLD_MAPPING_RULE)
        .bind(OLD_COMBINING_RULE)
        .execute(&mut *tx)
        .await
        .context("CONFIRM_SENSES_SQL")?;

    // remove_unconfirmed()
    for kind in ["concept", "lexeme"] {
        sqlx::query(CONFIRM_PARENTS_SQL)
            .bind(SOURCE)
            .bind(v2)
            .bind(kind)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("CONFIRM_PARENTS_SQL {kind}"))?;
    }
    sqlx::query(DELETE_STALE_ENTRIES_SQL)
        .bind(SOURCE)
        .bind(v2)
        .execute(&mut *tx)
        .await
        .context("DELETE_STALE_ENTRIES_SQL")?;
    for (name, sql) in [
        ("WITHDRAW_SQL", WITHDRAW_SQL),
        ("DELETE_LEXEMES_SQL", DELETE_LEXEMES_SQL),
        ("DELETE_CONCEPTS_SQL", DELETE_CONCEPTS_SQL),
    ] {
        sqlx::query(sql).execute(&mut *tx).await.context(name)?;
    }

    // switch()
    let superseded: (Vec<u8>, String, i64) = sqlx::query_as(SUPERSEDE_SQL)
        .bind(SOURCE)
        .bind(5_i32)
        .fetch_one(&mut *tx)
        .await
        .context("SUPERSEDE_SQL")?;
    assert_eq!(superseded.1, "fixture-v1");
    let _activated_at: i64 = sqlx::query_scalar(ACTIVATE_SQL)
        .bind(v2)
        .fetch_one(&mut *tx)
        .await
        .context("ACTIVATE_SQL")?;
    tx.commit().await?;
    Ok(())
}

/// FM-006: the previous image's statements run on the new schema without losing a row
/// or a value of the new columns.
#[tokio::test]
async fn previous_image_statements_keep_new_rows_and_columns() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_prev_image").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    for &sql in SEED_SQL {
        sqlx::query(sql)
            .execute(&owner)
            .await
            .context("new image fixture row")?;
    }
    let before = row_image(&owner).await?;
    ensure!(
        before.iter().any(|row| row.contains("sr-cyrl-latn/1"))
            && before.iter().any(|row| row.ends_with(" собака")),
        "the fixture holds derived rows and search keys"
    );

    let runtime = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let import = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    let v1 = uuid_bytes(&owner, V1_ID).await?;

    previous_source_reads(&runtime, &v1).await?;
    previous_lookup_session(&runtime, &v1).await?;
    let v2 = previous_import(&import).await?;
    previous_activation(&import, &v2).await?;

    let after = row_image(&owner).await?;
    let lost: Vec<&String> = before.difference(&after).collect();
    assert!(
        lost.is_empty(),
        "rows lost or new columns changed: {lost:?}"
    );

    // The previous image writes its own rows with empty new columns (research R9).
    let added: Vec<&String> = after.difference(&before).collect();
    assert_eq!(
        added
            .iter()
            .filter(|row| row.starts_with("l0_translation ") && row.ends_with(" - - -"))
            .count(),
        4,
        "version 2 translations have no search key or derivation: {added:?}"
    );
    assert!(
        added
            .iter()
            .any(|row| row.starts_with("lexeme ") && row.ends_with(" -")),
        "the new fr lexeme has no search key: {added:?}"
    );

    // All records stay served and are confirmed by version 2; the derived sense keeps
    // its derivation through the activation.
    let (candidates, withdrawn): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'candidate'),
                count(*) FILTER (WHERE status <> 'candidate')
         FROM knowledge.senses",
    )
    .fetch_one(&owner)
    .await?;
    assert_eq!((candidates, withdrawn), (4, 0));
    let entries: Vec<(String, String)> = sqlx::query_as(
        "SELECT e.record_kind, v.version_label
         FROM knowledge.provenance_entries AS e
         JOIN knowledge.source_versions AS v ON v.source_version_id = e.source_version_id
         ORDER BY 1, 2",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(entries.len(), 9, "1 concept, 4 lexeme and 4 sense entries");
    assert!(entries.iter().all(|(_, label)| label == V2_LABEL));
    let derivation: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT derivation, derived_from FROM knowledge.provenance_entries
         WHERE record_kind = 'sense' AND record_id = $1::uuid",
    )
    .bind(SR_SENSE_ID)
    .fetch_one(&owner)
    .await?;
    assert_eq!(
        derivation,
        (Some("sr-cyrl-latn/1".to_owned()), Some("пас".to_owned()))
    );
    let statuses: Vec<(String, String)> =
        sqlx::query_as("SELECT version_label, status FROM knowledge.source_versions ORDER BY 1")
            .fetch_all(&owner)
            .await?;
    assert_eq!(
        statuses,
        [
            ("fixture-v1".to_owned(), "superseded".to_owned()),
            (V2_LABEL.to_owned(), "active".to_owned())
        ]
    );

    runtime.close().await;
    import.close().await;
    owner.close().await;
    db.cleanup().await
}
