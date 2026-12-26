//! `LearningUnit` and its derived `UnitStatus` (data-model.md, module `learning`).
//!
//! Invariants: DM-002 (one `Concept`, at most one `Sense` per language of the set),
//! DM-003 (status derived from selections), DM-004 (creation-time `LanguageSet` version
//! kept) and DM-009 (transitions take the server commit time).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use shared_kernel::{ProductUserId, ServerInstant};

uuid_id!(
    /// `LearningUnit` identity (UUIDv7, server issued).
    LearningUnitId
);
uuid_id!(
    /// Opaque `knowledge` `Concept` identifier.
    ConceptId
);
uuid_id!(
    /// Opaque `knowledge` `Sense` identifier.
    SenseId
);
uuid_id!(
    /// Opaque `language_profile` `LanguageSet` identifier.
    LanguageSetId
);

/// Why a learning unit value or transition is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LearningUnitError {
    /// The language tag is not 2 to 35 ASCII letters, digits or hyphens.
    InvalidLanguageTag,
    /// The `LanguageSet` version is zero or above the bigint range.
    InvalidLanguageSetVersion,
    /// The `LanguageSet` version has no languages or repeats one.
    InvalidLanguageSetLanguages,
    /// The typed language is not a language of the `LanguageSet` version.
    TypedLanguageOutsideSet,
    /// A selection names a language outside the `LanguageSet` version (DM-002).
    LanguageOutsideSet,
    /// A selected `Sense` belongs to another `Concept` (DM-002).
    ConceptMismatch,
    /// A language already has a selected `Sense` (DM-002).
    LanguageAlreadySelected,
}

impl fmt::Display for LearningUnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLanguageTag => "language tag is not well formed",
            Self::InvalidLanguageSetVersion => "language set version is out of range",
            Self::InvalidLanguageSetLanguages => "language set languages are empty or repeated",
            Self::TypedLanguageOutsideSet => "typed language is not in the language set",
            Self::LanguageOutsideSet => "selection language is not in the language set",
            Self::ConceptMismatch => "selected sense belongs to another concept",
            Self::LanguageAlreadySelected => "language already has a selected sense",
        })
    }
}

impl std::error::Error for LearningUnitError {}

/// Catalogue language tag as issued by the `language_profile` port (opaque here).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageTag(String);

impl LanguageTag {
    /// Accepts 2 to 35 ASCII letters, digits or hyphens.
    pub fn new(value: &str) -> Result<Self, LearningUnitError> {
        let well_formed = (2..=35).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !well_formed {
            return Err(LearningUnitError::InvalidLanguageTag);
        }
        Ok(Self(value.to_owned()))
    }

    /// The tag text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Positive `LanguageSet` version number (bigint compatible).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageSetVersion(u64);

impl LanguageSetVersion {
    /// Rejects `0` and values above `i64::MAX`.
    pub fn new(value: u64) -> Result<Self, LearningUnitError> {
        if value == 0 || value > i64::MAX as u64 {
            return Err(LearningUnitError::InvalidLanguageSetVersion);
        }
        Ok(Self(value))
    }

    /// The version number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One `LanguageSet` version with its languages, as read through the
/// `language_profile` port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageSetSnapshot {
    id: LanguageSetId,
    version: LanguageSetVersion,
    languages: BTreeSet<LanguageTag>,
}

impl LanguageSetSnapshot {
    /// Requires at least one language and no repeated language.
    pub fn new(
        id: LanguageSetId,
        version: LanguageSetVersion,
        languages: Vec<LanguageTag>,
    ) -> Result<Self, LearningUnitError> {
        let count = languages.len();
        let languages: BTreeSet<LanguageTag> = languages.into_iter().collect();
        if languages.is_empty() || languages.len() != count {
            return Err(LearningUnitError::InvalidLanguageSetLanguages);
        }
        Ok(Self {
            id,
            version,
            languages,
        })
    }

    /// `LanguageSet` identity.
    #[must_use]
    pub const fn id(&self) -> LanguageSetId {
        self.id
    }

    /// `LanguageSet` version.
    #[must_use]
    pub const fn version(&self) -> LanguageSetVersion {
        self.version
    }

    /// Languages of this version in tag order.
    pub fn languages(&self) -> impl Iterator<Item = &LanguageTag> {
        self.languages.iter()
    }

    fn contains(&self, language: &LanguageTag) -> bool {
        self.languages.contains(language)
    }
}

/// A `Sense` chosen for one language, with the `Concept` it belongs to as confirmed by
/// the `knowledge` port (`resolve_selection`, FR-004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenseSelection {
    /// Language of the `Sense`.
    pub language: LanguageTag,
    /// Selected `Sense`.
    pub sense_id: SenseId,
    /// `Concept` of the selected `Sense`.
    pub concept_id: ConceptId,
}

/// Status derived from the selections, never stored (DM-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitStatus {
    /// Every language of the `LanguageSet` version has a selected `Sense`.
    Ready,
    /// At least one language of the `LanguageSet` version has no selected `Sense`.
    Draft,
}

/// Result of a `confirm` transition at server commit time (DM-009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmed {
    /// Status before the confirmation.
    pub from: UnitStatus,
    /// Status after the confirmation.
    pub to: UnitStatus,
    /// Server commit time of the transition.
    pub at: ServerInstant,
}

/// A removed unit, for the deletion audit and `LearningUnitDeletedV1` (DM-009).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedUnit {
    /// The removed unit.
    pub unit_id: LearningUnitId,
    /// Owner of the removed unit.
    pub owner: ProductUserId,
    /// Senses the unit referenced.
    pub sense_ids: Vec<SenseId>,
    /// Server commit time of the deletion.
    pub at: ServerInstant,
}

/// A user's personal vocabulary entry for one `Concept`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningUnit {
    id: LearningUnitId,
    owner: ProductUserId,
    concept_id: ConceptId,
    language_set: LanguageSetSnapshot,
    typed_language: LanguageTag,
    selections: BTreeMap<LanguageTag, SenseId>,
    created_at: ServerInstant,
}

impl LearningUnit {
    /// `save`: creates a unit at server commit time `now` (DM-009).
    ///
    /// Rejects a typed language outside the set, a selection outside the set or of
    /// another `Concept`, and two selections for one language (DM-002).
    pub fn save(
        id: LearningUnitId,
        owner: ProductUserId,
        concept_id: ConceptId,
        language_set: LanguageSetSnapshot,
        typed_language: LanguageTag,
        selections: Vec<SenseSelection>,
        now: ServerInstant,
    ) -> Result<Self, LearningUnitError> {
        if !language_set.contains(&typed_language) {
            return Err(LearningUnitError::TypedLanguageOutsideSet);
        }
        let mut unit = Self {
            id,
            owner,
            concept_id,
            language_set,
            typed_language,
            selections: BTreeMap::new(),
            created_at: now,
        };
        for selection in selections {
            unit.add_selection(selection)?;
        }
        Ok(unit)
    }

    /// `confirm(language, SenseId)`: adds a selection for a language that has none, at
    /// server commit time `now` (DM-009).
    pub fn confirm(
        &mut self,
        selection: SenseSelection,
        now: ServerInstant,
    ) -> Result<Confirmed, LearningUnitError> {
        let from = self.status();
        self.add_selection(selection)?;
        Ok(Confirmed {
            from,
            to: self.status(),
            at: now,
        })
    }

    /// `delete`: removes the unit at server commit time `now` (DM-009).
    #[must_use]
    pub fn delete(self, now: ServerInstant) -> DeletedUnit {
        DeletedUnit {
            unit_id: self.id,
            owner: self.owner,
            sense_ids: self.selections.into_values().collect(),
            at: now,
        }
    }

    fn add_selection(&mut self, selection: SenseSelection) -> Result<(), LearningUnitError> {
        if !self.language_set.contains(&selection.language) {
            return Err(LearningUnitError::LanguageOutsideSet);
        }
        if selection.concept_id != self.concept_id {
            return Err(LearningUnitError::ConceptMismatch);
        }
        if self.selections.contains_key(&selection.language) {
            return Err(LearningUnitError::LanguageAlreadySelected);
        }
        self.selections
            .insert(selection.language, selection.sense_id);
        Ok(())
    }

    /// Derived status (DM-003).
    #[must_use]
    pub fn status(&self) -> UnitStatus {
        if self.missing_languages().next().is_none() {
            UnitStatus::Ready
        } else {
            UnitStatus::Draft
        }
    }

    /// Languages of the set version without a selected `Sense`, in tag order.
    pub fn missing_languages(&self) -> impl Iterator<Item = &LanguageTag> {
        self.language_set
            .languages()
            .filter(|language| !self.selections.contains_key(*language))
    }

    /// Unit identity.
    #[must_use]
    pub const fn id(&self) -> LearningUnitId {
        self.id
    }

    /// Owner.
    #[must_use]
    pub const fn owner(&self) -> ProductUserId {
        self.owner
    }

    /// The single `Concept` of the unit (DM-002).
    #[must_use]
    pub const fn concept_id(&self) -> ConceptId {
        self.concept_id
    }

    /// Creation-time `LanguageSet` version, never changed (DM-004).
    #[must_use]
    pub const fn language_set(&self) -> &LanguageSetSnapshot {
        &self.language_set
    }

    /// Language the user typed the form in.
    #[must_use]
    pub const fn typed_language(&self) -> &LanguageTag {
        &self.typed_language
    }

    /// Selected `Sense` per language, in tag order.
    #[must_use]
    pub const fn selections(&self) -> &BTreeMap<LanguageTag, SenseId> {
        &self.selections
    }

    /// Server creation time.
    #[must_use]
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(value: &str) -> LanguageTag {
        LanguageTag::new(value).expect("valid tag")
    }

    fn set(languages: &[&str]) -> LanguageSetSnapshot {
        LanguageSetSnapshot::new(
            LanguageSetId::from_bytes([1; 16]),
            LanguageSetVersion::new(1).expect("version"),
            languages.iter().map(|l| tag(l)).collect(),
        )
        .expect("set")
    }

    fn pick(language: &str, sense: u8, concept: ConceptId) -> SenseSelection {
        SenseSelection {
            language: tag(language),
            sense_id: SenseId::from_bytes([sense; 16]),
            concept_id: concept,
        }
    }

    const CONCEPT: ConceptId = ConceptId::from_bytes([7; 16]);

    fn save(selections: Vec<SenseSelection>) -> Result<LearningUnit, LearningUnitError> {
        LearningUnit::save(
            LearningUnitId::from_bytes([2; 16]),
            ProductUserId::from_bytes([3; 16]),
            CONCEPT,
            set(&["en", "ru", "sr-Cyrl"]),
            tag("en"),
            selections,
            ServerInstant::from_unix_micros(10),
        )
    }

    #[test]
    fn status_is_draft_until_every_language_is_selected() {
        let mut unit = save(vec![pick("en", 1, CONCEPT), pick("ru", 2, CONCEPT)]).expect("saved");
        assert_eq!(unit.status(), UnitStatus::Draft);
        assert_eq!(
            unit.missing_languages().collect::<Vec<_>>(),
            [&tag("sr-Cyrl")]
        );

        let at = ServerInstant::from_unix_micros(20);
        let confirmed = unit
            .confirm(pick("sr-Cyrl", 3, CONCEPT), at)
            .expect("confirmed");
        assert_eq!(
            confirmed,
            Confirmed {
                from: UnitStatus::Draft,
                to: UnitStatus::Ready,
                at
            }
        );
        assert_eq!(unit.created_at(), ServerInstant::from_unix_micros(10));
    }

    #[test]
    fn selections_violating_dm_002_are_rejected() {
        let other = ConceptId::from_bytes([8; 16]);
        assert_eq!(
            save(vec![pick("sr-Latn", 1, CONCEPT)]),
            Err(LearningUnitError::LanguageOutsideSet)
        );
        assert_eq!(
            save(vec![pick("ru", 1, other)]),
            Err(LearningUnitError::ConceptMismatch)
        );
        assert_eq!(
            save(vec![pick("ru", 1, CONCEPT), pick("ru", 2, CONCEPT)]),
            Err(LearningUnitError::LanguageAlreadySelected)
        );
    }

    #[test]
    fn delete_reports_referenced_senses() {
        let unit = save(vec![pick("en", 1, CONCEPT)]).expect("saved");
        let deleted = unit.delete(ServerInstant::from_unix_micros(30));
        assert_eq!(deleted.sense_ids, [SenseId::from_bytes([1; 16])]);
        assert_eq!(deleted.at, ServerInstant::from_unix_micros(30));
    }
}
