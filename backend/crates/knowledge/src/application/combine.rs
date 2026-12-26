//! Combining rule `knowledge-combining/1` (ADR 0003 section 4, DM-008).
//!
//! Combining is deterministic, in-memory code without AI. It takes the answers of
//! the sources asked for one lookup, in registry order, and the `Concept`s already
//! in the knowledge base. Each candidate source sense is matched to a concept by
//! the first signal that names exactly one concept:
//!
//! 1. the same source sense identifier (source id plus source sense key);
//! 2. the same lexical category plus one or more equal normalized translations;
//! 3. back-translations that contain the pivot `Lexeme` of the concept.
//!
//! A signal that names several concepts is ambiguous and decides nothing. Signals 2
//! and 3 never join a concept that already holds another sense of the same source,
//! because that source keeps the two meanings apart. A candidate that no signal
//! matches creates a new concept, so conflicting results stay separate.
//!
//! Matching compares match keys of `lexeme-normalization/2`, equal to the lookup
//! keys of rule 1, which include the Serbian Cyrillic–Latin mapping. Search keys,
//! which drop stress marks, are not compared, so `за́мок` and `замо́к` never join
//! two concepts (feature 020 FR-003). Storage identity uses the normalized form: an
//! equal translation from several sources is one combined sense whose support
//! lists every confirming source once. The first source in registry order gives
//! a concept its gloss. Identifiers are not issued here; new concepts are
//! identified by their source sense references for natural-key upserts.

use crate::application::ports::source::SourceAnswer;
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::LexicalCategory;
use crate::domain::normalization::{NormalizationError, NormalizedForm, normalize};
use crate::domain::provenance::{AttributionUrl, Derivation, SourceId, SourceVersionId};
use crate::domain::sense::Gloss;

/// Versioned identifier of this rule, recorded with every stored record.
pub const KNOWLEDGE_COMBINING_RULE: &str = "knowledge-combining/1";

/// A form in one language reduced to its `lexeme-normalization/2` match key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchKey {
    language: LanguageTag,
    key: String,
}

impl MatchKey {
    /// Normalizes `form` in `language` and keeps its match key.
    pub fn new(language: LanguageTag, form: &str) -> Result<Self, NormalizationError> {
        let key = normalize(language.as_str(), form)?.match_key().to_owned();
        Ok(Self { language, key })
    }

    #[must_use]
    pub const fn language(&self) -> &LanguageTag {
        &self.language
    }

    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

/// One sense inside one source.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceSenseRef {
    pub source_id: SourceId,
    pub source_sense_key: String,
}

/// A concept already stored in the knowledge base, as seen by matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingConcept {
    pub id: ConceptId,
    /// Lexical category of the pivot lexeme.
    pub category: LexicalCategory,
    /// The lexeme the concept was first looked up by.
    pub pivot: MatchKey,
    pub source_senses: Vec<SourceSenseRef>,
    /// Match keys of every sense of the concept.
    pub forms: Vec<MatchKey>,
}

/// The answer of one source, given in registry order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceContribution {
    pub source_id: SourceId,
    pub answer: SourceAnswer,
}

/// One source confirming a combined sense; the base of its provenance entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SenseSupport {
    pub source_id: SourceId,
    pub source_version_id: SourceVersionId,
    pub attribution_url: AttributionUrl,
    /// Set when the source derived the form of this sense instead of listing it
    /// (feature 020 FR-008). A derived form counts as one support like any other
    /// (DM-003).
    pub derivation: Option<Derivation>,
}

/// A sense of a combined concept, stored once per lexeme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinedSense {
    pub language: LanguageTag,
    pub normalized_form: String,
    pub display_form: String,
    pub category: LexicalCategory,
    /// Confirming sources in registry order, each source once.
    pub support: Vec<SenseSupport>,
}

impl CombinedSense {
    /// Number of independent sources that confirm this sense.
    #[must_use]
    pub fn support_count(&self) -> usize {
        self.support.len()
    }
}

/// A concept that received at least one source sense in this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinedConcept {
    /// The stored concept matched, or `None` for a new concept.
    pub existing_id: Option<ConceptId>,
    pub category: LexicalCategory,
    pub gloss: Gloss,
    /// Every source sense of the concept, stored ones first.
    pub source_senses: Vec<SourceSenseRef>,
    pub senses: Vec<CombinedSense>,
    /// Requested languages for which the concept has no sense.
    pub missing_languages: Vec<LanguageTag>,
}

impl CombinedConcept {
    /// Number of independent sources that confirm any sense of this concept.
    #[must_use]
    pub fn support_count(&self) -> usize {
        let mut sources: Vec<&SourceId> = self
            .senses
            .iter()
            .flat_map(|sense| sense.support.iter().map(|support| &support.source_id))
            .collect();
        sources.sort_unstable();
        sources.dedup();
        sources.len()
    }
}

/// Output of [`combine`] (data-model.md `CombinedResult`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinedResult {
    /// Concepts in order of their first source sense.
    pub concepts: Vec<CombinedConcept>,
    /// Requested languages that no combined concept covers.
    pub missing_languages: Vec<LanguageTag>,
    /// Source forms dropped because they fail `lexeme-normalization/2`.
    pub dropped_forms: usize,
}

/// Matching state of one concept during a run.
struct Slot {
    existing_id: Option<ConceptId>,
    category: LexicalCategory,
    pivot: MatchKey,
    source_senses: Vec<SourceSenseRef>,
    forms: Vec<MatchKey>,
    /// Set by the first contributing source sense.
    gloss: Option<Gloss>,
    senses: Vec<CombinedSense>,
}

impl Slot {
    fn add_sense(
        &mut self,
        language: &LanguageTag,
        form: &NormalizedForm,
        category: LexicalCategory,
        support: &SenseSupport,
    ) {
        let key = MatchKey {
            language: language.clone(),
            key: form.match_key().to_owned(),
        };
        if !self.forms.contains(&key) {
            self.forms.push(key);
        }
        let position = self.senses.iter().position(|sense| {
            sense.language == *language
                && sense.normalized_form == form.normalized()
                && sense.category == category
        });
        let sense = if let Some(index) = position {
            &mut self.senses[index]
        } else {
            self.senses.push(CombinedSense {
                language: language.clone(),
                normalized_form: form.normalized().to_owned(),
                display_form: form.display().to_owned(),
                category,
                support: Vec::new(),
            });
            let last = self.senses.len() - 1;
            &mut self.senses[last]
        };
        match sense
            .support
            .iter_mut()
            .find(|known| known.source_id == support.source_id)
        {
            // A form the source lists anywhere for this sense is not derived.
            Some(known) => {
                if support.derivation.is_none() {
                    known.derivation = None;
                }
            }
            None => sense.support.push(support.clone()),
        }
    }
}

/// Combines source answers for one lookup in `language` under
/// `knowledge-combining/1`. `targets` are the requested languages and
/// `contributions` are in registry order. Equal input gives equal output.
#[must_use]
pub fn combine(
    language: &LanguageTag,
    targets: &[LanguageTag],
    existing: &[ExistingConcept],
    contributions: &[SourceContribution],
) -> CombinedResult {
    let mut slots: Vec<Slot> = existing
        .iter()
        .map(|concept| Slot {
            existing_id: Some(concept.id),
            category: concept.category,
            pivot: concept.pivot.clone(),
            source_senses: concept.source_senses.clone(),
            forms: concept.forms.clone(),
            gloss: None,
            senses: Vec::new(),
        })
        .collect();
    let mut dropped_forms = 0;

    for contribution in contributions {
        for sense in &contribution.answer.senses {
            let Ok(head) = normalize(language.as_str(), &sense.display_form) else {
                dropped_forms += 1;
                continue;
            };
            let mut translations = Vec::with_capacity(sense.translations.len());
            for translation in &sense.translations {
                match normalize(translation.language.as_str(), &translation.display_form) {
                    Ok(form) => translations.push((
                        translation.language.clone(),
                        form,
                        translation.derivation.clone(),
                    )),
                    Err(_) => dropped_forms += 1,
                }
            }
            let translation_keys: Vec<MatchKey> = translations
                .iter()
                .map(|(language, form, _)| MatchKey {
                    language: language.clone(),
                    key: form.match_key().to_owned(),
                })
                .collect();
            let sense_ref = SourceSenseRef {
                source_id: contribution.source_id.clone(),
                source_sense_key: sense.source_sense_key.clone(),
            };

            let index = match_slot(
                &slots,
                &sense_ref,
                sense.lexical_category,
                &translation_keys,
            )
            .unwrap_or_else(|| {
                slots.push(Slot {
                    existing_id: None,
                    category: sense.lexical_category,
                    pivot: MatchKey {
                        language: language.clone(),
                        key: head.match_key().to_owned(),
                    },
                    source_senses: Vec::new(),
                    forms: Vec::new(),
                    gloss: None,
                    senses: Vec::new(),
                });
                slots.len() - 1
            });
            let slot = &mut slots[index];
            if !slot.source_senses.contains(&sense_ref) {
                slot.source_senses.push(sense_ref);
            }
            if slot.gloss.is_none() {
                slot.gloss = Some(sense.gloss.clone());
            }
            let support = |derivation: &Option<Derivation>| SenseSupport {
                source_id: contribution.source_id.clone(),
                source_version_id: contribution.answer.source_version_id,
                attribution_url: sense.attribution_url.clone(),
                derivation: derivation.clone(),
            };
            slot.add_sense(
                language,
                &head,
                sense.lexical_category,
                &support(&sense.derivation),
            );
            for (translation_language, form, derivation) in &translations {
                slot.add_sense(
                    translation_language,
                    form,
                    sense.lexical_category,
                    &support(derivation),
                );
            }
        }
    }

    let covers = |forms: &[MatchKey], target: &LanguageTag| {
        forms.iter().any(|form| form.language == *target)
    };
    let mut concepts = Vec::new();
    let mut covered: Vec<MatchKey> = Vec::new();
    for slot in slots {
        let Some(gloss) = slot.gloss else {
            continue;
        };
        let missing_languages = targets
            .iter()
            .filter(|target| !covers(&slot.forms, target))
            .cloned()
            .collect();
        covered.extend(slot.forms);
        concepts.push(CombinedConcept {
            existing_id: slot.existing_id,
            category: slot.category,
            gloss,
            source_senses: slot.source_senses,
            senses: slot.senses,
            missing_languages,
        });
    }
    let missing_languages = targets
        .iter()
        .filter(|target| !covers(&covered, target))
        .cloned()
        .collect();

    CombinedResult {
        concepts,
        missing_languages,
        dropped_forms,
    }
}

/// Index of the concept that the first decisive signal names, if any.
fn match_slot(
    slots: &[Slot],
    sense_ref: &SourceSenseRef,
    category: LexicalCategory,
    translations: &[MatchKey],
) -> Option<usize> {
    if let Some(index) = slots
        .iter()
        .position(|slot| slot.source_senses.contains(sense_ref))
    {
        return Some(index);
    }
    let open = |slot: &Slot| {
        !slot
            .source_senses
            .iter()
            .any(|known| known.source_id == sense_ref.source_id)
    };
    unique(slots, |slot| {
        open(slot)
            && slot.category == category
            && translations.iter().any(|key| slot.forms.contains(key))
    })
    .or_else(|| {
        unique(slots, |slot| {
            open(slot) && translations.contains(&slot.pivot)
        })
    })
}

/// The only slot that satisfies `predicate`; none when zero or several do.
fn unique(slots: &[Slot], predicate: impl Fn(&Slot) -> bool) -> Option<usize> {
    let mut matches = slots
        .iter()
        .enumerate()
        .filter(|(_, slot)| predicate(slot))
        .map(|(index, _)| index);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::{
        CombinedResult, ExistingConcept, KNOWLEDGE_COMBINING_RULE, MatchKey, SourceContribution,
        SourceSenseRef, combine,
    };
    use crate::application::ports::source::{SourceAnswer, SourceSense, SourceTranslation};
    use crate::domain::concept::ConceptId;
    use crate::domain::language::{LanguageCatalogue, LanguageTag};
    use crate::domain::lexeme::LexicalCategory;
    use crate::domain::provenance::{
        AttributionUrl, Derivation, RuleVersion, SourceId, SourceVersionId,
    };
    use crate::domain::sense::Gloss;

    struct All;

    impl LanguageCatalogue for All {
        fn contains(&self, _: &str) -> bool {
            true
        }
    }

    fn lang(tag: &str) -> LanguageTag {
        LanguageTag::parse(tag, &All).expect("tag")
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
                .expect("url"),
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

    fn source(id: &str, version: u8, senses: Vec<SourceSense>) -> SourceContribution {
        SourceContribution {
            source_id: SourceId::parse(id).expect("source id"),
            answer: SourceAnswer {
                source_version_id: SourceVersionId::from_bytes([version; 16]),
                senses,
            },
        }
    }

    fn run(contributions: &[SourceContribution]) -> CombinedResult {
        combine(
            &lang("en"),
            &[lang("ru"), lang("sr-Cyrl")],
            &[],
            contributions,
        )
    }

    #[test]
    fn rule_version_is_one() {
        assert_eq!(KNOWLEDGE_COMBINING_RULE, "knowledge-combining/1");
    }

    #[test]
    fn agreeing_sources_share_concept_and_count_support() {
        let noun = LexicalCategory::Noun;
        let result = run(&[
            source("a", 1, vec![sense("a1", "Dog", noun, &[("ru", "собака")])]),
            source(
                "b",
                2,
                vec![sense(
                    "b1",
                    "dog",
                    noun,
                    &[("ru", "Собака"), ("sr-Cyrl", "пас")],
                )],
            ),
        ]);
        assert_eq!(result.concepts.len(), 1);
        let concept = &result.concepts[0];
        assert_eq!(concept.support_count(), 2);
        assert_eq!(concept.gloss.as_str(), "gloss a1");
        let counts: Vec<(&str, usize)> = concept
            .senses
            .iter()
            .map(|sense| (sense.normalized_form.as_str(), sense.support_count()))
            .collect();
        assert_eq!(counts, [("dog", 2), ("собака", 2), ("пас", 1)]);
        assert!(concept.missing_languages.is_empty());
        assert!(result.missing_languages.is_empty());
    }

    #[test]
    fn conflicting_results_stay_separate() {
        let result = run(&[
            source(
                "a",
                1,
                vec![sense(
                    "a1",
                    "dog",
                    LexicalCategory::Noun,
                    &[("ru", "собака")],
                )],
            ),
            source(
                "b",
                2,
                vec![
                    sense("b1", "dog", LexicalCategory::Verb, &[("ru", "собака")]),
                    sense("b2", "dog", LexicalCategory::Noun, &[("ru", "пёс")]),
                ],
            ),
        ]);
        assert_eq!(result.concepts.len(), 3);
        assert!(
            result
                .concepts
                .iter()
                .all(|concept| concept.support_count() == 1)
        );
        assert_eq!(result.missing_languages, [lang("sr-Cyrl")]);
    }

    #[test]
    fn one_source_keeps_its_own_senses_apart() {
        let noun = LexicalCategory::Noun;
        let result = run(&[source(
            "a",
            1,
            vec![
                sense("a1", "bank", noun, &[("sr-Cyrl", "банка")]),
                sense("a2", "bank", noun, &[("sr-Cyrl", "банка")]),
            ],
        )]);
        assert_eq!(result.concepts.len(), 2);
    }

    #[test]
    fn matches_stored_concept_by_sense_key_and_back_translation() {
        let id = ConceptId::from_bytes([9; 16]);
        let stored = ExistingConcept {
            id,
            category: LexicalCategory::Noun,
            pivot: MatchKey::new(lang("en"), "dog").expect("key"),
            source_senses: vec![SourceSenseRef {
                source_id: SourceId::parse("a").expect("source id"),
                source_sense_key: "a1".to_owned(),
            }],
            forms: vec![MatchKey::new(lang("en"), "dog").expect("key")],
        };
        let by_key = combine(
            &lang("en"),
            &[lang("ru")],
            std::slice::from_ref(&stored),
            &[source(
                "a",
                1,
                vec![sense("a1", "dog", LexicalCategory::Noun, &[])],
            )],
        );
        assert_eq!(by_key.concepts[0].existing_id, Some(id));
        assert_eq!(by_key.concepts[0].missing_languages, [lang("ru")]);

        let by_back_translation = combine(
            &lang("ru"),
            &[lang("en")],
            &[stored],
            &[source(
                "b",
                1,
                vec![sense(
                    "b1",
                    "собака",
                    LexicalCategory::Other,
                    &[("en", "Dog")],
                )],
            )],
        );
        assert_eq!(by_back_translation.concepts.len(), 1);
        assert_eq!(by_back_translation.concepts[0].existing_id, Some(id));
    }

    #[test]
    fn equal_input_gives_equal_output_and_drops_bad_forms() {
        let input = [source(
            "a",
            1,
            vec![sense(
                "a1",
                "dog",
                LexicalCategory::Noun,
                &[("ru", "собака"), ("sr-Cyrl", " ")],
            )],
        )];
        let first = run(&input);
        assert_eq!(first, run(&input));
        assert_eq!(first.dropped_forms, 1);
        assert_eq!(first.missing_languages, [lang("sr-Cyrl")]);
    }

    #[test]
    fn a_form_the_source_also_lists_is_not_derived() {
        let noun = LexicalCategory::Noun;
        let derivation = Derivation {
            rule: RuleVersion::parse("sr-cyrl-latn/1").expect("rule"),
            derived_from: "љубав".to_owned(),
        };
        let mut derived = sense("a1", "love", noun, &[("sr-Latn", "ljubav")]);
        derived.translations[0].derivation = Some(derivation.clone());
        let listed = sense("a2", "ljubav", noun, &[("en", "love")]);
        let support = |senses: Vec<SourceSense>, language: &str| {
            let result = combine(&lang(language), &[], &[], &[source("a", 1, senses)]);
            result.concepts[0]
                .senses
                .iter()
                .find(|sense| sense.normalized_form == "ljubav")
                .map(|sense| (sense.support_count(), sense.support[0].derivation.clone()))
        };
        assert_eq!(
            support(vec![derived.clone()], "en"),
            Some((1, Some(derivation)))
        );
        let mut both = derived;
        both.translations.push(SourceTranslation {
            language: lang("sr-Latn"),
            display_form: "Ljubav".to_owned(),
            derivation: None,
        });
        assert_eq!(support(vec![both], "en"), Some((1, None)));
        assert_eq!(support(vec![listed], "sr-Latn").map(|s| s.1), Some(None));
    }
}
