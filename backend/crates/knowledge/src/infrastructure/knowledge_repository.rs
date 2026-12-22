//! PostgreSQL L2 knowledge base (FR-012, FR-013, DM-006, ADR 0003 sections 3, 5, 6,
//! research R6).
//!
//! Lexemes, concepts and senses are upserted on their natural keys, so equal input
//! reuses the stored identifiers (DM-008). New identifiers are UUIDv7 values issued
//! by PostgreSQL. Each upsert also writes one provenance entry per confirming
//! source; a later version of that source replaces the entry's source version.
//!
//! Every method takes a connection, so a lookup can run the upserts, its L1 record
//! and the reread inside one transaction under its advisory lock (research R6).
//! No statement reads or writes a user identifier (DM-006).

use std::collections::HashMap;

use shared_kernel::ServerInstant;
use sqlx::PgConnection;

pub use crate::application::ports::store::{KnowledgeStoreError, LexemeRecord, StoredSense};
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::{LexemeId, LexicalCategory, SubjectType};
use crate::domain::normalization::{NormalizedForm, key_is_normalized_form, lookup_key};
use crate::domain::provenance::{
    AttributionUrl, Derivation, Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId,
    SourceVersionId,
};
use crate::domain::sense::{Gloss, SenseId, SenseStatus};

/// SQLSTATE of a transaction that PostgreSQL aborted to end a deadlock.
const DEADLOCK_DETECTED: &str = "40P01";

/// A conflicting row means the lexeme exists; it is reread by [`SELECT_LEXEME_SQL`].
/// A new row stores its search key (feature 020 FR-004); an existing row keeps
/// its key, which activation fills where it is missing.
const INSERT_LEXEME_SQL: &str = "\
INSERT INTO knowledge.lexemes
    (lexeme_id, lang, normalized_form, subject_type, lexical_category, display_form,
     search_key)
VALUES (pg_catalog.uuidv7(), $1, $2, $3, $4, $5, $6)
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

/// The first gloss is kept. A confirmed sense is served again: a sense with a
/// provenance entry is `candidate` (DM-007).
const UPSERT_SENSE_SQL: &str = "\
INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
VALUES (pg_catalog.uuidv7(), pg_catalog.encode($1::bytea, 'hex')::uuid,
        pg_catalog.encode($2::bytea, 'hex')::uuid, $3, 'candidate')
ON CONFLICT ON CONSTRAINT senses_lexeme_concept_key
DO UPDATE SET status = 'candidate'
RETURNING pg_catalog.uuid_send(sense_id)";

/// One entry per (record, source); a newer source version replaces the entry. The
/// derivation of a sense (feature 020 FR-008) is set from the new values, so a form
/// that changes between derived and listed gains or loses the mark.
const UPSERT_PROVENANCE_SQL: &str = "\
INSERT INTO knowledge.provenance_entries
    (record_kind, record_id, source_id, declaration_version, source_version_id,
     licence_spdx, attribution_url, retrieved_at, normalization_rule_version,
     mapping_rule_version, combining_rule_version, derivation, derived_from)
VALUES ($1, pg_catalog.encode($2::bytea, 'hex')::uuid, $3, $4,
        pg_catalog.encode($5::bytea, 'hex')::uuid, $6, $7,
        'epoch'::timestamptz + $8::bigint * interval '1 microsecond', $9, $10, $11,
        $12, $13)
ON CONFLICT ON CONSTRAINT provenance_entries_pkey DO UPDATE
SET declaration_version = EXCLUDED.declaration_version,
    source_version_id = EXCLUDED.source_version_id,
    licence_spdx = EXCLUDED.licence_spdx,
    attribution_url = EXCLUDED.attribution_url,
    retrieved_at = EXCLUDED.retrieved_at,
    normalization_rule_version = EXCLUDED.normalization_rule_version,
    mapping_rule_version = EXCLUDED.mapping_rule_version,
    combining_rule_version = EXCLUDED.combining_rule_version,
    derivation = EXCLUDED.derivation,
    derived_from = EXCLUDED.derived_from";

/// Sense rows with their lexeme and concept key; see [`SenseRow`].
macro_rules! select_senses {
    () => {
        "\
SELECT pg_catalog.uuid_send(s.sense_id), pg_catalog.uuid_send(s.concept_id),
       pg_catalog.uuid_send(s.lexeme_id), s.gloss, s.status, c.source_id, c.concept_key,
       l.lang, l.normalized_form, l.display_form, l.subject_type, l.lexical_category,
       l.search_key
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

/// Senses whose lexeme has the search key `$2`, and the senses of lexemes without
/// a stored key, which the caller filters (feature 020 FR-004, research R7).
const SENSES_BY_SEARCH_KEY_SQL: &str = concat!(
    select_senses!(),
    "WHERE l.lang = $1 AND (l.search_key = $2 OR l.search_key IS NULL)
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
       mapping_rule_version, combining_rule_version, derivation, derived_from
FROM knowledge.provenance_entries
WHERE record_kind = 'sense'
  AND record_id = ANY (ARRAY(
      SELECT pg_catalog.encode(b, 'hex')::uuid FROM UNNEST($1::bytea[]) AS b))
ORDER BY record_id, source_id";

/// Kind of L2 record that a provenance entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordKind {
    Lexeme,
    Concept,
    Sense,
}

impl RecordKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Lexeme => "lexeme",
            Self::Concept => "concept",
            Self::Sense => "sense",
        }
    }
}

/// L2 repository on the runtime role `lewo_knowledge`.
#[derive(Debug, Clone, Copy, Default)]
pub struct PgKnowledgeRepository;

impl PgKnowledgeRepository {
    /// Upserts a lexeme on (language, normalized form, subject type, category) and
    /// records its provenance. Returns the stored identifier.
    pub async fn upsert_lexeme(
        &self,
        conn: &mut PgConnection,
        lexeme: LexemeRecord<'_>,
        provenance: &[ProvenanceEntry],
    ) -> Result<LexemeId, KnowledgeStoreError> {
        let lang = lexeme.language.as_str();
        let subject = lexeme.subject_type.as_str();
        let category = lexeme.category.map(LexicalCategory::as_str);
        let search_key = lookup_key(lang, lexeme.normalized_form).map_err(invalid)?;
        let inserted: Option<Vec<u8>> = sqlx::query_scalar(INSERT_LEXEME_SQL)
            .bind(lang)
            .bind(lexeme.normalized_form)
            .bind(subject)
            .bind(category)
            .bind(lexeme.display_form)
            .bind(search_key)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?;
        let id = match inserted {
            Some(id) => id,
            None => sqlx::query_scalar(SELECT_LEXEME_SQL)
                .bind(lang)
                .bind(lexeme.normalized_form)
                .bind(subject)
                .bind(category)
                .fetch_one(&mut *conn)
                .await
                .map_err(unavailable)?,
        };
        let id = uuid_bytes(id)?;
        write_provenance(conn, RecordKind::Lexeme, &id, provenance).await?;
        Ok(LexemeId::from_bytes(id))
    }

    /// Upserts a concept on (source id, concept key) and records its provenance.
    pub async fn upsert_concept(
        &self,
        conn: &mut PgConnection,
        source_id: &SourceId,
        concept_key: &str,
        provenance: &[ProvenanceEntry],
    ) -> Result<ConceptId, KnowledgeStoreError> {
        let inserted: Option<Vec<u8>> = sqlx::query_scalar(INSERT_CONCEPT_SQL)
            .bind(source_id.as_str())
            .bind(concept_key)
            .fetch_optional(&mut *conn)
            .await
            .map_err(unavailable)?;
        let id = match inserted {
            Some(id) => id,
            None => sqlx::query_scalar(SELECT_CONCEPT_SQL)
                .bind(source_id.as_str())
                .bind(concept_key)
                .fetch_one(&mut *conn)
                .await
                .map_err(unavailable)?,
        };
        let id = uuid_bytes(id)?;
        write_provenance(conn, RecordKind::Concept, &id, provenance).await?;
        Ok(ConceptId::from_bytes(id))
    }

    /// Upserts the sense of `lexeme_id` for `concept_id` (DM-001) and records its
    /// provenance. An existing sense keeps its gloss and becomes `candidate`.
    pub async fn upsert_sense(
        &self,
        conn: &mut PgConnection,
        lexeme_id: LexemeId,
        concept_id: ConceptId,
        gloss: &Gloss,
        provenance: &[ProvenanceEntry],
    ) -> Result<SenseId, KnowledgeStoreError> {
        let id: Vec<u8> = sqlx::query_scalar(UPSERT_SENSE_SQL)
            .bind(lexeme_id.as_bytes().as_slice())
            .bind(concept_id.as_bytes().as_slice())
            .bind(gloss.as_str())
            .fetch_one(&mut *conn)
            .await
            .map_err(unavailable)?;
        let id = uuid_bytes(id)?;
        write_provenance(conn, RecordKind::Sense, &id, provenance).await?;
        Ok(SenseId::from_bytes(id))
    }

    /// Reads the senses whose lexeme has the search key of `form` in `language`.
    ///
    /// Where the key equals the normalized form (`key_is_normalized_form`), the SQL
    /// matches the normalized form, which also reaches rows without a stored key.
    /// Otherwise (`ar`, `he`, `ru`, `sr`) the SQL matches `lexemes.search_key`
    /// (feature 020 FR-004). Rows written before that column existed have no key;
    /// they are read with the language and kept when `lookup_key` of their stored
    /// normalized form equals the key of `form` (research R7). `lookup_key` does
    /// not reapply the input length limit, which case folding can exceed.
    pub async fn senses_by_lookup_key(
        &self,
        conn: &mut PgConnection,
        language: &LanguageTag,
        form: &NormalizedForm,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
        let Ok(exact) = key_is_normalized_form(language.as_str()) else {
            return Ok(Vec::new());
        };
        let rows: Vec<SenseRow> = if exact {
            sqlx::query_as(SENSES_BY_FORM_SQL)
                .bind(language.as_str())
                .bind(form.key())
                .fetch_all(&mut *conn)
                .await
                .map_err(unavailable)?
        } else {
            let candidates: Vec<SenseRow> = sqlx::query_as(SENSES_BY_SEARCH_KEY_SQL)
                .bind(language.as_str())
                .bind(form.key())
                .fetch_all(&mut *conn)
                .await
                .map_err(unavailable)?;
            candidates
                .into_iter()
                .filter(|row| {
                    row.12.is_some()
                        || lookup_key(&row.7, &row.8).is_ok_and(|key| key == form.key())
                })
                .collect()
        };
        with_provenance(conn, rows).await
    }

    /// Reads every sense of `concept_id`, in all languages.
    pub async fn senses_by_concept(
        &self,
        conn: &mut PgConnection,
        concept_id: ConceptId,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
        let rows: Vec<SenseRow> = sqlx::query_as(SENSES_BY_CONCEPT_SQL)
            .bind(concept_id.as_bytes().as_slice())
            .fetch_all(&mut *conn)
            .await
            .map_err(unavailable)?;
        with_provenance(conn, rows).await
    }
}

/// sense, concept, lexeme, gloss, status, concept source, concept key, lang,
/// normalized form, display form, subject type, category, search key.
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
    Option<String>,
);

/// record, source, declaration version, source version, licence, attribution URL,
/// retrieved at, normalization, mapping and combining rule versions, derivation rule
/// and derived-from form.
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
    Option<String>,
    Option<String>,
);

async fn write_provenance(
    conn: &mut PgConnection,
    kind: RecordKind,
    record_id: &[u8; 16],
    provenance: &[ProvenanceEntry],
) -> Result<(), KnowledgeStoreError> {
    for entry in provenance {
        let declaration_version = i32::try_from(entry.declaration_version)
            .map_err(|_| KnowledgeStoreError::Unavailable)?;
        sqlx::query(UPSERT_PROVENANCE_SQL)
            .bind(kind.as_str())
            .bind(record_id.as_slice())
            .bind(entry.source_id.as_str())
            .bind(declaration_version)
            .bind(entry.source_version_id.as_bytes().as_slice())
            .bind(entry.licence.as_str())
            .bind(entry.attribution_url.as_str())
            .bind(entry.retrieved_at.as_unix_micros())
            .bind(entry.rule_versions.normalization.as_str())
            .bind(entry.rule_versions.mapping.as_str())
            .bind(entry.rule_versions.combining.as_str())
            .bind(entry.derivation.as_ref().map(|d| d.rule.as_str()))
            .bind(entry.derivation.as_ref().map(|d| d.derived_from.as_str()))
            .execute(&mut *conn)
            .await
            .map_err(unavailable)?;
    }
    Ok(())
}

async fn with_provenance(
    conn: &mut PgConnection,
    rows: Vec<SenseRow>,
) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&[u8]> = rows.iter().map(|row| row.0.as_slice()).collect();
    let entries: Vec<ProvenanceRow> = sqlx::query_as(SENSE_PROVENANCE_SQL)
        .bind(ids)
        .fetch_all(&mut *conn)
        .await
        .map_err(unavailable)?;
    let mut by_sense: HashMap<[u8; 16], Vec<ProvenanceEntry>> = HashMap::new();
    for entry in entries {
        let record_id = uuid_bytes(entry.0.clone())?;
        by_sense
            .entry(record_id)
            .or_default()
            .push(provenance_entry(entry)?);
    }
    rows.into_iter()
        .map(|row| {
            let sense_id = uuid_bytes(row.0)?;
            let provenance = by_sense.remove(&sense_id).unwrap_or_default();
            Ok(StoredSense {
                sense_id: SenseId::from_bytes(sense_id),
                concept_id: ConceptId::from_bytes(uuid_bytes(row.1)?),
                lexeme_id: LexemeId::from_bytes(uuid_bytes(row.2)?),
                gloss: Gloss::parse(&row.3).map_err(invalid)?,
                status: sense_status(&row.4)?,
                concept_source_id: SourceId::parse(&row.5).map_err(invalid)?,
                concept_key: row.6,
                language: row.7,
                normalized_form: row.8,
                display_form: row.9,
                subject_type: SubjectType::parse(&row.10).map_err(invalid)?,
                category: row
                    .11
                    .as_deref()
                    .map(LexicalCategory::parse)
                    .transpose()
                    .map_err(invalid)?,
                provenance,
            })
        })
        .collect()
}

fn provenance_entry(row: ProvenanceRow) -> Result<ProvenanceEntry, KnowledgeStoreError> {
    Ok(ProvenanceEntry {
        source_id: SourceId::parse(&row.1).map_err(invalid)?,
        declaration_version: u32::try_from(row.2).map_err(invalid)?,
        source_version_id: SourceVersionId::from_bytes(uuid_bytes(row.3)?),
        licence: Licence::parse(&row.4).map_err(invalid)?,
        attribution_url: AttributionUrl::parse(&row.5).map_err(invalid)?,
        retrieved_at: ServerInstant::from_unix_micros(row.6),
        rule_versions: RuleVersions {
            normalization: RuleVersion::parse(&row.7).map_err(invalid)?,
            mapping: RuleVersion::parse(&row.8).map_err(invalid)?,
            combining: RuleVersion::parse(&row.9).map_err(invalid)?,
        },
        derivation: match (row.10, row.11) {
            (None, None) => None,
            (Some(rule), Some(derived_from)) => Some(Derivation {
                rule: RuleVersion::parse(&rule).map_err(invalid)?,
                derived_from,
            }),
            _ => return Err(KnowledgeStoreError::InvalidStoredRow),
        },
    })
}

fn sense_status(value: &str) -> Result<SenseStatus, KnowledgeStoreError> {
    match value {
        "candidate" => Ok(SenseStatus::Candidate),
        "withdrawn" => Ok(SenseStatus::Withdrawn),
        _ => Err(KnowledgeStoreError::InvalidStoredRow),
    }
}

fn uuid_bytes(bytes: Vec<u8>) -> Result<[u8; 16], KnowledgeStoreError> {
    bytes
        .try_into()
        .map_err(|_| KnowledgeStoreError::InvalidStoredRow)
}

fn invalid<E>(_: E) -> KnowledgeStoreError {
    KnowledgeStoreError::InvalidStoredRow
}

pub(super) fn unavailable(error: sqlx::Error) -> KnowledgeStoreError {
    let code = error.as_database_error().and_then(|e| e.code());
    if code.as_deref() == Some(DEADLOCK_DETECTED) {
        KnowledgeStoreError::Deadlock
    } else {
        KnowledgeStoreError::Unavailable
    }
}
