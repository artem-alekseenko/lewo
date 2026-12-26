//! Revalidation of the knowledge base against a source version that is being
//! activated (ADR 0003 section 8, FR-016, FM-012).
//!
//! [`revalidate`] runs inside the transaction that later switches the active version,
//! so lookups see the old version and the old records until that commit. An
//! interrupted run leaves the version `imported` and stores nothing; running the
//! activation again completes it.
//!
//! 1. A sense that an earlier activation withdrew and that no unit refers to is deleted.
//! 2. A stored concept whose gloss the source edited keeps its identity: it takes the
//!    concept key of the edited meaning with new provenance, and its senses count as
//!    changed.
//! 3. Each stored lexeme is compared with the new version in batches. A sense whose
//!    text and attribution are still listed gets the new source version. A sense that
//!    is listed with other text or attribution is updated with new provenance.
//!    Each lexeme whose stored search key is missing or differs from the key of the
//!    current normalization rule gets that key (feature 020 FR-004). The derivation
//!    mark of a sense is compared like the other provenance values: a sense whose form
//!    the version derives gets it, and one whose form it lists loses it (020 FR-008).
//! 4. Every other provenance entry of the source is removed. A sense without any
//!    remaining entry becomes `withdrawn`.
//!
//! Only senses of the source's own concepts can be traced to a source sense, because
//! their concept key names it. An entry of the source on a concept of another source is
//! removed; the next lookup of the form confirms it again.

use std::collections::HashMap;

use async_trait::async_trait;

use super::activate_version::ActivationStoreError;
use crate::domain::lexeme::LexemeId;
use crate::domain::normalization::{NormalizationError, lookup_key, normalize};
use crate::domain::provenance::Derivation;
use crate::domain::sense::SenseId;

/// Stored lexemes compared with the new version at a time.
const LEXEME_BATCH: u32 = 500;

/// A stored lexeme with its senses that the source confirmed so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLexeme {
    pub lexeme_id: LexemeId,
    pub language: String,
    pub normalized_form: String,
    pub display_form: String,
    /// The stored search key; `None` for a row written before the column existed.
    pub search_key: Option<String>,
    /// Senses of the source's own concepts; empty when it confirms none.
    pub senses: Vec<StoredEntry>,
}

/// A stored sense and the attribution of its provenance entry from the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEntry {
    pub sense_id: SenseId,
    pub concept_key: String,
    pub gloss: String,
    pub attribution_url: String,
}

/// One concept as the new source version lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotConcept {
    /// Glosses with their attribution URL, in source order.
    pub glosses: Vec<(String, String)>,
    /// (language tag, display form, derivation) of the headwords and the
    /// translations; the derivation is set on a form the source derived.
    pub forms: Vec<(String, String, Option<Derivation>)>,
}

/// A lexeme that the new version still lists, with its confirmed senses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedLexeme {
    pub lexeme_id: LexemeId,
    /// Set when the source no longer lists the stored display form.
    pub new_display_form: Option<String>,
    pub senses: Vec<ConfirmedSense>,
}

/// The content of a confirmed sense under the new version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedSense {
    pub sense_id: SenseId,
    pub gloss: String,
    pub attribution_url: String,
    /// The served content differs from the stored one, so the provenance is new.
    pub changed: bool,
    /// Set when the version only derives the form of the sense (020 FR-008).
    pub derivation: Option<Derivation>,
}

/// Writes of one revalidation, all inside the activation transaction.
#[async_trait]
pub trait RevalidationSession: Send {
    /// Deletes `withdrawn` senses without a reference.
    async fn delete_unreferenced_withdrawn(&mut self) -> Result<(), ActivationStoreError>;

    /// Gives a stored concept whose key the new version dropped the key of the new
    /// meaning that replaced it: same headword and lexical category, at least one
    /// equal translation, and no other candidate on either side. The concept has changed,
    /// so its provenance is new.
    async fn follow_edited_concepts(&mut self) -> Result<(), ActivationStoreError>;

    /// The next lexemes with an identifier above `after`, in identifier order.
    async fn lexemes_after(
        &mut self,
        after: LexemeId,
        limit: u32,
    ) -> Result<Vec<StoredLexeme>, ActivationStoreError>;

    /// The concepts of the new version with one of `keys`, by key.
    async fn snapshot_concepts(
        &mut self,
        keys: &[&str],
    ) -> Result<HashMap<String, SnapshotConcept>, ActivationStoreError>;

    /// Stores confirmed content and moves its provenance to the new version.
    async fn confirm(&mut self, lexemes: &[ConfirmedLexeme]) -> Result<(), ActivationStoreError>;

    /// Stores the search key of each lexeme.
    async fn store_search_keys(
        &mut self,
        keys: &[(LexemeId, String)],
    ) -> Result<(), ActivationStoreError>;

    /// Moves the provenance of concepts and lexemes with a confirmed sense, removes the
    /// entries left at an older version, withdraws senses without provenance and
    /// deletes lexemes and concepts that have neither provenance nor a sense.
    async fn remove_unconfirmed(&mut self) -> Result<(), ActivationStoreError>;
}

/// Revalidates every record that the source of `session` confirmed.
pub async fn revalidate<S: RevalidationSession + ?Sized>(
    session: &mut S,
) -> Result<(), ActivationStoreError> {
    session.delete_unreferenced_withdrawn().await?;
    session.follow_edited_concepts().await?;
    let mut after = LexemeId::from_bytes([0; 16]);
    loop {
        let lexemes = session.lexemes_after(after, LEXEME_BATCH).await?;
        let Some(last) = lexemes.last() else {
            break;
        };
        after = last.lexeme_id;
        let mut keys: Vec<&str> = lexemes
            .iter()
            .flat_map(|lexeme| lexeme.senses.iter().map(|sense| sense.concept_key.as_str()))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let snapshot = session.snapshot_concepts(&keys).await?;
        let confirmed: Vec<ConfirmedLexeme> = lexemes
            .iter()
            .filter_map(|lexeme| compare(lexeme, &snapshot))
            .collect();
        session.confirm(&confirmed).await?;
        let keys = outdated_search_keys(&lexemes)?;
        if !keys.is_empty() {
            session.store_search_keys(&keys).await?;
        }
    }
    session.remove_unconfirmed().await
}

/// The current search key of every lexeme whose stored key is missing or outdated.
/// A stored form in a language without normalisation gets no key; the version confirms
/// none of its senses, so it is withdrawn like any unconfirmed form (030 FR-014). Any
/// other failure means the form cannot have been stored, so it stops the activation.
fn outdated_search_keys(
    lexemes: &[StoredLexeme],
) -> Result<Vec<(LexemeId, String)>, ActivationStoreError> {
    let mut keys = Vec::new();
    for lexeme in lexemes {
        let key = match lookup_key(&lexeme.language, &lexeme.normalized_form) {
            Ok(key) => key,
            Err(NormalizationError::UnsupportedLanguage) => continue,
            Err(_) => return Err(ActivationStoreError::Unavailable),
        };
        if lexeme.search_key.as_deref() != Some(key.as_str()) {
            keys.push((lexeme.lexeme_id, key));
        }
    }
    Ok(keys)
}

/// Compares a stored lexeme with the new version. `None` means that the version
/// confirms none of its senses. Stored text that the version still lists is kept.
fn compare(
    lexeme: &StoredLexeme,
    snapshot: &HashMap<String, SnapshotConcept>,
) -> Option<ConfirmedLexeme> {
    let mut listed_forms: Vec<&str> = Vec::new();
    let mut senses = Vec::new();
    for sense in &lexeme.senses {
        let Some(concept) = snapshot.get(&sense.concept_key) else {
            continue;
        };
        let Some((first_gloss, first_url)) = concept.glosses.first() else {
            continue;
        };
        let forms: Vec<&(String, String, Option<Derivation>)> = concept
            .forms
            .iter()
            .filter(|(language, form, _)| {
                *language == lexeme.language
                    && normalize(language, form)
                        .is_ok_and(|form| form.normalized() == lexeme.normalized_form)
            })
            .collect();
        if forms.is_empty() {
            continue;
        }
        listed_forms.extend(forms.iter().map(|(_, form, _)| form.as_str()));
        // A form the version lists for this sense is not derived, as in combining.
        let derivation = if forms.iter().any(|(_, _, derivation)| derivation.is_none()) {
            None
        } else {
            forms[0].2.clone()
        };
        let same_gloss = concept.glosses.iter().any(|(g, _)| *g == sense.gloss);
        let same_url = concept
            .glosses
            .iter()
            .any(|(_, url)| *url == sense.attribution_url);
        senses.push(ConfirmedSense {
            sense_id: sense.sense_id,
            gloss: if same_gloss {
                &sense.gloss
            } else {
                first_gloss
            }
            .clone(),
            attribution_url: if same_url {
                &sense.attribution_url
            } else {
                first_url
            }
            .clone(),
            changed: !(same_gloss && same_url),
            derivation,
        });
    }
    let first_form = *listed_forms.first()?;
    let new_display_form =
        (!listed_forms.contains(&lexeme.display_form.as_str())).then(|| first_form.to_owned());
    if new_display_form.is_some() {
        for sense in &mut senses {
            sense.changed = true;
        }
    }
    Some(ConfirmedLexeme {
        lexeme_id: lexeme.lexeme_id,
        new_display_form,
        senses,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use async_trait::async_trait;

    use super::{
        ConfirmedLexeme, RevalidationSession, SnapshotConcept, StoredEntry, StoredLexeme, compare,
        revalidate,
    };
    use crate::application::activate_version::ActivationStoreError;
    use crate::domain::lexeme::LexemeId;
    use crate::domain::provenance::{Derivation, RuleVersion};
    use crate::domain::sense::SenseId;

    const URL: &str = "https://en.wiktionary.org/wiki/dog";

    fn lexeme(id: u8, language: &str, form: &str, keys: &[&str]) -> StoredLexeme {
        let entry = |(index, key): (usize, &&str)| StoredEntry {
            sense_id: SenseId::from_bytes([id * 10 + u8::try_from(index).expect("index"); 16]),
            concept_key: (*key).to_owned(),
            gloss: format!("gloss {key}"),
            attribution_url: URL.to_owned(),
        };
        StoredLexeme {
            lexeme_id: LexemeId::from_bytes([id; 16]),
            language: language.to_owned(),
            normalized_form: form.to_lowercase(),
            display_form: form.to_owned(),
            search_key: None,
            senses: keys.iter().enumerate().map(entry).collect(),
        }
    }

    fn concept(gloss: &str, url: &str, forms: &[(&str, &str)]) -> SnapshotConcept {
        SnapshotConcept {
            glosses: vec![(gloss.to_owned(), url.to_owned())],
            forms: forms
                .iter()
                .map(|(language, form)| ((*language).to_owned(), (*form).to_owned(), None))
                .collect(),
        }
    }

    fn snapshot(concepts: &[(&str, SnapshotConcept)]) -> HashMap<String, SnapshotConcept> {
        concepts
            .iter()
            .map(|(key, concept)| ((*key).to_owned(), concept.clone()))
            .collect()
    }

    #[test]
    fn listed_content_is_unchanged_and_unlisted_senses_are_not_confirmed() {
        let new = snapshot(&[
            (
                "a",
                concept("gloss a", URL, &[("en", "dog"), ("ru", "пёс")]),
            ),
            ("b", concept("gloss b", URL, &[("en", "dog")])),
        ]);
        // `b` no longer lists the Russian form, and `c` is gone.
        let confirmed = compare(&lexeme(1, "ru", "пёс", &["a", "b", "c"]), &new).expect("listed");
        assert_eq!(confirmed.new_display_form, None);
        assert_eq!(confirmed.senses.len(), 1);
        let sense = &confirmed.senses[0];
        assert_eq!(sense.sense_id, SenseId::from_bytes([10; 16]));
        assert_eq!(
            (sense.gloss.as_str(), sense.attribution_url.as_str()),
            ("gloss a", URL)
        );
        assert!(!sense.changed);

        assert_eq!(compare(&lexeme(1, "ru", "пёс", &["b", "c"]), &new), None);
        // An equal form in another language confirms nothing.
        assert_eq!(compare(&lexeme(1, "sr-Latn", "dog", &["a"]), &new), None);
    }

    #[test]
    fn changed_gloss_attribution_or_display_form_is_updated() {
        let stored = lexeme(1, "en", "dog", &["a"]);
        let edited = snapshot(&[("a", concept("Edited.", URL, &[("en", "dog")]))]);
        let sense = compare(&stored, &edited).expect("listed").senses.remove(0);
        assert_eq!((sense.gloss.as_str(), sense.changed), ("Edited.", true));

        let moved = snapshot(&[("a", concept("gloss a", "https://x.org/d", &[("en", "dog")]))]);
        let sense = compare(&stored, &moved).expect("listed").senses.remove(0);
        assert_eq!(sense.attribution_url, "https://x.org/d");
        assert!(sense.changed);

        let recased = snapshot(&[("a", concept("gloss a", URL, &[("en", "Dog")]))]);
        let confirmed = compare(&stored, &recased).expect("listed");
        assert_eq!(confirmed.new_display_form.as_deref(), Some("Dog"));
        assert!(confirmed.senses[0].changed);
    }

    #[test]
    fn a_sense_is_derived_only_while_every_listed_form_of_it_is_derived() {
        let derivation = Derivation {
            rule: RuleVersion::parse("sr-cyrl-latn/1").expect("rule"),
            derived_from: "пас".to_owned(),
        };
        let stored = lexeme(1, "sr-Latn", "pas", &["a"]);
        let derived = |forms: &[&str]| {
            let mut concept = concept("gloss a", URL, &[("en", "dog")]);
            for form in forms {
                let mark = form.starts_with('p').then(|| derivation.clone());
                concept
                    .forms
                    .push(("sr-Latn".to_owned(), (*form).to_owned(), mark));
            }
            let confirmed = compare(&stored, &snapshot(&[("a", concept)])).expect("listed");
            let sense = &confirmed.senses[0];
            assert_eq!(sense.sense_id, SenseId::from_bytes([10; 16]));
            sense.derivation.clone()
        };
        // Lowercase `p` marks a derived form, uppercase `P` a listed one.
        assert_eq!(derived(&["pas"]), Some(derivation.clone()));
        assert_eq!(derived(&["Pas"]), None);
        assert_eq!(derived(&["pas", "Pas"]), None);
    }

    /// Records the order of the steps; `fails` makes `confirm` fail.
    #[derive(Default)]
    struct FakeSession {
        lexemes: Vec<StoredLexeme>,
        snapshot: HashMap<String, SnapshotConcept>,
        fails: bool,
        steps: Vec<&'static str>,
        confirmed: Vec<ConfirmedLexeme>,
        search_keys: Vec<(LexemeId, String)>,
    }

    #[async_trait]
    impl RevalidationSession for FakeSession {
        async fn delete_unreferenced_withdrawn(&mut self) -> Result<(), ActivationStoreError> {
            self.steps.push("delete");
            Ok(())
        }

        async fn follow_edited_concepts(&mut self) -> Result<(), ActivationStoreError> {
            self.steps.push("follow");
            Ok(())
        }

        /// Two lexemes at a time, whatever the limit.
        async fn lexemes_after(
            &mut self,
            after: LexemeId,
            _: u32,
        ) -> Result<Vec<StoredLexeme>, ActivationStoreError> {
            let next = self.lexemes.iter().filter(|l| l.lexeme_id > after);
            Ok(next.take(2).cloned().collect())
        }

        async fn snapshot_concepts(
            &mut self,
            keys: &[&str],
        ) -> Result<HashMap<String, SnapshotConcept>, ActivationStoreError> {
            let wanted = self
                .snapshot
                .iter()
                .filter(|(k, _)| keys.contains(&k.as_str()));
            Ok(wanted.map(|(k, v)| (k.clone(), v.clone())).collect())
        }

        async fn confirm(
            &mut self,
            lexemes: &[ConfirmedLexeme],
        ) -> Result<(), ActivationStoreError> {
            if self.fails {
                return Err(ActivationStoreError::Unavailable);
            }
            self.steps.push("confirm");
            self.confirmed.extend_from_slice(lexemes);
            Ok(())
        }

        async fn store_search_keys(
            &mut self,
            keys: &[(LexemeId, String)],
        ) -> Result<(), ActivationStoreError> {
            self.steps.push("keys");
            self.search_keys.extend_from_slice(keys);
            Ok(())
        }

        async fn remove_unconfirmed(&mut self) -> Result<(), ActivationStoreError> {
            self.steps.push("remove");
            Ok(())
        }
    }

    /// Lexeme 1 has no search key, 2 an outdated one and 3 the current one.
    fn session(fails: bool) -> FakeSession {
        let with_key = |mut lexeme: StoredLexeme, key: &str| {
            lexeme.search_key = Some(key.to_owned());
            lexeme
        };
        FakeSession {
            lexemes: vec![
                lexeme(1, "en", "dog", &["a"]),
                with_key(lexeme(2, "en", "fish", &["gone"]), "físh"),
                with_key(lexeme(3, "ru", "пёс", &["a"]), "пёс"),
            ],
            snapshot: snapshot(&[(
                "a",
                concept("gloss a", URL, &[("en", "dog"), ("ru", "пёс")]),
            )]),
            fails,
            ..FakeSession::default()
        }
    }

    #[tokio::test]
    async fn every_batch_is_confirmed_before_the_rest_is_removed() {
        let mut session = session(false);
        revalidate(&mut session).await.expect("revalidated");
        assert_eq!(
            session.steps,
            ["delete", "follow", "confirm", "keys", "confirm", "remove"]
        );
        let ids: Vec<LexemeId> = session.confirmed.iter().map(|l| l.lexeme_id).collect();
        assert_eq!(ids, [[1; 16], [3; 16]].map(LexemeId::from_bytes));
        assert_eq!(
            session.search_keys,
            [
                (LexemeId::from_bytes([1; 16]), "dog".to_owned()),
                (LexemeId::from_bytes([2; 16]), "fish".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn a_form_without_normalisation_gets_no_search_key() {
        let mut session = session(false);
        session.lexemes.insert(0, lexeme(0, "de", "hund", &["a"]));
        revalidate(&mut session).await.expect("revalidated");
        let ids: Vec<LexemeId> = session.confirmed.iter().map(|l| l.lexeme_id).collect();
        assert_eq!(ids, [[1; 16], [3; 16]].map(LexemeId::from_bytes));
        let keyed: Vec<LexemeId> = session.search_keys.iter().map(|k| k.0).collect();
        assert_eq!(keyed, [[1; 16], [2; 16]].map(LexemeId::from_bytes));
        assert_eq!(session.steps.last(), Some(&"remove"));
    }

    #[tokio::test]
    async fn a_failed_batch_stops_before_removal() {
        let mut session = session(true);
        assert_eq!(
            revalidate(&mut session).await,
            Err(ActivationStoreError::Unavailable)
        );
        assert_eq!(session.steps, ["delete", "follow"]);
        assert!(session.search_keys.is_empty());
    }
}
