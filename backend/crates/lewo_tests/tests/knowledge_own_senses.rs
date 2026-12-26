//! Feature 028 regressions on real records (T010, FR-001, FR-003, AC-US1-001 to
//! AC-US1-004).
//!
//! `fixtures/wiktextract/own-senses.jsonl.gz` holds, unchanged and in file order,
//! every English line of the pinned file (`raw-wiktextract-data.jsonl.gz` of
//! 2026-10-01) whose word folds to `colours`, `coloured`, `neighbors`, `neighboring`,
//! `organised` or `utilized`, or to a word they lead to: `colour`, `colored`,
//! `neighbor`, `organise`, `organized`, `utilize`. In that file `coloured` reaches
//! `colored` and `organised` reaches `organized` through a full word. `colour`,
//! `neighbor` and `utilize` have no translation and no full word, so the other four
//! words keep the typed form's result.
//!
//! For the language sets native `ru` with `sr-Latn` and native `sr-Latn` with `ru`
//! every result holds every own meaning of the typed form with its Russian
//! translations; the fixture has no Serbian translation. A result of a successful
//! fallback holds no structural note of the typed form (FR-003); every other result
//! keeps the notes. `neighboring` has its own Russian translation and needs no
//! fallback (AC-US1-004).
//!
//! T011 (FR-004, FR-005, FR-007) adds rows to the active version: `berths` with an own
//! verb meaning without any translation and an own noun meaning whose gloss equals one
//! of its base word `berth`, which has more translations; `leaves` with two base words;
//! `fone` with four full words, of which three are tried. Every result of the real and
//! the added words lists no `Concept` twice, lists each meaning exactly as the lookup
//! of its own word serves it, so no translation moves, and equals a second run.
//!
//! T012 (FR-008, DM-001): the first lookups of the fixture words store L1 records and
//! L2 rows of the words the source was asked for and of no other word. Repeated
//! lookups leave the row digests of lookup records, lexemes, concepts, senses and
//! provenance unchanged.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, Meaning, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::ports::source::{
    FormLink, SourceAnswer, SourceDeclaration, SourceError, SourceRequest,
};
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::LexicalCategory;
use knowledge::domain::provenance::SourceId;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// What the fixture holds for one typed word.
struct Word {
    form: &'static str,
    /// Own meanings: English gloss and Russian translations.
    own: &'static [(&'static str, &'static [&'static str])],
    /// Structural notes of the typed form.
    notes: &'static [&'static str],
    /// Whether a fallback succeeds; the same for both language sets.
    fallback: bool,
}

const NEIGHBORING_TRANSLATED: &str = "Situated or living nearby or adjacent to";

/// The language sets: native language and the other requested language.
const SETS: [(&str, &str); 2] = [("ru", "sr-Latn"), ("sr-Latn", "ru")];

const WORDS: &[Word] = &[
    Word {
        form: "colours",
        own: &[(
            "Flag denoting the nationality of a vessel, flown from the stern.",
            &[],
        )],
        notes: &[
            "plural of colour",
            "third-person singular simple present indicative of colour",
        ],
        fallback: false,
    },
    Word {
        form: "coloured",
        own: &[
            (
                "Alternative letter-case form of coloured (\u{201c}nonwhite, or mixed-race\u{201d}).",
                &[],
            ),
            (
                "Alternative letter-case form of coloured (\u{201c}nonwhite or mixed-race person; Black\u{201d}).",
                &[],
            ),
        ],
        // The import links the spelling gloss to `colored`, so it is a note
        // (027 FR-011).
        notes: &[
            "British standard spelling of colored.",
            "Alternative form of colored.",
            "simple past and past participle of colour",
        ],
        fallback: true,
    },
    Word {
        form: "neighbors",
        own: &[("A surname.", &[])],
        notes: &[
            "plural of neighbor",
            "third-person singular simple present indicative of neighbor",
            "plural of Neighbor",
        ],
        fallback: false,
    },
    Word {
        form: "neighboring",
        own: &[
            ("Situated or living nearby or adjacent to.", &[]),
            (
                NEIGHBORING_TRANSLATED,
                // The fixture keeps the stress marks.
                &["сосе\u{301}дний", "близлежа\u{301}щий"],
            ),
        ],
        notes: &["present participle and gerund of neighbor"],
        fallback: false,
    },
    Word {
        form: "organised",
        own: &[],
        notes: &[
            "Alternative spelling of organized.",
            "simple past and past participle of organise",
        ],
        fallback: true,
    },
    Word {
        form: "utilized",
        own: &[("Being used.", &[])],
        notes: &["simple past and past participle of utilize"],
        fallback: false,
    },
];

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "sr-Latn")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
}

/// Pool whose sessions first run `set_role`.
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                sqlx::query(set_role).execute(&mut *connection).await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect pool after {set_role}"))
}

/// Imports and activates the fixture under the operator import role.
async fn activate_fixture(db: &IsolatedDatabase) -> Result<()> {
    let runtime =
        SnapshotImportRuntime::new(role_pool(db, "SET ROLE lewo_knowledge_import").await?);
    let digest = String::from_utf8(fixture("own-senses.sha256")?)?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let label = VersionLabel::parse("fixture-own-senses").map_err(|e| anyhow::anyhow!("{e}"))?;
    let snapshot = fixture("own-senses.jsonl.gz")?;
    runtime
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .context("import fixture")?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .context("activate fixture")?;
    Ok(())
}

/// Whether `meaning` belongs to the typed word; English forms fold case.
fn of_word(meaning: &Meaning, form: &str) -> bool {
    meaning.typed.display_form.to_lowercase() == form
}

fn russian(meaning: &Meaning) -> BTreeSet<&str> {
    meaning
        .translations
        .get(&lang("ru"))
        .into_iter()
        .flatten()
        .map(|view| view.display_form.as_str())
        .collect()
}

/// Checks one result against what the fixture holds for `word`.
fn check(word: &Word, native: &str, result: &LookupResult) -> Result<()> {
    let context = || format!("{} with native {native}: {result:#?}", word.form);
    let typed: Vec<&Meaning> = result
        .meanings
        .iter()
        .filter(|meaning| of_word(meaning, word.form))
        .collect();

    // Every own meaning, once, with its Russian translations (FR-001).
    for (gloss, forms) in word.own {
        let found: Vec<_> = typed
            .iter()
            .filter(|meaning| meaning.gloss_en.as_str() == *gloss)
            .collect();
        ensure!(
            found.len() == 1,
            "own meaning {gloss:?} once: {}",
            context()
        );
        let expected: BTreeSet<&str> = forms.iter().copied().collect();
        ensure!(
            russian(found[0]) == expected,
            "Russian translations of {gloss:?}: {}",
            context()
        );
    }

    // A successful fallback lists meanings of another word first and leaves out the
    // notes of the typed form (FR-003, AC-US1-001, AC-US1-003); otherwise the typed
    // form's result keeps them.
    let resolved = result.meanings.iter().any(|m| !of_word(m, word.form));
    ensure!(resolved == word.fallback, "fallback: {}", context());
    if word.fallback {
        ensure!(
            result
                .meanings
                .first()
                .is_some_and(|m| !of_word(m, word.form)),
            "the other word comes first: {}",
            context()
        );
    }
    let mut expected: BTreeSet<&str> = word.own.iter().map(|(gloss, _)| *gloss).collect();
    if !word.fallback {
        expected.extend(word.notes.iter().copied());
    }
    let listed: BTreeSet<&str> = typed.iter().map(|m| m.gloss_en.as_str()).collect();
    ensure!(
        listed == expected && typed.len() == expected.len(),
        "meanings of the typed form: {}",
        context()
    );
    Ok(())
}

#[tokio::test]
async fn real_records_keep_own_meanings_and_leave_out_notes_after_a_fallback() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_own_senses").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture(&db).await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;

    for (native, other) in SETS {
        for word in WORDS {
            let request = LookupRequest {
                language: lang("en"),
                form: word.form.to_owned(),
                native_language: lang(native),
                requested_languages: vec![lang(native), lang(other)],
            };
            let result = lookup(&store, &quota, &registry, &request)
                .await
                .map_err(|e| anyhow::anyhow!("lookup {} with {native}: {e:?}", word.form))?;
            check(word, native, &result)?;

            // `neighboring` serves Russian through its own meaning (AC-US1-004).
            if native == "ru" && word.form == "neighboring" {
                let own = result
                    .meanings
                    .iter()
                    .find(|m| m.gloss_en.as_str() == NEIGHBORING_TRANSLATED)
                    .context("translated own meaning of neighboring")?;
                ensure!(
                    own.translations.contains_key(&lang("ru")),
                    "neighboring has its own Russian translation: {result:#?}"
                );
            }
        }
    }
    Ok(())
}

/// The Wiktionary source that names no form links, so a lookup serves the typed word's
/// own result without any fallback.
struct OwnResultOnly(WiktionarySource);

#[async_trait]
impl KnowledgeSource for OwnResultOnly {
    fn declaration(&self) -> &SourceDeclaration {
        self.0.declaration()
    }

    fn mapping_rule(&self) -> &str {
        self.0.mapping_rule()
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        self.0.lookup(request).await
    }

    async fn form_links(&self, _: &LanguageTag, _: &str) -> Result<Vec<FormLink>, SourceError> {
        Ok(Vec::new())
    }
}

const BERTH_SLEEP: &str = "A place to sleep on a ship.";
const BERTH_WHARF: &str = "A place for a ship at a wharf.";
const BERTHS_MOOR: &str = "Moors a ship, in slang.";

/// Adds the words of T011 to the active version under the operator import role.
async fn insert_added_words(operator: &PgPool) -> Result<()> {
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, alternative_of, base_form)
         SELECT source_version_id, t.key, 'en', t.form, t.form, t.pos, t.gloss, t.concept,
                t.full_word, t.base
         FROM knowledge.source_versions,
              (VALUES ('900:s0', 'berths', 'noun', 'plural of berth', 'c-berths-note', NULL,
                       'berth'),
                      ('900:s1', 'berths', 'verb',
                       'third-person singular simple present indicative of berth',
                       'c-berths-verb-note', NULL, 'berth'),
                      ('900:s2', 'berths', 'noun', $1, 'c-berths-sleep', NULL, NULL),
                      ('900:s3', 'berths', 'verb', $3, 'c-berths-moor', NULL, NULL),
                      ('901:s0', 'berth', 'noun', $1, 'c-berth-sleep', NULL, NULL),
                      ('901:s1', 'berth', 'noun', $2, 'c-berth-wharf', NULL, NULL),
                      ('902:s0', 'leaves', 'noun', 'plural of leaf', 'c-leaves-note', NULL,
                       'leaf'),
                      ('902:s1', 'leaves', 'verb',
                       'third-person singular simple present indicative of leave',
                       'c-leaves-verb-note', NULL, 'leave'),
                      ('902:s2', 'leaves', 'noun', 'Tea leaves, in slang.', 'c-leaves-tea',
                       NULL, NULL),
                      ('903:s0', 'leaf', 'noun', 'The green part of a plant.', 'c-leaf', NULL,
                       NULL),
                      ('904:s0', 'leave', 'noun', 'Permission to be absent.', 'c-leave', NULL,
                       NULL),
                      ('905:s0', 'fone', 'noun', 'Alternative spelling of phone.', 'c-fone-1',
                       'phone', NULL),
                      ('910:s0', 'fone', 'noun', 'Alternative spelling of fon.', 'c-fone-2',
                       'fon', NULL),
                      ('911:s0', 'fone', 'noun', 'Alternative spelling of foan.', 'c-fone-3',
                       'foan', NULL),
                      ('912:s0', 'fone', 'noun', 'Alternative spelling of fohn.', 'c-fone-4',
                       'fohn', NULL),
                      ('912:s1', 'fone', 'noun', 'A cheap mobile, in slang.', 'c-fone-own',
                       NULL, NULL),
                      ('906:s0', 'phone', 'noun', 'A telephone.', 'c-phone', NULL, NULL),
                      ('907:s0', 'fon', 'noun', 'An old fool.', 'c-fon', NULL, NULL),
                      ('908:s0', 'foan', 'noun', 'A foe, in dialect.', 'c-foan', NULL, NULL),
                      ('909:s0', 'fohn', 'noun', 'A warm dry wind.', 'c-fohn', NULL, NULL))
              AS t (key, form, pos, gloss, concept, full_word, base)
         WHERE status = 'active'",
    )
    .bind(BERTH_SLEEP)
    .bind(BERTH_WHARF)
    .bind(BERTHS_MOOR)
    .execute(operator)
    .await
    .context("insert added words")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, t.lang, t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-berth-sleep', 'ru', 'койка'), ('c-berth-sleep', 'sr-Latn', 'ležaj'),
                      ('c-berth-sleep', 'sr-Latn', 'kabina'), ('c-berth-wharf', 'ru', 'причал'),
                      ('c-berths-sleep', 'sr-Latn', 'ležaj'), ('c-leaf', 'sr-Latn', 'list'),
                      ('c-leave', 'ru', 'отпуск'), ('c-fon', 'sr-Latn', 'budala'),
                      ('c-foan', 'ru', 'враг'), ('c-fohn', 'ru', 'фён'))
              AS t (concept, lang, form)
         WHERE status = 'active'",
    )
    .execute(operator)
    .await
    .context("insert translations of added words")?;
    Ok(())
}

/// Display form and gloss of each meaning, in result order.
fn listed(result: &LookupResult) -> Vec<(&str, &str)> {
    result
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.as_str(), m.gloss_en.as_str()))
        .collect()
}

/// Translations of `meaning` into `tag` as a set of display forms.
fn forms_in<'m>(meaning: &'m Meaning, tag: &str) -> BTreeSet<&'m str> {
    meaning
        .translations
        .get(&lang(tag))
        .into_iter()
        .flatten()
        .map(|view| view.display_form.as_str())
        .collect()
}

/// The meaning of `word` with `gloss` in `result`.
fn meaning<'r>(result: &'r LookupResult, word: &str, gloss: &str) -> Result<&'r Meaning> {
    result
        .meanings
        .iter()
        .find(|m| m.typed.display_form == word && m.gloss_en.as_str() == gloss)
        .with_context(|| format!("meaning {word} {gloss:?}: {result:#?}"))
}

/// Feature 028 FR-004, FR-005, FR-007 on the real and the added words, for native
/// `ru` with `sr-Latn` and native `sr-Latn` with `ru`.
#[tokio::test]
async fn joined_results_keep_every_meaning_once_unchanged_and_in_order() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_own_senses_join")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture(&db).await?;
    insert_added_words(&role_pool(&db, "SET ROLE lewo_knowledge_import").await?).await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let wiktionary =
        || dictionary_source::source(pool.clone()).map_err(|e| anyhow::anyhow!("{e:?}"));
    let source: Arc<dyn KnowledgeSource> = Arc::new(wiktionary()?);
    let linked = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let own_only: Arc<dyn KnowledgeSource> = Arc::new(OwnResultOnly(wiktionary()?));
    let own_only =
        SourceRegistry::build(&order, &[own_only]).map_err(|e| anyhow::anyhow!("{e}"))?;
    // `own` serves each word's own result; `linked` runs the fallback.
    let look = |registry: &'static str, native: &'static str, form: String| {
        let (store, quota) = (&store, &quota);
        let registry = if registry == "own" {
            &own_only
        } else {
            &linked
        };
        let other = SETS
            .iter()
            .find(|(set_native, _)| *set_native == native)
            .map(|(_, other)| *other)
            .expect("a native language of SETS");
        async move {
            let request = LookupRequest {
                language: lang("en"),
                form: form.clone(),
                native_language: lang(native),
                requested_languages: vec![lang(native), lang(other)],
            };
            lookup(store, quota, registry, &request)
                .await
                .map_err(|e| anyhow::anyhow!("lookup {form} with {native}: {e:?}"))
        }
    };

    let words = WORDS
        .iter()
        .map(|word| word.form)
        .chain(["berths", "leaves", "fone"]);
    for (native, _) in SETS {
        for form in words.clone() {
            let result = look("linked", native, form.to_owned()).await?;
            let context = || format!("{form} with native {native}: {result:#?}");

            // Two runs give equal lists.
            let again = look("linked", native, form.to_owned()).await?;
            ensure!(again == result, "second run differs: {}", context());

            // No `Concept` appears twice (FR-005).
            let concepts: BTreeSet<_> = result.meanings.iter().map(|m| m.concept_id).collect();
            ensure!(
                concepts.len() == result.meanings.len(),
                "a Concept twice: {}",
                context()
            );

            // Each meaning is listed as the lookup of its own word serves it: same
            // identifiers, provenance, translations and preselection (FR-005).
            for listed in &result.meanings {
                let word = listed.typed.display_form.clone();
                let own = look("own", native, word.clone()).await?;
                let served = own
                    .meanings
                    .iter()
                    .find(|m| m.concept_id == listed.concept_id)
                    .with_context(|| format!("{word} serves {listed:#?}: {own:#?}"))?;
                ensure!(
                    served == listed,
                    "meaning changed from {served:#?}: {}",
                    context()
                );
            }
        }
    }

    // `berths` → `berth`: the translated meanings of `berth` first, then the own noun
    // with the same gloss and only its Serbian translation, then the own verb without
    // any translation; the notes are left out (FR-004).
    let berths = look("linked", "ru", "berths".to_owned()).await?;
    assert_eq!(
        listed(&berths),
        [
            ("berth", BERTH_SLEEP),
            ("berth", BERTH_WHARF),
            ("berths", BERTH_SLEEP),
            ("berths", BERTHS_MOOR),
        ],
        "{berths:#?}"
    );
    let base_sleep = meaning(&berths, "berth", BERTH_SLEEP)?;
    let own_sleep = meaning(&berths, "berths", BERTH_SLEEP)?;
    let own_verb = meaning(&berths, "berths", BERTHS_MOOR)?;
    ensure!(
        base_sleep.concept_id != own_sleep.concept_id,
        "an equal gloss of another word is another Concept: {berths:#?}"
    );
    assert_eq!(forms_in(base_sleep, "ru"), BTreeSet::from(["койка"]));
    assert_eq!(
        forms_in(base_sleep, "sr-Latn"),
        BTreeSet::from(["kabina", "ležaj"])
    );
    assert_eq!(forms_in(own_sleep, "ru"), BTreeSet::new());
    assert_eq!(forms_in(own_sleep, "sr-Latn"), BTreeSet::from(["ležaj"]));
    ensure!(
        own_verb.translations.is_empty(),
        "the own verb has no translation: {berths:#?}"
    );
    assert_eq!(own_verb.category, Some(LexicalCategory::Verb));
    assert_eq!(base_sleep.category, Some(LexicalCategory::Noun));

    // `leaves`: with `ru` the first base word `leaf` has only Serbian and gives the
    // earlier result; the second base word `leave` answers in Russian, and the earlier
    // result follows it. With `sr-Latn` the first base word `leaf` answers in Serbian
    // and is joined with the own meaning; `leave` is not asked (FR-007).
    let leaves_ru = look("linked", "ru", "leaves".to_owned()).await?;
    assert_eq!(
        listed(&leaves_ru),
        [
            ("leave", "Permission to be absent."),
            ("leaf", "The green part of a plant."),
            ("leaves", "Tea leaves, in slang."),
        ],
        "{leaves_ru:#?}"
    );
    let leaves_sr = look("linked", "sr-Latn", "leaves".to_owned()).await?;
    assert_eq!(
        listed(&leaves_sr),
        [
            ("leaf", "The green part of a plant."),
            ("leaves", "Tea leaves, in slang."),
        ],
        "{leaves_sr:#?}"
    );

    // `fone`: three of its four full words are tried. `phone` has no translation,
    // `fon` only Serbian and gives the earlier result, `foan` answers in Russian; the
    // fourth, `fohn`, is not asked although it has Russian (FR-007). With `sr-Latn`
    // `fon` answers in Serbian and is joined with the own meaning.
    let fone_ru = look("linked", "ru", "fone".to_owned()).await?;
    assert_eq!(
        listed(&fone_ru),
        [
            ("foan", "A foe, in dialect."),
            ("fon", "An old fool."),
            ("fone", "A cheap mobile, in slang."),
        ],
        "{fone_ru:#?}"
    );
    let fone_sr = look("linked", "sr-Latn", "fone".to_owned()).await?;
    assert_eq!(
        listed(&fone_sr),
        [
            ("fon", "An old fool."),
            ("fone", "A cheap mobile, in slang.")
        ],
        "{fone_sr:#?}"
    );
    Ok(())
}

/// The Wiktionary source that records the key of every word it is asked for.
struct Recording {
    source: WiktionarySource,
    asked: Mutex<Vec<String>>,
}

impl Recording {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("asked words").clone()
    }
}

#[async_trait]
impl KnowledgeSource for Recording {
    fn declaration(&self) -> &SourceDeclaration {
        self.source.declaration()
    }

    fn mapping_rule(&self) -> &str {
        self.source.mapping_rule()
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        self.asked
            .lock()
            .expect("asked words")
            .push(request.lookup_key.clone());
        self.source.lookup(request).await
    }

    async fn form_links(
        &self,
        language: &LanguageTag,
        key: &str,
    ) -> Result<Vec<FormLink>, SourceError> {
        self.source.form_links(language, key).await
    }
}

/// Digest of every row of each table that lookups write: L1, L2 and provenance.
const ROW_DIGESTS_SQL: &str = "\
SELECT 'lookup_records', pg_catalog.md5(coalesce(pg_catalog.string_agg(r, '|' ORDER BY r), ''))
  FROM (SELECT to_jsonb(t)::text AS r FROM knowledge.lookup_records AS t) AS rows
UNION ALL
SELECT 'lexemes', pg_catalog.md5(coalesce(pg_catalog.string_agg(r, '|' ORDER BY r), ''))
  FROM (SELECT to_jsonb(t)::text AS r FROM knowledge.lexemes AS t) AS rows
UNION ALL
SELECT 'concepts', pg_catalog.md5(coalesce(pg_catalog.string_agg(r, '|' ORDER BY r), ''))
  FROM (SELECT to_jsonb(t)::text AS r FROM knowledge.concepts AS t) AS rows
UNION ALL
SELECT 'senses', pg_catalog.md5(coalesce(pg_catalog.string_agg(r, '|' ORDER BY r), ''))
  FROM (SELECT to_jsonb(t)::text AS r FROM knowledge.senses AS t) AS rows
UNION ALL
SELECT 'provenance', pg_catalog.md5(coalesce(pg_catalog.string_agg(r, '|' ORDER BY r), ''))
  FROM (SELECT to_jsonb(t)::text AS r FROM knowledge.provenance_entries AS t) AS rows";

async fn row_digests(admin: &PgPool) -> Result<Vec<(String, String)>> {
    sqlx::query_as(ROW_DIGESTS_SQL)
        .fetch_all(admin)
        .await
        .context("row digests")
}

/// Feature 028 FR-008 and DM-001 on the fixture words, for native `ru` with `sr-Latn`
/// and native `sr-Latn` with `ru`.
#[tokio::test]
async fn repeated_lookups_leave_stored_rows_unchanged() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_own_senses_rows")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture(&db).await?;
    let admin = db.connect_pool().await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let recording = Arc::new(Recording {
        source: dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?,
        asked: Mutex::new(Vec::new()),
    });
    let source: Arc<dyn KnowledgeSource> = recording.clone();
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let look_up_all = || async {
        let mut results = Vec::new();
        for (native, other) in SETS {
            for word in WORDS {
                let request = LookupRequest {
                    language: lang("en"),
                    form: word.form.to_owned(),
                    native_language: lang(native),
                    requested_languages: vec![lang(native), lang(other)],
                };
                let result = lookup(&store, &quota, &registry, &request)
                    .await
                    .map_err(|e| anyhow::anyhow!("lookup {} with {native}: {e:?}", word.form))?;
                results.push(result);
            }
        }
        anyhow::Ok(results)
    };

    // The first lookups store one L1 record per call of the source, and L2 rows only
    // of the words it was asked for; joining stores nothing (FR-008).
    let first = look_up_all().await?;
    let asked = recording.asked();
    let words: BTreeSet<&str> = asked.iter().map(String::as_str).collect();
    let typed: BTreeSet<&str> = WORDS.iter().map(|word| word.form).collect();
    ensure!(
        typed.is_subset(&words) && words.len() > typed.len(),
        "the source is asked for the typed and the linked words: {asked:?}"
    );
    let records: Vec<String> =
        sqlx::query_scalar("SELECT lookup_key FROM knowledge.lookup_records ORDER BY lookup_key")
            .fetch_all(&admin)
            .await?;
    let mut expected_records = asked.clone();
    expected_records.sort();
    assert_eq!(records, expected_records, "one L1 record per call");
    let stored: BTreeSet<String> = sqlx::query_scalar("SELECT concept_key FROM knowledge.concepts")
        .fetch_all(&admin)
        .await?
        .into_iter()
        .collect();
    let of_words: BTreeSet<String> = sqlx::query_scalar(
        "SELECT DISTINCT concept_key FROM knowledge.l0_entry_senses
          WHERE lang = 'en' AND lookup_key = ANY($1::text[]) AND concept_key IS NOT NULL",
    )
    .bind(&asked)
    .fetch_all(&admin)
    .await?
    .into_iter()
    .collect();
    assert_eq!(stored, of_words, "concepts of exactly the words asked for");
    let english: BTreeSet<String> = sqlx::query_scalar(
        "SELECT DISTINCT pg_catalog.lower(normalized_form) FROM knowledge.lexemes
          WHERE lang = 'en'",
    )
    .fetch_all(&admin)
    .await?
    .into_iter()
    .collect();
    ensure!(
        english.iter().all(|form| words.contains(form.as_str())),
        "English lexemes only of the words asked for: {english:?} {asked:?}"
    );

    // Repeated lookups ask no source, leave every stored row unchanged and give equal
    // results (DM-001). A first-round result is not compared: a later first lookup of
    // another word or language refreshes `retrieved_at` of shared provenance.
    ensure!(
        first.len() == 2 * WORDS.len(),
        "every first lookup has a result"
    );
    let before = row_digests(&admin).await?;
    let mut previous: Option<Vec<LookupResult>> = None;
    for _ in 0..2 {
        let again = look_up_all().await?;
        if let Some(previous) = &previous {
            ensure!(again == *previous, "a repeated lookup gives another result");
        }
        assert_eq!(
            recording.asked(),
            asked,
            "a repeated lookup asks the source"
        );
        assert_eq!(row_digests(&admin).await?, before, "stored rows changed");
        previous = Some(again);
    }

    admin.close().await;
    db.cleanup().await
}
