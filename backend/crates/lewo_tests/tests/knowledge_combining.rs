//! Feature 018 combining rule `knowledge-combining/1` (T020, ADR 0003 section 4, DM-008).
//!
//! Two in-test sources answer one lookup through the `KnowledgeSource` port, and
//! their answers are combined in registry order. Agreeing results give a support
//! count of 2, partial results merge their languages into one concept,
//! conflicting results stay separate, and repeated runs give identical output.
//! Forms that differ only in stress share one search key but not their match
//! key, and combining does not join two sources by them (feature 020 FR-003).
//! A derived form keeps its derivation in the support of the source that derived
//! it and counts as one support like a listed form (feature 020 FR-008, DM-003).

use async_trait::async_trait;
use knowledge::application::combine::{CombinedResult, SourceContribution, combine};
use knowledge::application::ports::{
    KnowledgeSource, PrivacyClass, SourceAnswer, SourceDeclaration, SourceError, SourceKind,
    SourceRequest, SourceSense, SourceTranslation, StoragePermission,
};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::LexicalCategory;
use knowledge::domain::provenance::{
    AttributionUrl, Derivation, Licence, RuleVersion, SourceId, SourceVersionId,
};
use knowledge::domain::sense::Gloss;

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "sr-Cyrl" | "sr-Latn")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("language tag")
}

/// In-test source that answers every request with fixed senses, keeping only
/// translations into the requested languages.
struct FixedSource {
    declaration: SourceDeclaration,
    version: SourceVersionId,
    senses: Vec<SourceSense>,
}

#[async_trait]
impl KnowledgeSource for FixedSource {
    fn declaration(&self) -> &SourceDeclaration {
        &self.declaration
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        let senses = self
            .senses
            .iter()
            .cloned()
            .map(|mut sense| {
                sense
                    .translations
                    .retain(|translation| request.target_languages.contains(&translation.language));
                sense
            })
            .collect();
        Ok(SourceAnswer {
            source_version_id: self.version,
            senses,
        })
    }
}

fn fixed_source(id: &str, version: u8, senses: Vec<SourceSense>) -> FixedSource {
    FixedSource {
        declaration: SourceDeclaration {
            source_id: SourceId::parse(id).expect("source id"),
            declaration_version: 1,
            licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
            storage_permission: StoragePermission::Store,
            kind: SourceKind::Dictionary,
            languages: vec![
                "en".to_owned(),
                "ru".to_owned(),
                "sr-Cyrl".to_owned(),
                "sr-Latn".to_owned(),
            ],
            privacy_class: PrivacyClass::Local,
            quota: None,
            attribution_template: "https://example.org/{form}".to_owned(),
        },
        version: SourceVersionId::from_bytes([version; 16]),
        senses,
    }
}

fn sense(
    key: &str,
    form: &str,
    category: LexicalCategory,
    translations: &[(&str, &str)],
) -> SourceSense {
    SourceSense {
        source_sense_key: key.to_owned(),
        display_form: form.to_owned(),
        derivation: None,
        lexical_category: category,
        gloss: Gloss::parse(&format!("gloss {key}")).expect("gloss"),
        attribution_url: AttributionUrl::parse(&format!("https://example.org/{key}"))
            .expect("attribution url"),
        translations: translations
            .iter()
            .map(|(tag, form)| SourceTranslation {
                language: lang(tag),
                display_form: (*form).to_owned(),
                derivation: None,
            })
            .collect(),
    }
}

/// Asks both sources for English "dog" into Russian and Serbian Latin and combines
/// their answers in registry order.
async fn lookup_and_combine(sources: &[&FixedSource]) -> CombinedResult {
    let targets = [lang("ru"), lang("sr-Latn")];
    let request = SourceRequest {
        language: lang("en"),
        lookup_key: "dog".to_owned(),
        target_languages: targets.to_vec(),
    };
    let mut contributions = Vec::new();
    for source in sources {
        let answer = source.lookup(&request).await.expect("source answer");
        contributions.push(SourceContribution {
            source_id: source.declaration().source_id.clone(),
            answer,
        });
    }
    combine(&lang("en"), &targets, &[], &contributions)
}

fn sense_counts(result: &CombinedResult, concept: usize) -> Vec<(String, String, usize)> {
    result.concepts[concept]
        .senses
        .iter()
        .map(|sense| {
            (
                sense.language.as_str().to_owned(),
                sense.normalized_form.clone(),
                sense.support_count(),
            )
        })
        .collect()
}

fn counts(expected: &[(&str, &str, usize)]) -> Vec<(String, String, usize)> {
    expected
        .iter()
        .map(|(language, form, count)| ((*language).to_owned(), (*form).to_owned(), *count))
        .collect()
}

#[tokio::test]
async fn agreeing_results_give_support_count_two() {
    let noun = LexicalCategory::Noun;
    let first = fixed_source(
        "first",
        1,
        vec![sense(
            "f1",
            "dog",
            noun,
            &[("ru", "собака"), ("sr-Latn", "pas")],
        )],
    );
    let second = fixed_source(
        "second",
        2,
        vec![sense(
            "s1",
            "Dog",
            noun,
            &[("ru", "Собака"), ("sr-Latn", "Pas")],
        )],
    );

    let result = lookup_and_combine(&[&first, &second]).await;

    assert_eq!(result.concepts.len(), 1);
    let concept = &result.concepts[0];
    assert_eq!(concept.support_count(), 2);
    assert_eq!(concept.gloss.as_str(), "gloss f1");
    assert_eq!(
        sense_counts(&result, 0),
        counts(&[("en", "dog", 2), ("ru", "собака", 2), ("sr-Latn", "pas", 2)])
    );
    let support: Vec<&str> = concept.senses[0]
        .support
        .iter()
        .map(|support| support.source_id.as_str())
        .collect();
    assert_eq!(support, ["first", "second"]);
    assert!(result.missing_languages.is_empty());
}

#[tokio::test]
async fn partial_results_merge_languages() {
    let noun = LexicalCategory::Noun;
    // The first source knows only Russian; the second adds Serbian Latin. Both
    // are asked for Russian and Serbian Latin, and an untargeted Serbian
    // Cyrillic form is dropped.
    let first = fixed_source(
        "first",
        1,
        vec![sense(
            "f1",
            "dog",
            noun,
            &[("ru", "собака"), ("sr-Cyrl", "пас")],
        )],
    );
    let second = fixed_source(
        "second",
        2,
        vec![sense(
            "s1",
            "dog",
            noun,
            &[("ru", "собака"), ("sr-Latn", "pas")],
        )],
    );

    let alone = lookup_and_combine(&[&first]).await;
    assert_eq!(alone.missing_languages, [lang("sr-Latn")]);

    let result = lookup_and_combine(&[&first, &second]).await;

    assert_eq!(result.concepts.len(), 1);
    let concept = &result.concepts[0];
    assert!(concept.missing_languages.is_empty());
    assert!(result.missing_languages.is_empty());
    assert_eq!(
        sense_counts(&result, 0),
        counts(&[("en", "dog", 2), ("ru", "собака", 2), ("sr-Latn", "pas", 1)])
    );
}

#[tokio::test]
async fn conflicting_results_stay_separate() {
    // Same headword, but the sources disagree: a different category, and an
    // equal category with no equal translation.
    let first = fixed_source(
        "first",
        1,
        vec![sense(
            "f1",
            "dog",
            LexicalCategory::Noun,
            &[("ru", "собака")],
        )],
    );
    let second = fixed_source(
        "second",
        2,
        vec![
            sense("s1", "dog", LexicalCategory::Verb, &[("ru", "собака")]),
            sense("s2", "dog", LexicalCategory::Noun, &[("ru", "пёс")]),
        ],
    );

    let result = lookup_and_combine(&[&first, &second]).await;

    assert_eq!(result.concepts.len(), 3);
    assert!(
        result
            .concepts
            .iter()
            .all(|concept| concept.support_count() == 1 && concept.existing_id.is_none())
    );
    let glosses: Vec<&str> = result
        .concepts
        .iter()
        .map(|concept| concept.gloss.as_str())
        .collect();
    assert_eq!(glosses, ["gloss f1", "gloss s1", "gloss s2"]);
    assert_eq!(result.missing_languages, [lang("sr-Latn")]);
}

#[tokio::test]
async fn repeated_runs_give_identical_output() {
    let noun = LexicalCategory::Noun;
    let first = fixed_source(
        "first",
        1,
        vec![
            sense("f1", "dog", noun, &[("ru", "собака")]),
            sense("f2", "dog", LexicalCategory::Verb, &[("ru", "выслеживать")]),
        ],
    );
    let second = fixed_source(
        "second",
        2,
        vec![sense(
            "s1",
            "dog",
            noun,
            &[("ru", "собака"), ("sr-Latn", "pas")],
        )],
    );

    let baseline = lookup_and_combine(&[&first, &second]).await;
    for _ in 0..5 {
        assert_eq!(lookup_and_combine(&[&first, &second]).await, baseline);
    }
    assert_eq!(baseline.concepts.len(), 2);
}

#[tokio::test]
async fn stress_variants_do_not_join_sources() {
    let noun = LexicalCategory::Noun;
    // `за́мок` (castle) and `замо́к` (lock) share the search key `замок`.
    let castle = "за\u{301}мок";
    let lock = "замо\u{301}к";
    let first = fixed_source(
        "first",
        1,
        vec![sense("f1", "dog", noun, &[("ru", castle)])],
    );
    let second = fixed_source("second", 2, vec![sense("s1", "dog", noun, &[("ru", lock)])]);

    let result = lookup_and_combine(&[&first, &second]).await;

    assert_eq!(result.concepts.len(), 2);
    assert_eq!(
        sense_counts(&result, 0),
        counts(&[("en", "dog", 1), ("ru", castle, 1)])
    );
    assert_eq!(
        sense_counts(&result, 1),
        counts(&[("en", "dog", 1), ("ru", lock, 1)])
    );

    // One source listing both forms under one meaning keeps two senses.
    let both = fixed_source(
        "both",
        3,
        vec![sense("b1", "dog", noun, &[("ru", castle), ("ru", lock)])],
    );
    let result = lookup_and_combine(&[&both]).await;
    assert_eq!(
        sense_counts(&result, 0),
        counts(&[("en", "dog", 1), ("ru", castle, 1), ("ru", lock, 1)])
    );
}

#[test]
fn derived_form_keeps_its_derivation_and_counts_one_support() {
    let noun = LexicalCategory::Noun;
    let derivation = Derivation {
        rule: RuleVersion::parse("sr-cyrl-latn/1").expect("rule version"),
        derived_from: "љубав".to_owned(),
    };
    let mut first = sense(
        "f1",
        "love",
        noun,
        &[("sr-Cyrl", "љубав"), ("sr-Latn", "ljubav")],
    );
    first.translations[1].derivation = Some(derivation.clone());
    let second = sense("s1", "love", noun, &[("sr-Latn", "Ljubav")]);
    let contribution = |id: &str, version: u8, sense: &SourceSense| SourceContribution {
        source_id: SourceId::parse(id).expect("source id"),
        answer: SourceAnswer {
            source_version_id: SourceVersionId::from_bytes([version; 16]),
            senses: vec![sense.clone()],
        },
    };
    let targets = [lang("sr-Cyrl"), lang("sr-Latn")];
    let derivations = |result: &CombinedResult, form: &str| -> Vec<(String, Option<Derivation>)> {
        result.concepts[0]
            .senses
            .iter()
            .find(|sense| sense.normalized_form == form)
            .expect("sense of form")
            .support
            .iter()
            .map(|support| {
                (
                    support.source_id.as_str().to_owned(),
                    support.derivation.clone(),
                )
            })
            .collect()
    };

    // The derived sense has its own provenance with the rule and Cyrillic form,
    // and a support count of 1.
    let alone = combine(
        &lang("en"),
        &targets,
        &[],
        &[contribution("first", 1, &first)],
    );
    assert_eq!(
        sense_counts(&alone, 0),
        counts(&[
            ("en", "love", 1),
            ("sr-Cyrl", "љубав", 1),
            ("sr-Latn", "ljubav", 1)
        ])
    );
    assert_eq!(
        derivations(&alone, "ljubav"),
        [("first".to_owned(), Some(derivation.clone()))]
    );
    assert_eq!(derivations(&alone, "љубав"), [("first".to_owned(), None)]);
    assert_eq!(derivations(&alone, "love"), [("first".to_owned(), None)]);

    // A source that lists the same form adds one support without a derivation.
    let both = combine(
        &lang("en"),
        &targets,
        &[],
        &[
            contribution("first", 1, &first),
            contribution("second", 2, &second),
        ],
    );
    assert_eq!(both.concepts.len(), 1);
    assert_eq!(
        derivations(&both, "ljubav"),
        [
            ("first".to_owned(), Some(derivation)),
            ("second".to_owned(), None),
        ]
    );
}
