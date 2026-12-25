//! Feature 028 joined result (T003, FR-004, FR-005, FR-006, FR-009, data-model.md,
//! Joined result).
//!
//! The groups answered, led, earlier and own are joined: each `Concept` once at its
//! first group, translated resolved meanings, translated own meanings, other resolved
//! meanings, other own meanings, at most 60 meanings without ever leaving out an own
//! meaning, and the outcome of the joined list. Equal input gives equal output.

use std::collections::BTreeMap;

use knowledge::application::join_result::{JoinGroups, MAX_JOINED_MEANINGS, join_result};
use knowledge::application::lookup::{Cue, LookupRequest, LookupResult, Meaning, SenseView};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::domain::concept::ConceptId;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::{LexicalCategory, SubjectType};
use knowledge::domain::sense::{Gloss, SenseId, SenseStatus};

struct AnyLanguage;

impl LanguageCatalogue for AnyLanguage {
    fn contains(&self, _: &str) -> bool {
        true
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &AnyLanguage).expect("tag")
}

fn request() -> LookupRequest {
    LookupRequest {
        language: lang("en"),
        form: "colours".to_owned(),
        native_language: lang("ru"),
        requested_languages: vec![lang("ru"), lang("sr-Latn")],
    }
}

fn bytes(id: u16, kind: u8) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[0] = kind;
    bytes[1..3].copy_from_slice(&id.to_be_bytes());
    bytes
}

fn view(id: u16, kind: u8, language: &str, form: &str) -> SenseView {
    SenseView {
        sense_id: SenseId::from_bytes(bytes(id, kind)),
        language: lang(language),
        display_form: form.to_owned(),
        status: SenseStatus::Candidate,
        provenance: Vec::new(),
    }
}

/// A meaning of `concept` with the English `gloss`, translated into `languages`.
fn meaning_in(concept: u16, gloss: &str, languages: &[&str]) -> Meaning {
    let translations: BTreeMap<LanguageTag, Vec<SenseView>> = languages
        .iter()
        .map(|language| (lang(language), vec![view(concept, 2, language, "t")]))
        .collect();
    let preselected = translations
        .iter()
        .map(|(language, views)| (language.clone(), views[0].sense_id))
        .collect();
    Meaning {
        concept_id: ConceptId::from_bytes(bytes(concept, 0)),
        subject_type: SubjectType::Word,
        category: Some(LexicalCategory::Noun),
        typed: view(concept, 1, "en", "w"),
        cue: Cue::Gloss(Gloss::parse(gloss).expect("gloss")),
        gloss_en: Gloss::parse(gloss).expect("gloss"),
        missing_languages: ["ru", "sr-Latn"]
            .into_iter()
            .filter(|language| !languages.contains(language))
            .map(lang)
            .collect(),
        translations,
        preselected,
        support_count: 1,
    }
}

/// A meaning of `concept`, translated into Russian when `translated`.
fn meaning(concept: u16, translated: bool) -> Meaning {
    let languages: &[&str] = if translated { &["ru"] } else { &[] };
    meaning_in(concept, &format!("gloss {concept}"), languages)
}

fn result(meanings: Vec<Meaning>) -> LookupResult {
    LookupResult {
        outcome: LookupOutcome::Partial,
        meanings,
    }
}

/// Meanings of concepts `from..to`, translated when `translated`.
fn range(from: u16, to: u16, translated: bool) -> Vec<Meaning> {
    (from..to).map(|id| meaning(id, translated)).collect()
}

fn concepts(result: &LookupResult) -> Vec<u16> {
    result
        .meanings
        .iter()
        .map(|meaning| {
            let id = meaning.concept_id.as_bytes();
            u16::from_be_bytes([id[1], id[2]])
        })
        .collect()
}

fn join(
    answered: &LookupResult,
    led: Option<&LookupResult>,
    earlier: Option<&LookupResult>,
    own: &LookupResult,
) -> LookupResult {
    join_result(
        &request(),
        &JoinGroups {
            answered,
            led,
            earlier,
            own,
        },
    )
}

#[test]
fn the_limit_is_sixty() {
    assert_eq!(MAX_JOINED_MEANINGS, 60);
}

#[test]
fn translated_resolved_then_translated_own_then_other_resolved_then_other_own() {
    let answered = result(vec![meaning(1, false), meaning(2, true), meaning(3, true)]);
    let led = result(vec![meaning(11, true), meaning(12, false)]);
    let earlier = result(vec![meaning(21, false), meaning(22, true)]);
    let own = result(vec![
        meaning(31, false),
        meaning(32, true),
        meaning(33, false),
    ]);

    let joined = join(&answered, Some(&led), Some(&earlier), &own);

    assert_eq!(concepts(&joined), vec![2, 3, 11, 22, 32, 1, 12, 21, 31, 33]);
}

#[test]
fn absent_groups_are_skipped() {
    let answered = result(vec![meaning(1, false), meaning(2, true)]);
    let own = result(vec![meaning(31, true)]);

    let joined = join(&answered, None, None, &own);

    assert_eq!(concepts(&joined), vec![2, 31, 1]);
}

#[test]
fn a_concept_in_two_groups_stays_once_at_its_first_group() {
    let answered = result(vec![meaning(1, false), meaning(5, true)]);
    let led = result(vec![meaning(5, true), meaning(6, false)]);
    let earlier = result(vec![meaning(6, false), meaning(7, false)]);
    // The typed form reaches concept 1 too; it is listed with the answered word.
    let own = result(vec![meaning(1, false), meaning(31, false)]);

    let joined = join(&answered, Some(&led), Some(&earlier), &own);

    assert_eq!(concepts(&joined), vec![5, 1, 6, 7, 31]);
    assert_eq!(joined.meanings[1], answered.meanings[0]);
    assert_eq!(joined.meanings[0], answered.meanings[1]);
}

#[test]
fn equal_glosses_of_different_concepts_both_stay_unchanged() {
    let resolved = meaning_in(1, "a colour", &["ru"]);
    let own = meaning_in(2, "a colour", &[]);

    let joined = join(
        &result(vec![resolved.clone()]),
        None,
        None,
        &result(vec![own.clone()]),
    );

    assert_eq!(joined.meanings, vec![resolved, own]);
}

#[test]
fn fifty_nine_and_sixty_meanings_all_stay() {
    let answered = result(range(1, 21, true));
    let led = result(range(101, 121, false));
    let nineteen = result(range(201, 220, false));
    let twenty = result(range(201, 221, false));
    let no_own = result(Vec::new());

    let fifty_nine = join(&answered, Some(&led), Some(&nineteen), &no_own);
    let sixty = join(&answered, Some(&led), Some(&twenty), &no_own);

    assert_eq!(fifty_nine.meanings.len(), 59);
    assert_eq!(sixty.meanings.len(), 60);
    let mut expected: Vec<u16> = (1..21).chain(101..121).chain(201..221).collect();
    assert_eq!(concepts(&sixty), expected);
    expected.pop();
    assert_eq!(concepts(&fifty_nine), expected);
}

#[test]
fn the_sixty_first_meaning_is_the_last_untranslated_resolved_one() {
    let answered = result(range(1, 21, true));
    let led = result(range(101, 121, false));
    let earlier = result(range(201, 221, false));
    let own = result(vec![meaning(301, false)]);

    let joined = join(&answered, Some(&led), Some(&earlier), &own);

    assert_eq!(joined.meanings.len(), 60);
    let expected: Vec<u16> = (1..21)
        .chain(101..121)
        .chain(201..220)
        .chain([301])
        .collect();
    assert_eq!(concepts(&joined), expected);
}

#[test]
fn twenty_own_meanings_all_stay_and_translated_resolved_ones_go_last() {
    // 45 translated and 15 untranslated resolved meanings leave room for 40.
    let answered = result(range(1, 21, true));
    let led = result(range(101, 121, true));
    let earlier = result(
        range(201, 206, true)
            .into_iter()
            .chain(range(206, 221, false))
            .collect(),
    );
    let own = result(
        range(301, 311, true)
            .into_iter()
            .chain(range(311, 321, false))
            .collect(),
    );

    let joined = join(&answered, Some(&led), Some(&earlier), &own);

    assert_eq!(joined.meanings.len(), MAX_JOINED_MEANINGS);
    let expected: Vec<u16> = (1..21)
        .chain(101..121)
        .chain(301..311)
        .chain(311..321)
        .collect();
    assert_eq!(concepts(&joined), expected);
}

#[test]
fn the_outcome_is_computed_from_the_joined_list() {
    let answered = result(vec![meaning_in(1, "a", &["ru"])]);
    let own = result(vec![meaning_in(2, "b", &["sr-Latn"])]);

    let covered = join(&answered, None, None, &own);
    let partial = join(&answered, None, None, &result(Vec::new()));
    let empty = join(&result(Vec::new()), None, None, &result(Vec::new()));
    let unavailable = LookupResult {
        outcome: LookupOutcome::SourceUnavailable,
        meanings: Vec::new(),
    };
    let failed = join(&answered, Some(&unavailable), None, &result(Vec::new()));
    let failed_but_covered = join(&answered, None, Some(&unavailable), &own);

    assert_eq!(covered.outcome, LookupOutcome::Found);
    assert_eq!(partial.outcome, LookupOutcome::Partial);
    assert_eq!(empty.outcome, LookupOutcome::NotFound);
    assert_eq!(failed.outcome, LookupOutcome::SourceUnavailable);
    assert_eq!(failed_but_covered.outcome, LookupOutcome::Found);
}

#[test]
fn equal_input_gives_equal_output() {
    let answered = result(vec![meaning(1, false), meaning(2, true)]);
    let led = result(vec![meaning(2, true), meaning(11, false)]);
    let earlier = result(range(21, 41, false));
    let own = result(range(31, 51, true));

    let first = join(&answered, Some(&led), Some(&earlier), &own);
    let second = join(
        &answered.clone(),
        Some(&led.clone()),
        Some(&earlier.clone()),
        &own.clone(),
    );

    assert_eq!(first, second);
}
