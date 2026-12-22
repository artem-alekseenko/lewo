//! Feature 018 knowledge domain invariants (T013, DM-001, DM-007).
//!
//! DM-001: a `Sense` refers to exactly one `Lexeme` and one `Concept`, and a `Concept`
//! has at most one `Sense` per `Lexeme`. DM-007: a record left without provenance is
//! `withdrawn`. Property cases are generated from fixed seeds so every run checks the
//! same cases; sets have 2–7 catalogue languages (spec verification table).
//!
//! Uniqueness of (lexeme, concept) across stored rows is the
//! `senses_lexeme_concept_key` constraint, checked in `knowledge_migrations.rs`. This file
//! checks the domain side: the pair is fixed when a sense is built and never changes.

use std::collections::{BTreeSet, HashMap, HashSet};

use knowledge::domain::DomainError;
use knowledge::domain::concept::{Concept, ConceptId, ConceptStatus};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::{Lexeme, LexemeId, LexicalCategory, SubjectType};
use knowledge::domain::provenance::{
    AttributionUrl, Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId, SourceVersionId,
};
use knowledge::domain::sense::{Gloss, Sense, SenseId, SenseStatus};
use shared_kernel::ServerInstant;

const LANGUAGES: [&str; 8] = ["en", "fr", "it", "pt", "ru", "sr", "he", "ar"];
const SOURCES: [&str; 4] = [
    "wiktionary-en-wiktextract",
    "source-b",
    "source-c",
    "source-d2",
];
const PROPERTY_CASES: u64 = 256;

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        LANGUAGES.contains(&tag)
    }
}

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

    /// A set of 2–7 distinct catalogue languages.
    fn languages(&mut self) -> Vec<&'static str> {
        let count = 2 + self.below(6);
        let mut pool = LANGUAGES.to_vec();
        let mut chosen = Vec::with_capacity(count);
        for _ in 0..count {
            chosen.push(pool.swap_remove(self.below(pool.len())));
        }
        chosen
    }
}

fn language(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue language")
}

fn lexeme(cases: &mut Cases, tag: &str, index: usize) -> Lexeme {
    let category = LexicalCategory::ALL[cases.below(LexicalCategory::ALL.len())];
    Lexeme::new(
        LexemeId::from_bytes(cases.id()),
        language(tag),
        &format!("Form{index}"),
        SubjectType::Word,
        Some(category),
    )
    .expect("valid lexeme")
}

fn concept(cases: &mut Cases) -> Concept {
    Concept::new(ConceptId::from_bytes(cases.id()))
}

fn gloss() -> Gloss {
    Gloss::parse("a domesticated animal").expect("valid gloss")
}

fn entry(cases: &mut Cases, source: &str) -> ProvenanceEntry {
    let rule = |value: &str| RuleVersion::parse(value).expect("valid rule version");
    ProvenanceEntry {
        source_id: SourceId::parse(source).expect("valid source id"),
        declaration_version: 1,
        source_version_id: SourceVersionId::from_bytes(cases.id()),
        licence: Licence::parse("CC-BY-SA-4.0").expect("valid licence"),
        attribution_url: AttributionUrl::parse("https://en.wiktionary.org/wiki/dog")
            .expect("valid attribution URL"),
        retrieved_at: ServerInstant::from_unix_micros(1_766_000_000_000_000),
        rule_versions: RuleVersions {
            normalization: rule("lexeme-normalization/2"),
            mapping: rule("wiktextract-mapping/2"),
            combining: rule("knowledge-combining/1"),
        },
        derivation: None,
    }
}

fn sense(cases: &mut Cases, lexeme: &Lexeme, concept: &Concept, sources: &[&str]) -> Sense {
    let provenance = sources.iter().map(|source| entry(cases, source)).collect();
    Sense::new(
        SenseId::from_bytes(cases.id()),
        lexeme,
        concept,
        gloss(),
        provenance,
    )
    .expect("valid sense")
}

fn source_set(sense: &Sense) -> BTreeSet<String> {
    sense
        .provenance()
        .iter()
        .map(|entry| entry.source_id.as_str().to_owned())
        .collect()
}

// DM-001 --------------------------------------------------------------------------------

#[test]
fn sense_refers_to_exactly_the_lexeme_and_concept_it_was_built_from() {
    let mut cases = Cases(0x0180_0001);
    for _ in 0..PROPERTY_CASES {
        let languages = cases.languages();
        let shared = concept(&mut cases);
        assert_eq!(shared.status(), ConceptStatus::Candidate);
        for (index, tag) in languages.iter().enumerate() {
            let word = lexeme(&mut cases, tag, index);
            let built = sense(&mut cases, &word, &shared, &[SOURCES[0]]);
            assert_eq!(built.lexeme_id(), word.id());
            assert_eq!(built.concept_id(), shared.id());
        }
    }
}

#[test]
fn provenance_changes_never_move_a_sense_to_another_lexeme_or_concept() {
    let mut cases = Cases(0x0180_0002);
    for _ in 0..PROPERTY_CASES {
        let tag = cases.languages()[0];
        let word = lexeme(&mut cases, tag, 0);
        let meaning = concept(&mut cases);
        let mut subject = sense(&mut cases, &word, &meaning, &[]);
        for _ in 0..12 {
            let source = SOURCES[cases.below(SOURCES.len())];
            if cases.below(2) == 0 {
                let confirmation = entry(&mut cases, source);
                subject.confirm(confirmation);
            } else {
                subject.remove_source(&SourceId::parse(source).expect("valid source id"));
            }
            assert_eq!(subject.lexeme_id(), word.id());
            assert_eq!(subject.concept_id(), meaning.id());
        }
    }
}

#[test]
fn senses_of_one_concept_have_one_sense_per_lexeme() {
    let mut cases = Cases(0x0180_0003);
    for _ in 0..PROPERTY_CASES {
        let languages = cases.languages();
        let concepts: Vec<Concept> = (0..1 + cases.below(3))
            .map(|_| concept(&mut cases))
            .collect();
        let lexemes: Vec<Lexeme> = languages
            .iter()
            .enumerate()
            .map(|(index, tag)| lexeme(&mut cases, tag, index))
            .collect();

        let mut senses = Vec::new();
        for meaning in &concepts {
            for word in &lexemes {
                senses.push(sense(&mut cases, word, meaning, &[SOURCES[1]]));
            }
        }

        let pairs: HashSet<(LexemeId, ConceptId)> = senses
            .iter()
            .map(|s| (s.lexeme_id(), s.concept_id()))
            .collect();
        assert_eq!(pairs.len(), senses.len(), "one sense per (lexeme, concept)");

        let mut per_concept: HashMap<ConceptId, HashSet<LexemeId>> = HashMap::new();
        for built in &senses {
            let fresh = per_concept
                .entry(built.concept_id())
                .or_default()
                .insert(built.lexeme_id());
            assert!(fresh, "a concept has at most one sense per lexeme");
        }
        for meaning in &concepts {
            assert_eq!(per_concept[&meaning.id()].len(), lexemes.len());
        }
    }
}

// DM-007 --------------------------------------------------------------------------------

#[test]
fn record_built_without_provenance_is_withdrawn() {
    let mut cases = Cases(0x0180_0007);
    let word = lexeme(&mut cases, "en", 0);
    let meaning = concept(&mut cases);
    let bare = sense(&mut cases, &word, &meaning, &[]);
    assert!(bare.provenance().is_empty());
    assert_eq!(bare.status(), SenseStatus::Withdrawn);
    assert_eq!(bare.status().as_str(), "withdrawn");

    let confirmed = sense(&mut cases, &word, &meaning, &[SOURCES[0]]);
    assert_eq!(confirmed.status(), SenseStatus::Candidate);
}

#[test]
fn removing_the_last_source_withdraws_and_a_new_confirmation_restores() {
    let mut cases = Cases(0x0180_0008);
    let word = lexeme(&mut cases, "ru", 0);
    let meaning = concept(&mut cases);
    let mut subject = sense(&mut cases, &word, &meaning, &[SOURCES[0], SOURCES[1]]);

    subject.remove_source(&SourceId::parse(SOURCES[0]).expect("valid source id"));
    assert_eq!(subject.status(), SenseStatus::Candidate);
    subject.remove_source(&SourceId::parse(SOURCES[1]).expect("valid source id"));
    assert_eq!(subject.status(), SenseStatus::Withdrawn);

    let confirmation = entry(&mut cases, SOURCES[2]);
    subject.confirm(confirmation);
    assert_eq!(subject.status(), SenseStatus::Candidate);
}

#[test]
fn status_is_withdrawn_exactly_when_no_provenance_remains() {
    let mut cases = Cases(0x0180_0009);
    for _ in 0..PROPERTY_CASES {
        let tag = cases.languages()[0];
        let word = lexeme(&mut cases, tag, 0);
        let meaning = concept(&mut cases);
        let initial: Vec<&str> = SOURCES
            .iter()
            .copied()
            .filter(|_| cases.below(2) == 0)
            .collect();
        let mut subject = sense(&mut cases, &word, &meaning, &initial);
        let mut model: BTreeSet<String> = initial.iter().map(|s| (*s).to_owned()).collect();

        for _ in 0..16 {
            let source = SOURCES[cases.below(SOURCES.len())];
            if cases.below(3) == 0 {
                let confirmation = entry(&mut cases, source);
                subject.confirm(confirmation);
                model.insert(source.to_owned());
            } else {
                subject.remove_source(&SourceId::parse(source).expect("valid source id"));
                model.remove(source);
            }

            assert_eq!(source_set(&subject), model);
            assert_eq!(
                subject.provenance().len(),
                model.len(),
                "one entry per source"
            );
            let expected = if model.is_empty() {
                SenseStatus::Withdrawn
            } else {
                SenseStatus::Candidate
            };
            assert_eq!(subject.status(), expected);
        }
    }
}

#[test]
fn two_entries_from_one_source_are_rejected() {
    let mut cases = Cases(0x0180_000A);
    let word = lexeme(&mut cases, "fr", 0);
    let meaning = concept(&mut cases);
    let provenance = vec![entry(&mut cases, SOURCES[3]), entry(&mut cases, SOURCES[3])];
    assert_eq!(
        Sense::new(
            SenseId::from_bytes(cases.id()),
            &word,
            &meaning,
            gloss(),
            provenance
        ),
        Err(DomainError::DuplicateProvenanceSource)
    );
}
