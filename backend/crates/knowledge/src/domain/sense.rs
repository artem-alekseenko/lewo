//! `Sense` (data-model.md, DM-001, DM-007).

use super::DomainError;
use super::concept::{Concept, ConceptId};
use super::lexeme::{Lexeme, LexemeId};
use super::provenance::{ProvenanceEntry, SourceId};

/// Maximum number of characters in a gloss (data-model.md `Sense.gloss`).
pub const MAX_GLOSS_CHARS: usize = 1_000;

uuid_id!(
    /// Identifier of a [`Sense`].
    SenseId
);

/// Knowledge status of a sense.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SenseStatus {
    /// Confirmed by at least one source and served.
    Candidate,
    /// Left without provenance; not served to new lookups (DM-007).
    Withdrawn,
}

impl SenseStatus {
    /// Stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// English gloss of 1 to 1,000 characters, not only whitespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Gloss(String);

impl Gloss {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        if value.trim().is_empty() || value.chars().count() > MAX_GLOSS_CHARS {
            return Err(DomainError::InvalidGloss);
        }
        Ok(Self(value.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One meaning of one [`Lexeme`] for one [`Concept`] (DM-001).
///
/// The status is derived from provenance: a sense with no provenance entry is
/// `withdrawn` (DM-007).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sense {
    id: SenseId,
    lexeme_id: LexemeId,
    concept_id: ConceptId,
    gloss: Gloss,
    provenance: Vec<ProvenanceEntry>,
}

impl Sense {
    /// Builds a sense of exactly one existing `lexeme` and one existing `concept`.
    /// A sense cannot be built without both. Provenance holds at most one entry per
    /// source.
    pub fn new(
        id: SenseId,
        lexeme: &Lexeme,
        concept: &Concept,
        gloss: Gloss,
        provenance: Vec<ProvenanceEntry>,
    ) -> Result<Self, DomainError> {
        let mut sense = Self {
            id,
            lexeme_id: lexeme.id(),
            concept_id: concept.id(),
            gloss,
            provenance: Vec::with_capacity(provenance.len()),
        };
        for entry in provenance {
            if sense.has_source(&entry.source_id) {
                return Err(DomainError::DuplicateProvenanceSource);
            }
            sense.provenance.push(entry);
        }
        Ok(sense)
    }

    #[must_use]
    pub const fn id(&self) -> SenseId {
        self.id
    }

    #[must_use]
    pub const fn lexeme_id(&self) -> LexemeId {
        self.lexeme_id
    }

    #[must_use]
    pub const fn concept_id(&self) -> ConceptId {
        self.concept_id
    }

    #[must_use]
    pub const fn gloss(&self) -> &Gloss {
        &self.gloss
    }

    #[must_use]
    pub fn provenance(&self) -> &[ProvenanceEntry] {
        &self.provenance
    }

    /// `candidate` while at least one provenance entry remains, else `withdrawn`.
    #[must_use]
    pub fn status(&self) -> SenseStatus {
        if self.provenance.is_empty() {
            SenseStatus::Withdrawn
        } else {
            SenseStatus::Candidate
        }
    }

    /// Records a confirming source, replacing that source's earlier entry.
    pub fn confirm(&mut self, entry: ProvenanceEntry) {
        self.remove_source(&entry.source_id);
        self.provenance.push(entry);
    }

    /// Removes the entry of `source_id`; the last removal withdraws the sense.
    pub fn remove_source(&mut self, source_id: &SourceId) {
        self.provenance
            .retain(|entry| &entry.source_id != source_id);
    }

    fn has_source(&self, source_id: &SourceId) -> bool {
        self.provenance
            .iter()
            .any(|entry| &entry.source_id == source_id)
    }
}
