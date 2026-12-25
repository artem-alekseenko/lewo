//! Use cases `resolve_selection`, `senses_for_concept` and `sense_details`
//! (data-model.md public interface, FR-004, FR-019, FM-003).
//!
//! A selection is confirmed only when every selected sense is a served
//! (`candidate`) sense of the selected concept. An unknown sense, a sense of
//! another concept or a `withdrawn` sense makes the whole selection
//! `knowledge_changed`.

use super::lookup::SenseView;
use super::ports::store::{ConceptSenseStore, KnowledgeStoreError, StoredSense};
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::{LexicalCategory, SubjectType};
use crate::domain::sense::{Gloss, SenseId, SenseStatus};

/// A confirmed selected sense and the language it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSense {
    pub sense_id: SenseId,
    /// Catalogue language tag of the sense, as stored.
    pub language: String,
}

/// Description of a stored sense for the entry detail (contract
/// `VocabularyEntryDetail`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenseDetails {
    pub gloss_en: Gloss,
    pub subject_type: SubjectType,
    pub category: Option<LexicalCategory>,
}

/// Result of [`resolve_selection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionCheck {
    /// Every sense is served and belongs to the concept; in the order given.
    Confirmed(Vec<SelectedSense>),
    /// A sense is unknown, withdrawn or of another concept (FM-003).
    KnowledgeChanged,
}

/// Confirms that `sense_ids` are served senses of `concept_id` (FR-004).
pub async fn resolve_selection(
    store: &dyn ConceptSenseStore,
    concept_id: ConceptId,
    sense_ids: &[SenseId],
) -> Result<SelectionCheck, KnowledgeStoreError> {
    let senses = store.senses_of_concept(concept_id).await?;
    Ok(check_selection(concept_id, &senses, sense_ids))
}

/// Senses of `concept_id` in `languages`, grouped in the order of `languages`.
/// Within a language served senses come first, then by support count and id.
/// `withdrawn` senses are included with their status so a detail can mark a
/// withdrawn selection; only `candidate` senses may be offered (FR-019).
pub async fn senses_for_concept(
    store: &dyn ConceptSenseStore,
    concept_id: ConceptId,
    languages: &[LanguageTag],
) -> Result<Vec<SenseView>, KnowledgeStoreError> {
    let senses = store.senses_of_concept(concept_id).await?;
    Ok(concept_views(concept_id, &senses, languages))
}

/// Description of `sense_id` of `concept_id`, `withdrawn` or not; `None` when the
/// concept has no such sense.
pub async fn sense_details(
    store: &dyn ConceptSenseStore,
    concept_id: ConceptId,
    sense_id: SenseId,
) -> Result<Option<SenseDetails>, KnowledgeStoreError> {
    let senses = store.senses_of_concept(concept_id).await?;
    Ok(senses
        .into_iter()
        .find(|sense| sense.sense_id == sense_id)
        .map(|sense| SenseDetails {
            gloss_en: sense.gloss,
            subject_type: sense.subject_type,
            category: sense.category,
        }))
}

fn check_selection(
    concept_id: ConceptId,
    senses: &[StoredSense],
    sense_ids: &[SenseId],
) -> SelectionCheck {
    let mut selected = Vec::with_capacity(sense_ids.len());
    for sense_id in sense_ids {
        let served = senses.iter().find(|sense| {
            sense.sense_id == *sense_id
                && sense.concept_id == concept_id
                && sense.status == SenseStatus::Candidate
        });
        let Some(sense) = served else {
            return SelectionCheck::KnowledgeChanged;
        };
        selected.push(SelectedSense {
            sense_id: sense.sense_id,
            language: sense.language.clone(),
        });
    }
    SelectionCheck::Confirmed(selected)
}

pub(super) fn concept_views(
    concept_id: ConceptId,
    senses: &[StoredSense],
    languages: &[LanguageTag],
) -> Vec<SenseView> {
    let mut views = Vec::new();
    for language in languages {
        let mut of_language: Vec<&StoredSense> = senses
            .iter()
            .filter(|sense| sense.concept_id == concept_id && sense.language == language.as_str())
            .collect();
        of_language.sort_by_key(|sense| {
            (
                sense.status != SenseStatus::Candidate,
                usize::MAX - sense.provenance.len(),
                sense.sense_id,
            )
        });
        views.extend(of_language.into_iter().map(|sense| SenseView {
            sense_id: sense.sense_id,
            language: language.clone(),
            display_form: sense.display_form.clone(),
            status: sense.status,
            provenance: sense.provenance.clone(),
        }));
    }
    views
}

#[cfg(test)]
mod tests {
    use shared_kernel::ServerInstant;

    use super::{SelectedSense, SelectionCheck, check_selection, concept_views};
    use crate::application::ports::store::StoredSense;
    use crate::domain::concept::ConceptId;
    use crate::domain::language::{LanguageCatalogue, LanguageTag};
    use crate::domain::lexeme::{LexemeId, LexicalCategory, SubjectType};
    use crate::domain::provenance::{
        AttributionUrl, Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId,
        SourceVersionId,
    };
    use crate::domain::sense::{Gloss, SenseId, SenseStatus};

    struct All;

    impl LanguageCatalogue for All {
        fn contains(&self, _: &str) -> bool {
            true
        }
    }

    fn lang(tag: &str) -> LanguageTag {
        LanguageTag::parse(tag, &All).expect("tag")
    }

    fn entry(source: &str) -> ProvenanceEntry {
        let rule = |value: &str| RuleVersion::parse(value).expect("rule");
        ProvenanceEntry {
            source_id: SourceId::parse(source).expect("source"),
            declaration_version: 1,
            source_version_id: SourceVersionId::from_bytes([1; 16]),
            licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
            attribution_url: AttributionUrl::parse("https://example.org/x").expect("url"),
            retrieved_at: ServerInstant::from_unix_micros(0),
            rule_versions: RuleVersions {
                normalization: rule("n/1"),
                mapping: rule("m/1"),
                combining: rule("c/1"),
            },
            derivation: None,
        }
    }

    fn sense(id: u8, concept: u8, language: &str, sources: &[&str]) -> StoredSense {
        StoredSense {
            sense_id: SenseId::from_bytes([id; 16]),
            concept_id: ConceptId::from_bytes([concept; 16]),
            lexeme_id: LexemeId::from_bytes([id; 16]),
            gloss: Gloss::parse("gloss").expect("gloss"),
            status: if sources.is_empty() {
                SenseStatus::Withdrawn
            } else {
                SenseStatus::Candidate
            },
            concept_source_id: SourceId::parse("a").expect("source"),
            concept_key: format!("k{concept}"),
            language: language.to_owned(),
            normalized_form: format!("form{id}"),
            display_form: format!("form{id}"),
            subject_type: SubjectType::Word,
            category: Some(LexicalCategory::Noun),
            provenance: sources.iter().map(|source| entry(source)).collect(),
        }
    }

    fn id(value: u8) -> SenseId {
        SenseId::from_bytes([value; 16])
    }

    #[test]
    fn served_senses_of_the_concept_are_confirmed_in_order() {
        let concept = ConceptId::from_bytes([1; 16]);
        let senses = [sense(1, 1, "ru", &["a"]), sense(2, 1, "sr-Cyrl", &["a"])];
        assert_eq!(
            check_selection(concept, &senses, &[id(2), id(1)]),
            SelectionCheck::Confirmed(vec![
                SelectedSense {
                    sense_id: id(2),
                    language: "sr-Cyrl".to_owned(),
                },
                SelectedSense {
                    sense_id: id(1),
                    language: "ru".to_owned(),
                },
            ])
        );
    }

    #[test]
    fn other_concept_withdrawn_or_unknown_sense_is_knowledge_changed() {
        let concept = ConceptId::from_bytes([1; 16]);
        let senses = [
            sense(1, 1, "ru", &["a"]),
            sense(2, 2, "ru", &["a"]),
            sense(3, 1, "sr-Cyrl", &[]),
        ];
        for chosen in [id(2), id(3), id(9)] {
            assert_eq!(
                check_selection(concept, &senses, &[id(1), chosen]),
                SelectionCheck::KnowledgeChanged
            );
        }
    }

    #[test]
    fn concept_views_follow_language_order_and_put_withdrawn_last() {
        let concept = ConceptId::from_bytes([1; 16]);
        let senses = [
            sense(1, 1, "ru", &[]),
            sense(2, 1, "ru", &["a"]),
            sense(3, 1, "ru", &["a", "b"]),
            sense(4, 1, "sr-Cyrl", &["a"]),
            sense(5, 1, "sr-Latn", &["a"]),
            sense(6, 2, "sr-Cyrl", &["a"]),
        ];
        let views = concept_views(concept, &senses, &[lang("sr-Cyrl"), lang("ru")]);
        let ids: Vec<SenseId> = views.iter().map(|view| view.sense_id).collect();
        assert_eq!(ids, vec![id(4), id(3), id(2), id(1)]);
        assert_eq!(views[3].status, SenseStatus::Withdrawn);
        assert_eq!(views[0].language, lang("sr-Cyrl"));
    }
}
