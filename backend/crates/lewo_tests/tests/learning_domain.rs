//! Feature 018 learning domain invariants (T015, AC-US4-001, DM-002, DM-003).
//!
//! DM-003 / AC-US4-001: a `LearningUnit` is `Ready` exactly when every language of its
//! `LanguageSet` version has a selected `Sense`, otherwise `Draft`. DM-002: a selection for
//! a language outside the set version is rejected. Property cases are generated from fixed
//! seeds so every run checks the same cases; sets have 2–7 catalogue languages (spec
//! verification table).

use std::collections::BTreeSet;

use learning::domain::learning_unit::{
    ConceptId, Confirmed, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
    LearningUnit, LearningUnitError, LearningUnitId, SenseId, SenseSelection, UnitStatus,
};
use shared_kernel::{ProductUserId, ServerInstant};

const LANGUAGES: [&str; 8] = ["en", "fr", "it", "pt", "ru", "sr", "he", "ar"];
const PROPERTY_CASES: u64 = 256;

/// SplitMix64: a small deterministic generator for reproducible property cases.
struct Cases(u64);

impl Cases {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).expect("bound fits usize")
    }

    fn id(&mut self) -> [u8; 16] {
        let mut bytes = [0_u8; 16];
        bytes[..8].copy_from_slice(&self.next().to_le_bytes());
        bytes[8..].copy_from_slice(&self.next().to_le_bytes());
        bytes
    }

    /// Splits the catalogue into a set of 2–7 distinct languages and the languages
    /// outside it (at least one, since the catalogue has 8).
    fn languages(&mut self) -> (Vec<&'static str>, Vec<&'static str>) {
        let count = 2 + self.below(6);
        let mut pool = LANGUAGES.to_vec();
        let mut chosen = Vec::with_capacity(count);
        for _ in 0..count {
            chosen.push(pool.swap_remove(self.below(pool.len())));
        }
        (chosen, pool)
    }

    /// The items in a random order.
    fn shuffled<T>(&mut self, mut items: Vec<T>) -> Vec<T> {
        for index in (1..items.len()).rev() {
            let other = self.below(index + 1);
            items.swap(index, other);
        }
        items
    }
}

fn tag(value: &str) -> LanguageTag {
    LanguageTag::new(value).expect("valid tag")
}

fn language_set(cases: &mut Cases, languages: &[&str]) -> LanguageSetSnapshot {
    let version = 1 + u64::try_from(cases.below(1_000)).expect("small version");
    LanguageSetSnapshot::new(
        LanguageSetId::from_bytes(cases.id()),
        LanguageSetVersion::new(version).expect("valid version"),
        languages.iter().map(|language| tag(language)).collect(),
    )
    .expect("valid language set")
}

fn pick(cases: &mut Cases, language: &str, concept: ConceptId) -> SenseSelection {
    SenseSelection {
        language: tag(language),
        sense_id: SenseId::from_bytes(cases.id()),
        concept_id: concept,
    }
}

fn save(
    cases: &mut Cases,
    concept: ConceptId,
    set: LanguageSetSnapshot,
    typed: &str,
    selections: Vec<SenseSelection>,
) -> Result<LearningUnit, LearningUnitError> {
    LearningUnit::save(
        LearningUnitId::from_bytes(cases.id()),
        ProductUserId::from_bytes(cases.id()),
        concept,
        set,
        tag(typed),
        selections,
        ServerInstant::from_unix_micros(1_766_000_000_000_000),
    )
}

fn expected_status(set: &[&str], selected: &BTreeSet<&str>) -> UnitStatus {
    if set.iter().all(|language| selected.contains(language)) {
        UnitStatus::Ready
    } else {
        UnitStatus::Draft
    }
}

fn missing(unit: &LearningUnit) -> BTreeSet<String> {
    unit.missing_languages()
        .map(|language| language.as_str().to_owned())
        .collect()
}

// DM-003 / AC-US4-001 -------------------------------------------------------------------

#[test]
fn ready_holds_exactly_when_every_set_language_has_a_selection() {
    let mut cases = Cases(0x0180_1001);
    for _ in 0..PROPERTY_CASES {
        let (set, _) = cases.languages();
        let concept = ConceptId::from_bytes(cases.id());
        let order = cases.shuffled(set.clone());
        let saved_count = cases.below(set.len() + 1);
        let (at_save, later) = order.split_at(saved_count);

        let selections = at_save
            .iter()
            .map(|language| pick(&mut cases, language, concept))
            .collect();
        let snapshot = language_set(&mut cases, &set);
        let typed = set[cases.below(set.len())];
        let mut unit = save(&mut cases, concept, snapshot, typed, selections).expect("saved");

        let mut selected: BTreeSet<&str> = at_save.iter().copied().collect();
        assert_eq!(unit.status(), expected_status(&set, &selected));
        for language in later {
            let before = expected_status(&set, &selected);
            let at = ServerInstant::from_unix_micros(
                1_766_000_000_000_000 + i64::try_from(cases.below(1_000_000)).expect("small"),
            );
            let confirmed = unit
                .confirm(pick(&mut cases, language, concept), at)
                .expect("confirmed");
            selected.insert(language);
            let after = expected_status(&set, &selected);
            assert_eq!(
                confirmed,
                Confirmed {
                    from: before,
                    to: after,
                    at
                }
            );
            assert_eq!(unit.status(), after);
            let expected_missing: BTreeSet<String> = set
                .iter()
                .filter(|language| !selected.contains(*language))
                .map(|language| (*language).to_owned())
                .collect();
            assert_eq!(missing(&unit), expected_missing);
        }
        assert_eq!(unit.status(), UnitStatus::Ready);
        assert_eq!(unit.selections().len(), set.len());
        assert!(missing(&unit).is_empty());
    }
}

#[test]
fn a_unit_missing_any_set_language_is_draft() {
    let mut cases = Cases(0x0180_1002);
    for _ in 0..PROPERTY_CASES {
        let (set, _) = cases.languages();
        let concept = ConceptId::from_bytes(cases.id());
        let absent = set[cases.below(set.len())];
        let selections = cases
            .shuffled(set.clone())
            .into_iter()
            .filter(|language| *language != absent)
            .map(|language| pick(&mut cases, language, concept))
            .collect();
        let snapshot = language_set(&mut cases, &set);
        let typed = set[cases.below(set.len())];
        let unit = save(&mut cases, concept, snapshot, typed, selections).expect("saved");

        assert_eq!(unit.status(), UnitStatus::Draft);
        assert_eq!(missing(&unit), BTreeSet::from([absent.to_owned()]));
    }
}

// DM-002 --------------------------------------------------------------------------------

#[test]
fn a_selection_for_a_language_outside_the_set_is_rejected() {
    let mut cases = Cases(0x0180_1003);
    for _ in 0..PROPERTY_CASES {
        let (set, outside) = cases.languages();
        let concept = ConceptId::from_bytes(cases.id());
        let stranger = outside[cases.below(outside.len())];
        let typed = set[cases.below(set.len())];

        // At save: an outside language anywhere among otherwise valid selections.
        let mut selections: Vec<SenseSelection> = set
            .iter()
            .take(cases.below(set.len() + 1))
            .map(|language| pick(&mut cases, language, concept))
            .collect();
        let position = cases.below(selections.len() + 1);
        selections.insert(position, pick(&mut cases, stranger, concept));
        let snapshot = language_set(&mut cases, &set);
        assert_eq!(
            save(&mut cases, concept, snapshot, typed, selections),
            Err(LearningUnitError::LanguageOutsideSet)
        );

        // At confirm: the rejected selection leaves the unit unchanged.
        let partial = cases.below(set.len() + 1);
        let selections = set[..partial]
            .iter()
            .map(|language| pick(&mut cases, language, concept))
            .collect();
        let snapshot = language_set(&mut cases, &set);
        let mut unit = save(&mut cases, concept, snapshot, typed, selections).expect("saved");
        let before = unit.clone();
        assert_eq!(
            unit.confirm(
                pick(&mut cases, stranger, concept),
                ServerInstant::from_unix_micros(1_766_000_000_000_001),
            ),
            Err(LearningUnitError::LanguageOutsideSet)
        );
        assert_eq!(unit, before);
        assert!(
            unit.selections()
                .keys()
                .all(|language| set.contains(&language.as_str()))
        );
    }
}
