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
//! For native language `ru` with `fr` and `he` with `fr` every result holds every own
//! meaning of the typed form with its French translations. A result of a successful
//! fallback holds no structural note of the typed form (FR-003); every other result
//! keeps the notes. `neighboring` has its own Russian translation and needs no
//! fallback (AC-US1-004).

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, Meaning, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::provenance::SourceId;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// What the fixture holds for one typed word.
struct Word {
    form: &'static str,
    /// Own meanings: English gloss and French translations.
    own: &'static [(&'static str, &'static [&'static str])],
    /// Structural notes of the typed form.
    notes: &'static [&'static str],
    /// Whether a fallback succeeds; the same for both language sets.
    fallback: bool,
}

const NEIGHBORING_TRANSLATED: &str = "Situated or living nearby or adjacent to";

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
            ("British standard spelling of colored.", &[]),
            (
                "Alternative letter-case form of coloured (\u{201c}nonwhite, or mixed-race\u{201d}).",
                &[],
            ),
            (
                "Alternative letter-case form of coloured (\u{201c}nonwhite or mixed-race person; Black\u{201d}).",
                &[],
            ),
        ],
        notes: &[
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
                &["adjacent", "voisin", "avoisinant"],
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
        matches!(tag, "en" | "ru" | "fr" | "he")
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

fn french(meaning: &Meaning) -> BTreeSet<&str> {
    meaning
        .translations
        .get(&lang("fr"))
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

    // Every own meaning, once, with its French translations (FR-001).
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
            french(found[0]) == expected,
            "French translations of {gloss:?}: {}",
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
        Arc::new(WiktionarySource::new(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;

    for native in ["ru", "he"] {
        for word in WORDS {
            let request = LookupRequest {
                language: lang("en"),
                form: word.form.to_owned(),
                native_language: lang(native),
                requested_languages: vec![lang(native), lang("fr")],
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
