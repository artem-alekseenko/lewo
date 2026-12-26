//! Use case `fill_missing` (FR-019): completes the languages of a known concept.
//!
//! A language is missing when the concept itself has no served sense in it; other
//! meanings of the same form do not count. Missing languages go through the source
//! step of [`lookup`](super::lookup), asked by the forms the concept already has,
//! so new senses are stored with provenance and one L1 record per source, and a
//! source that already answered at its active version is not asked again.

use super::lookup::{SenseView, SourceQuestion, ask_sources};
use super::ports::quota::QuotaGuard;
use super::ports::store::{ConceptSenseStore, KnowledgeStoreError, LookupStore, StoredSense};
use super::ports::telemetry::LookupTelemetry;
use super::registry::SourceRegistry;
use super::selection::concept_views;
use crate::domain::concept::ConceptId;
use crate::domain::language::{LanguageCatalogue, LanguageTag};
use crate::domain::normalization::{NormalizedForm, normalize};
use crate::domain::sense::SenseStatus;

/// Languages declared by the enabled sources, which are catalogue options. A
/// stored form in any other language cannot be asked for.
struct DeclaredLanguages<'a>(&'a SourceRegistry);

impl LanguageCatalogue for DeclaredLanguages<'_> {
    fn contains(&self, tag: &str) -> bool {
        self.0
            .sources()
            .iter()
            .any(|source| source.declaration().languages.iter().any(|l| l == tag))
    }
}

/// Asks the sources for the `languages` in which `concept_id` has no served sense
/// and returns its served senses in `languages`, grouped in that order. A language
/// that no source supplies has no sense in the result, and neither has one whose
/// source failed; the failure goes to `telemetry`. An unknown concept has no senses.
pub async fn fill_missing<S: LookupStore + ConceptSenseStore, Q: QuotaGuard>(
    store: &S,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    concept_id: ConceptId,
    languages: &[LanguageTag],
) -> Result<Vec<SenseView>, KnowledgeStoreError> {
    let mut senses = store.senses_of_concept(concept_id).await?;
    for (language, form) in known_forms(&senses, registry) {
        let missing = unserved(&senses, languages);
        if missing.is_empty() {
            break;
        }
        let question = SourceQuestion {
            language: &language,
            form: &form,
            targets: languages,
            missing: &missing,
            per_source: None,
        };
        let pass = ask_sources(store, quota, registry, telemetry, &question).await?;
        if pass.answered {
            senses = store.senses_of_concept(concept_id).await?;
        }
    }
    let mut views = concept_views(concept_id, &senses, languages);
    views.retain(|view| view.status == SenseStatus::Candidate);
    Ok(views)
}

/// The earliest served form of the concept in each language, earliest first. The
/// first is the form the concept was looked up by. The others are tried because a
/// new source version may no longer list that form.
fn known_forms(
    senses: &[StoredSense],
    registry: &SourceRegistry,
) -> Vec<(LanguageTag, NormalizedForm)> {
    let mut served: Vec<&StoredSense> = senses
        .iter()
        .filter(|sense| sense.status == SenseStatus::Candidate)
        .collect();
    served.sort_by_key(|sense| sense.sense_id);
    let mut forms: Vec<(LanguageTag, NormalizedForm)> = Vec::new();
    for sense in served {
        let Ok(language) = LanguageTag::parse(&sense.language, &DeclaredLanguages(registry)) else {
            continue;
        };
        if forms.iter().any(|(known, _)| *known == language) {
            continue;
        }
        if let Ok(form) = normalize(language.as_str(), &sense.display_form) {
            forms.push((language, form));
        }
    }
    forms
}

/// `languages` without a served sense, each once.
fn unserved(senses: &[StoredSense], languages: &[LanguageTag]) -> Vec<LanguageTag> {
    let mut missing: Vec<LanguageTag> = Vec::new();
    for language in languages {
        let served = senses.iter().any(|sense| {
            sense.status == SenseStatus::Candidate && sense.language == language.as_str()
        });
        if !served && !missing.contains(language) {
            missing.push(language.clone());
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::fill_missing;
    use crate::application::lookup::SenseView;
    use crate::application::ports::quota::{QuotaGrant, QuotaGuard, QuotaGuardError};
    use crate::application::ports::source::{
        KnowledgeSource, PrivacyClass, SourceAnswer, SourceDeclaration, SourceError, SourceKind,
        SourceRequest, SourceSense, SourceTranslation, StoragePermission,
    };
    use crate::application::ports::store::{
        ConceptSenseStore, KnowledgeStoreError, LexemeRecord, LookupRecord, LookupSession,
        LookupStore, SourceQuery, StoredSense,
    };
    use crate::application::ports::telemetry::NoLookupTelemetry;
    use crate::application::registry::SourceRegistry;
    use crate::domain::concept::ConceptId;
    use crate::domain::language::{LanguageCatalogue, LanguageTag};
    use crate::domain::lexeme::{LexemeId, LexicalCategory, SubjectType};
    use crate::domain::normalization::NormalizedForm;
    use crate::domain::provenance::{
        AttributionUrl, Licence, ProvenanceEntry, SourceId, SourceVersionId,
    };
    use crate::domain::sense::{Gloss, SenseId, SenseStatus};

    const ACTIVE_VERSION: [u8; 16] = [2; 16];

    struct All;

    impl LanguageCatalogue for All {
        fn contains(&self, _: &str) -> bool {
            true
        }
    }

    fn lang(tag: &str) -> LanguageTag {
        LanguageTag::parse(tag, &All).expect("tag")
    }

    fn source_id() -> SourceId {
        SourceId::parse("a").expect("source")
    }

    fn sense(id: u8, concept: u8, language: &str, form: &str) -> StoredSense {
        StoredSense {
            sense_id: SenseId::from_bytes([id; 16]),
            concept_id: ConceptId::from_bytes([concept; 16]),
            lexeme_id: LexemeId::from_bytes([id; 16]),
            gloss: Gloss::parse("gloss").expect("gloss"),
            status: SenseStatus::Candidate,
            concept_source_id: source_id(),
            concept_key: format!("k{concept}"),
            language: language.to_owned(),
            normalized_form: form.to_owned(),
            display_form: form.to_owned(),
            subject_type: SubjectType::Word,
            category: Some(LexicalCategory::Noun),
            provenance: Vec::new(),
        }
    }

    /// Concept 1 is the animal without Serbian Cyrillic; concept 2 shares the form `dog` and
    /// has Serbian Cyrillic.
    fn stored() -> Vec<StoredSense> {
        vec![
            sense(1, 1, "ru", "собака"),
            sense(2, 1, "en", "dog"),
            sense(3, 2, "en", "dog"),
            sense(4, 2, "sr-Cyrl", "хватаљка"),
        ]
    }

    #[derive(Default)]
    struct State {
        senses: Vec<StoredSense>,
        lexemes: Vec<StoredSense>,
        records: Vec<LookupRecord>,
    }

    /// In-memory store; a session writes straight through.
    #[derive(Clone, Default)]
    struct MemoryStore(Arc<Mutex<State>>);

    impl MemoryStore {
        fn with(senses: Vec<StoredSense>) -> Self {
            Self(Arc::new(Mutex::new(State {
                senses,
                ..State::default()
            })))
        }

        fn reached(&self, language: &LanguageTag, form: &NormalizedForm) -> Vec<StoredSense> {
            let state = self.0.lock().expect("lock");
            let hit = |concept: ConceptId| {
                state.senses.iter().any(|sense| {
                    sense.concept_id == concept
                        && sense.language == language.as_str()
                        && sense.normalized_form == form.normalized()
                })
            };
            let reached = state.senses.iter().filter(|sense| hit(sense.concept_id));
            reached.cloned().collect()
        }

        fn answered(
            &self,
            language: &LanguageTag,
            key: &str,
            queries: &[SourceQuery],
        ) -> Vec<SourceId> {
            let state = self.0.lock().expect("lock");
            let asked = |wanted: &LanguageTag| {
                state.records.iter().any(|record| {
                    record.language == *language
                        && record.lookup_key == key
                        && record.requested_languages.contains(wanted)
                })
            };
            queries
                .iter()
                .filter(|query| query.languages.iter().all(asked))
                .map(|query| query.source_id.clone())
                .collect()
        }
    }

    #[async_trait]
    impl ConceptSenseStore for MemoryStore {
        async fn senses_of_concept(
            &self,
            concept_id: ConceptId,
        ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
            let state = self.0.lock().expect("lock");
            let senses = state.senses.iter();
            Ok(senses
                .filter(|sense| sense.concept_id == concept_id)
                .cloned()
                .collect())
        }
    }

    #[async_trait]
    impl LookupStore for MemoryStore {
        async fn read(
            &self,
            language: &LanguageTag,
            form: &NormalizedForm,
        ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
            Ok(self.reached(language, form))
        }

        async fn answered_sources(
            &self,
            language: &LanguageTag,
            key: &str,
            queries: &[SourceQuery],
        ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
            Ok(self.answered(language, key, queries))
        }

        async fn begin(
            &self,
            _: &LanguageTag,
            _: &str,
        ) -> Result<Box<dyn LookupSession>, KnowledgeStoreError> {
            Ok(Box::new(self.clone()))
        }
    }

    #[async_trait]
    impl LookupSession for MemoryStore {
        fn now(&self) -> ServerInstant {
            ServerInstant::from_unix_micros(7)
        }

        async fn read(
            &mut self,
            language: &LanguageTag,
            form: &NormalizedForm,
        ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
            Ok(self.reached(language, form))
        }

        async fn answered_sources(
            &mut self,
            language: &LanguageTag,
            key: &str,
            queries: &[SourceQuery],
        ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
            Ok(self.answered(language, key, queries))
        }

        async fn upsert_concept(
            &mut self,
            _: &SourceId,
            concept_key: &str,
            _: &[ProvenanceEntry],
        ) -> Result<ConceptId, KnowledgeStoreError> {
            let state = self.0.lock().expect("lock");
            let known = state.senses.iter().find(|s| s.concept_key == concept_key);
            known
                .map(|sense| sense.concept_id)
                .ok_or(KnowledgeStoreError::InvalidStoredRow)
        }

        async fn upsert_lexeme(
            &mut self,
            lexeme: LexemeRecord<'_>,
            _: &[ProvenanceEntry],
        ) -> Result<LexemeId, KnowledgeStoreError> {
            let mut state = self.0.lock().expect("lock");
            let id = u8::try_from(100 + state.lexemes.len()).expect("id");
            let row = sense(id, 0, lexeme.language.as_str(), lexeme.normalized_form);
            state.lexemes.push(row);
            Ok(LexemeId::from_bytes([id; 16]))
        }

        async fn upsert_sense(
            &mut self,
            lexeme_id: LexemeId,
            concept_id: ConceptId,
            _: &Gloss,
            provenance: &[ProvenanceEntry],
        ) -> Result<SenseId, KnowledgeStoreError> {
            let mut state = self.0.lock().expect("lock");
            let lexeme = state.lexemes.iter().find(|row| row.lexeme_id == lexeme_id);
            let mut row = lexeme.cloned().expect("lexeme");
            row.concept_id = concept_id;
            row.provenance = provenance.to_vec();
            let existing = state.senses.iter_mut().find(|known| {
                known.concept_id == concept_id
                    && known.language == row.language
                    && known.normalized_form == row.normalized_form
            });
            if let Some(known) = existing {
                known.provenance = row.provenance;
                return Ok(known.sense_id);
            }
            let id = row.sense_id;
            state.senses.push(row);
            Ok(id)
        }

        async fn record_lookup(
            &mut self,
            record: &LookupRecord,
        ) -> Result<(), KnowledgeStoreError> {
            self.0.lock().expect("lock").records.push(record.clone());
            Ok(())
        }

        async fn commit(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
            Ok(())
        }

        async fn rollback(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
            Ok(())
        }
    }

    struct Unmetered;

    #[async_trait]
    impl QuotaGuard for Unmetered {
        type Reservation = ();

        async fn reserve(
            &self,
            _: &SourceDeclaration,
            _: u64,
        ) -> Result<QuotaGrant<()>, QuotaGuardError> {
            Ok(QuotaGrant::Unmetered)
        }

        async fn settle(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }

        async fn mark_exhausted(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }
    }

    /// Source whose active version lists concept 1 under `form` only, with a Serbian Cyrillic
    /// translation.
    struct FakeSource {
        declaration: SourceDeclaration,
        form: &'static str,
        fails: bool,
        /// Lookup key and target languages of every call.
        asked: Mutex<Vec<(String, Vec<LanguageTag>)>>,
    }

    impl FakeSource {
        fn new(form: &'static str, fails: bool) -> Arc<Self> {
            Arc::new(Self {
                declaration: SourceDeclaration {
                    source_id: source_id(),
                    declaration_version: 1,
                    licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
                    storage_permission: StoragePermission::Store,
                    kind: SourceKind::Dictionary,
                    languages: ["en", "ru", "sr-Cyrl"].map(str::to_owned).to_vec(),
                    privacy_class: PrivacyClass::Local,
                    quota: None,
                    attribution_template: "https://example.org/{key}".to_owned(),
                },
                form,
                fails,
                asked: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> Vec<(String, Vec<LanguageTag>)> {
            self.asked.lock().expect("lock").clone()
        }
    }

    #[async_trait]
    impl KnowledgeSource for FakeSource {
        fn declaration(&self) -> &SourceDeclaration {
            &self.declaration
        }

        async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
            self.asked
                .lock()
                .expect("lock")
                .push((request.lookup_key.clone(), request.target_languages.clone()));
            if self.fails {
                return Err(SourceError::Unavailable);
            }
            let senses = if request.lookup_key == self.form {
                vec![SourceSense {
                    source_sense_key: "k1".to_owned(),
                    display_form: self.form.to_owned(),
                    derivation: None,
                    lexical_category: LexicalCategory::Noun,
                    gloss: Gloss::parse("gloss").expect("gloss"),
                    attribution_url: AttributionUrl::parse("https://example.org/dog").expect("url"),
                    translations: vec![SourceTranslation {
                        language: lang("sr-Cyrl"),
                        display_form: "пас".to_owned(),
                        derivation: None,
                    }],
                }]
            } else {
                Vec::new()
            };
            Ok(SourceAnswer {
                source_version_id: SourceVersionId::from_bytes(ACTIVE_VERSION),
                senses,
            })
        }
    }

    async fn fill(store: &MemoryStore, source: &Arc<FakeSource>, tags: &[&str]) -> Vec<SenseView> {
        let available: [Arc<dyn KnowledgeSource>; 1] = [source.clone()];
        let registry = SourceRegistry::build(&[source_id()], &available).expect("registry");
        let languages: Vec<LanguageTag> = tags.iter().map(|tag| lang(tag)).collect();
        let concept = ConceptId::from_bytes([1; 16]);
        fill_missing(
            store,
            &Unmetered,
            &registry,
            &NoLookupTelemetry,
            concept,
            &languages,
        )
        .await
        .expect("fill")
    }

    #[tokio::test]
    async fn stores_the_new_sense_of_the_concept_with_provenance() {
        let store = MemoryStore::with(stored());
        let source = FakeSource::new("собака", false);
        let views = fill(&store, &source, &["sr-Cyrl"]).await;

        assert_eq!(views.len(), 1);
        assert_eq!(views[0].display_form, "пас");
        assert_eq!(views[0].provenance.len(), 1);
        let entry = &views[0].provenance[0];
        assert_eq!(entry.source_id, source_id());
        assert_eq!(entry.source_version_id.as_bytes(), &ACTIVE_VERSION);
        assert_eq!(entry.attribution_url.as_str(), "https://example.org/dog");
        assert_eq!(
            source.asked(),
            [("собака".to_owned(), vec![lang("sr-Cyrl")])]
        );

        // The language is served now, so the source is not asked again.
        assert_eq!(fill(&store, &source, &["sr-Cyrl"]).await, views);
        assert_eq!(source.asked().len(), 1);
    }

    #[tokio::test]
    async fn another_known_form_is_asked_when_the_first_is_no_longer_listed() {
        let store = MemoryStore::with(stored());
        let source = FakeSource::new("dog", false);
        let views = fill(&store, &source, &["sr-Cyrl", "ru"]).await;
        let forms: Vec<&str> = views
            .iter()
            .map(|view| view.display_form.as_str())
            .collect();
        assert_eq!(forms, ["пас", "собака"]);
        let keys: Vec<String> = source.asked().into_iter().map(|(key, _)| key).collect();
        assert_eq!(keys, ["собака", "dog"]);
    }

    #[tokio::test]
    async fn a_source_without_the_language_is_asked_once_per_form() {
        let store = MemoryStore::with(stored());
        let source = FakeSource::new("unlisted", false);
        assert!(fill(&store, &source, &["sr-Cyrl"]).await.is_empty());
        assert!(fill(&store, &source, &["sr-Cyrl"]).await.is_empty());
        assert_eq!(source.asked().len(), 2);
    }

    #[tokio::test]
    async fn a_failed_source_stores_nothing_and_keeps_served_senses() {
        let store = MemoryStore::with(stored());
        let source = FakeSource::new("dog", true);
        let views = fill(&store, &source, &["en", "sr-Cyrl"]).await;
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].language, lang("en"));
        let state = store.0.lock().expect("lock");
        assert_eq!(state.senses, stored());
        assert!(state.records.is_empty());
    }
}
