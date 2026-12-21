//! `Concept` (data-model.md, DM-001).
//!
//! A concept has no transitions of its own in 018. Its support count is derived
//! from provenance by the combining rule and is not held here.

uuid_id!(
    /// Identifier of a [`Concept`].
    ConceptId
);

/// Knowledge status of a concept. Only `candidate` exists in 018.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConceptStatus {
    Candidate,
}

impl ConceptStatus {
    /// Stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
        }
    }
}

/// A meaning shared by senses in several languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Concept {
    id: ConceptId,
    status: ConceptStatus,
}

impl Concept {
    /// A new `candidate` concept.
    #[must_use]
    pub const fn new(id: ConceptId) -> Self {
        Self {
            id,
            status: ConceptStatus::Candidate,
        }
    }

    #[must_use]
    pub const fn id(&self) -> ConceptId {
        self.id
    }

    #[must_use]
    pub const fn status(&self) -> ConceptStatus {
        self.status
    }
}
