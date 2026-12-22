//! L2 knowledge base and L1 lookup record ports (ADR 0003 sections 3 and 7,
//! research R6, FR-012, FR-013).

use std::collections::BTreeMap;

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::{LexemeId, LexicalCategory, SubjectType};
use crate::domain::normalization::NormalizedForm;
use crate::domain::provenance::{ProvenanceEntry, SourceId, SourceVersionId};
use crate::domain::sense::{Gloss, SenseId, SenseStatus};

/// L2 store failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnowledgeStoreError {
    /// PostgreSQL failed or refused the statement.
    Unavailable,
    /// A stored row does not decode into the domain types.
    InvalidStoredRow,
    /// A source version was replaced after the source answered (FM-012).
    SourceVersionReplaced,
    /// Another transaction held rows in the opposite order; nothing was stored.
    Deadlock,
}

impl std::fmt::Display for KnowledgeStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "knowledge store is unavailable",
            Self::InvalidStoredRow => "knowledge store holds an invalid row",
            Self::SourceVersionReplaced => "source version was replaced during the lookup",
            Self::Deadlock => "lookup deadlocked with another transaction",
        })
    }
}

impl std::error::Error for KnowledgeStoreError {}

/// Natural key and display form of a lexeme to upsert (DM-005).
#[derive(Debug, Clone, Copy)]
pub struct LexemeRecord<'a> {
    pub language: &'a LanguageTag,
    /// Normalized form under `lexeme-normalization/1`.
    pub normalized_form: &'a str,
    pub display_form: &'a str,
    pub subject_type: SubjectType,
    pub category: Option<LexicalCategory>,
}

/// A stored sense with its lexeme, concept key and provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSense {
    pub sense_id: SenseId,
    pub concept_id: ConceptId,
    pub lexeme_id: LexemeId,
    pub gloss: Gloss,
    /// `withdrawn` senses are returned too; callers do not serve them (DM-007).
    pub status: SenseStatus,
    /// Natural key of the concept: the source and its concept key.
    pub concept_source_id: SourceId,
    pub concept_key: String,
    /// Catalogue language tag as stored.
    pub language: String,
    pub normalized_form: String,
    pub display_form: String,
    pub subject_type: SubjectType,
    pub category: Option<LexicalCategory>,
    /// One entry per confirming source, ordered by source id.
    pub provenance: Vec<ProvenanceEntry>,
}

/// Outcome of a lookup, as stored in L1 and returned (contract `LookupOutcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LookupOutcome {
    Found,
    Partial,
    NotFound,
    SourceUnavailable,
}

impl LookupOutcome {
    /// Stored and wire value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Found => "found",
            Self::Partial => "partial",
            Self::NotFound => "not_found",
            Self::SourceUnavailable => "source_unavailable",
        }
    }
}

/// L1 record of one source answer. It holds no user identifier (ADR 0003 section 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupRecord {
    pub source_version_id: SourceVersionId,
    pub language: LanguageTag,
    pub lookup_key: String,
    /// Languages the source was asked for; never empty.
    pub requested_languages: Vec<LanguageTag>,
    pub outcome: LookupOutcome,
}

/// One source and the languages a lookup would ask it for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceQuery {
    pub source_id: SourceId,
    /// Never empty.
    pub languages: Vec<LanguageTag>,
}

/// Read of the L2 senses of one concept (data-model.md public interface).
#[async_trait]
pub trait ConceptSenseStore: Send + Sync {
    /// Every sense of `concept_id` in all languages, `withdrawn` ones included.
    /// An unknown concept has no senses.
    async fn senses_of_concept(
        &self,
        concept_id: ConceptId,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError>;
}

/// Reads of L2 and L1 outside a write transaction.
#[async_trait]
pub trait LookupStore: Send + Sync {
    /// Senses whose lexeme has the lookup key of `form`, plus every sense of the
    /// concepts they belong to, in all languages.
    async fn read(
        &self,
        language: &LanguageTag,
        form: &NormalizedForm,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError>;

    /// Sources of `queries` that already answered this key at their active version
    /// for all of their query languages. The languages may be spread over several
    /// L1 records of the source.
    async fn answered_sources(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
        queries: &[SourceQuery],
    ) -> Result<Vec<SourceId>, KnowledgeStoreError>;

    /// Opens one transaction that holds an advisory lock on (language, key).
    async fn begin(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
    ) -> Result<Box<dyn LookupSession>, KnowledgeStoreError>;

    /// `prefix_rank` of the dictionary concepts of `senses` whose `meaning_ranks`
    /// row belongs to the English word `english_key`, from the current frequency
    /// build (feature 020 FR-016, FR-017). Empty when no build is current; a
    /// store without frequency data ranks nothing.
    async fn meaning_ranks(
        &self,
        english_key: &str,
        senses: &[StoredSense],
    ) -> Result<BTreeMap<ConceptId, u32>, KnowledgeStoreError> {
        let _ = (english_key, senses);
        Ok(BTreeMap::new())
    }
}

/// The write transaction of one lookup. Dropping it without
/// [`commit`](Self::commit) discards every write.
#[async_trait]
pub trait LookupSession: Send {
    /// Server time of the transaction.
    fn now(&self) -> ServerInstant;

    /// [`LookupStore::read`] inside the transaction.
    async fn read(
        &mut self,
        language: &LanguageTag,
        form: &NormalizedForm,
    ) -> Result<Vec<StoredSense>, KnowledgeStoreError>;

    /// [`LookupStore::answered_sources`] inside the transaction, under the lock.
    async fn answered_sources(
        &mut self,
        language: &LanguageTag,
        lookup_key: &str,
        queries: &[SourceQuery],
    ) -> Result<Vec<SourceId>, KnowledgeStoreError>;

    async fn upsert_concept(
        &mut self,
        source_id: &SourceId,
        concept_key: &str,
        provenance: &[ProvenanceEntry],
    ) -> Result<ConceptId, KnowledgeStoreError>;

    async fn upsert_lexeme(
        &mut self,
        lexeme: LexemeRecord<'_>,
        provenance: &[ProvenanceEntry],
    ) -> Result<LexemeId, KnowledgeStoreError>;

    async fn upsert_sense(
        &mut self,
        lexeme_id: LexemeId,
        concept_id: ConceptId,
        gloss: &Gloss,
        provenance: &[ProvenanceEntry],
    ) -> Result<SenseId, KnowledgeStoreError>;

    /// Writes one L1 record. Fails with [`KnowledgeStoreError::SourceVersionReplaced`]
    /// when its source version is no longer active; the caller then drops the session.
    async fn record_lookup(&mut self, record: &LookupRecord) -> Result<(), KnowledgeStoreError>;

    async fn commit(self: Box<Self>) -> Result<(), KnowledgeStoreError>;

    /// Discards every write and releases the lock and its connection now.
    async fn rollback(self: Box<Self>) -> Result<(), KnowledgeStoreError>;
}
