//! Feature 028 repeatable lookup comparison (T014, FR-010).
//!
//! The ignored test `lookup_words_from_environment` runs the real lookup
//! ([`KnowledgeLookupRuntime`], as the vocabulary routes do) over a word list and writes
//! one JSON line per word and native language, in list order and then in the order of
//! the native languages. Each line holds the outcome, the lookup time in microseconds
//! and the meanings with their logical identity (data-model.md, Logical identity for
//! comparisons): typed word, lexical category and English gloss; per translation its
//! language and display form. Each meaning and translation also holds its identifiers
//! and its number of provenance records, which are compared inside one database.
//!
//! Environment of the ignored test:
//!
//! - `LEWO_COMPARE_DATABASE_URL`: database address of the runtime `lewo_knowledge` role;
//! - `LEWO_COMPARE_WORDS`: path of the English word list, one word per line;
//! - `LEWO_COMPARE_NATIVE`: native languages, separated by commas;
//! - `LEWO_COMPARE_REQUESTED` (optional): other requested languages, separated by
//!   commas; without it only the native language is requested;
//! - `LEWO_COMPARE_OUTPUT`: path of the file to write;
//! - `LEWO_KNOWLEDGE_SOURCES` (optional): the enabled sources, as in the runtime.
//!
//! Run it with
//! `cargo test -p lewo_tests --test knowledge_lookup_compare -- --ignored`.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, SenseView};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::interface::KnowledgeLookupRuntime;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Language of the typed words.
const TYPED_LANGUAGE: &str = "en";

/// One line of the file: the lookup of one word for one native language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WordLookup {
    word: String,
    native: String,
    requested: Vec<String>,
    /// `found`, `partial`, `not_found`, `source_unavailable` or `error <reason>`.
    outcome: String,
    /// Time of the lookup call.
    micros: u64,
    meanings: Vec<MeaningLine>,
}

/// One meaning of a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeaningLine {
    /// Display form of the typed language's sense.
    word: String,
    category: Option<String>,
    gloss: String,
    concept_id: String,
    sense_id: String,
    /// Number of provenance records of the typed language's sense.
    provenance: usize,
    translations: Vec<TranslationLine>,
}

/// One translation of a meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TranslationLine {
    language: String,
    form: String,
    sense_id: String,
    provenance: usize,
}

struct AnyLanguage;

impl LanguageCatalogue for AnyLanguage {
    fn contains(&self, _tag: &str) -> bool {
        true
    }
}

fn lang(tag: &str) -> Result<LanguageTag> {
    LanguageTag::parse(tag, &AnyLanguage).map_err(|e| anyhow::anyhow!("language {tag}: {e:?}"))
}

/// Canonical text form of a UUID.
fn uuid(bytes: &[u8; 16]) -> String {
    let hex = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn translation(view: &SenseView) -> TranslationLine {
    TranslationLine {
        language: view.language.as_str().to_owned(),
        form: view.display_form.clone(),
        sense_id: uuid(view.sense_id.as_bytes()),
        provenance: view.provenance.len(),
    }
}

fn meanings(result: &LookupResult) -> Vec<MeaningLine> {
    result
        .meanings
        .iter()
        .map(|meaning| MeaningLine {
            word: meaning.typed.display_form.clone(),
            category: meaning.category.map(|c| c.as_str().to_owned()),
            gloss: meaning.gloss_en.as_str().to_owned(),
            concept_id: uuid(meaning.concept_id.as_bytes()),
            sense_id: uuid(meaning.typed.sense_id.as_bytes()),
            provenance: meaning.typed.provenance.len(),
            translations: meaning
                .translations
                .values()
                .flatten()
                .map(translation)
                .collect(),
        })
        .collect()
}

/// Looks up every word for every native language and writes one line each.
async fn write_lookups(
    runtime: &KnowledgeLookupRuntime,
    words: &[String],
    natives: &[String],
    others: &[String],
    out: &mut impl Write,
) -> Result<()> {
    for word in words {
        for native in natives {
            let mut requested = vec![native.clone()];
            requested.extend(others.iter().filter(|o| *o != native).cloned());
            let request = LookupRequest {
                language: lang(TYPED_LANGUAGE)?,
                form: word.clone(),
                native_language: lang(native)?,
                requested_languages: requested.iter().map(|t| lang(t)).collect::<Result<_>>()?,
            };
            let started = Instant::now();
            let answer = runtime.lookup(&request).await;
            let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            let (outcome, meanings) = match &answer {
                Ok(result) => (result.outcome.as_str().to_owned(), meanings(result)),
                Err(error) => (format!("error {error:?}"), Vec::new()),
            };
            let line = WordLookup {
                word: word.clone(),
                native: native.clone(),
                requested,
                outcome,
                micros,
                meanings,
            };
            serde_json::to_writer(&mut *out, &line).context("write line")?;
            out.write_all(b"\n").context("write line end")?;
        }
    }
    out.flush().context("flush output")?;
    Ok(())
}

/// Parses a written file; every line must be one [`WordLookup`].
fn read_lookups(text: &str) -> Result<Vec<WordLookup>> {
    text.lines()
        .enumerate()
        .map(|(index, line)| {
            serde_json::from_str(line).with_context(|| format!("line {}: {line}", index + 1))
        })
        .collect()
}

fn list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn required_env(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("environment variable {name}"))
}

#[tokio::test]
#[ignore = "runs on a real dictionary database named by LEWO_COMPARE_DATABASE_URL"]
async fn lookup_words_from_environment() -> Result<()> {
    let url = required_env("LEWO_COMPARE_DATABASE_URL")?;
    let words_path = required_env("LEWO_COMPARE_WORDS")?;
    let natives = list(&required_env("LEWO_COMPARE_NATIVE")?);
    let others = list(&std::env::var("LEWO_COMPARE_REQUESTED").unwrap_or_default());
    let output = required_env("LEWO_COMPARE_OUTPUT")?;
    ensure!(!natives.is_empty(), "LEWO_COMPARE_NATIVE names no language");

    let words: Vec<String> = fs::read_to_string(&words_path)
        .with_context(|| format!("read word list {words_path}"))?
        .lines()
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .context("connect to LEWO_COMPARE_DATABASE_URL")?;
    let sources = std::env::var("LEWO_KNOWLEDGE_SOURCES").ok();
    let runtime = KnowledgeLookupRuntime::new(pool, sources.as_deref())
        .map_err(|e| anyhow::anyhow!("lookup runtime: {e:?}"))?;
    let file = fs::File::create(&output).with_context(|| format!("create {output}"))?;
    write_lookups(
        &runtime,
        &words,
        &natives,
        &others,
        &mut BufWriter::new(file),
    )
    .await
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

/// Imports and activates the own-senses fixture under the operator import role.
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

/// The file without the times, which differ between runs.
fn without_times(mut lines: Vec<WordLookup>) -> Vec<WordLookup> {
    for line in &mut lines {
        line.micros = 0;
    }
    lines
}

#[tokio::test]
async fn fixture_file_has_one_line_per_word_and_native_language_and_repeats() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_compare")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture(&db).await?;
    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let runtime =
        KnowledgeLookupRuntime::new(pool, None).map_err(|e| anyhow::anyhow!("runtime: {e:?}"))?;

    let words: Vec<String> = ["colours", "neighboring", "organised", "tab\tform"]
        .map(str::to_owned)
        .to_vec();
    let natives = list("ru, he");
    let others = list("fr");
    let mut runs = Vec::new();
    for _ in 0..2 {
        let mut out = Vec::new();
        write_lookups(&runtime, &words, &natives, &others, &mut out).await?;
        runs.push(String::from_utf8(out)?);
    }

    let first = read_lookups(&runs[0])?;
    let keys: Vec<(&str, &str)> = first
        .iter()
        .map(|l| (l.word.as_str(), l.native.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = words
        .iter()
        .flat_map(|w| natives.iter().map(move |n| (w.as_str(), n.as_str())))
        .collect();
    ensure!(
        keys == expected,
        "one line per word and native language: {keys:?}"
    );
    for (line, text) in first.iter().zip(runs[0].lines()) {
        ensure!(
            serde_json::to_string(line)? == text,
            "a line is written in its canonical form: {text}"
        );
        ensure!(
            line.requested == [line.native.as_str(), "fr"],
            "requested languages: {text}"
        );
        if line.word == "tab\tform" {
            ensure!(
                line.outcome.starts_with("error ") && line.meanings.is_empty(),
                "a refused form is written as an error: {text}"
            );
            continue;
        }
        ensure!(
            ["found", "partial"].contains(&line.outcome.as_str()) && !line.meanings.is_empty(),
            "a result with meanings: {text}"
        );
        for meaning in &line.meanings {
            ensure!(
                meaning.concept_id.len() == 36
                    && meaning.sense_id.len() == 36
                    && meaning.provenance > 0,
                "identifiers and provenance of a meaning: {text}"
            );
            for t in &meaning.translations {
                ensure!(
                    [line.native.as_str(), "fr"].contains(&t.language.as_str())
                        && t.sense_id.len() == 36
                        && t.provenance > 0,
                    "a translation of a requested language: {text}"
                );
            }
        }
    }

    // `neighboring` holds its own meaning with its French translations.
    let neighboring = first
        .iter()
        .find(|l| l.word == "neighboring" && l.native == "ru")
        .context("neighboring with ru")?;
    let own = neighboring
        .meanings
        .iter()
        .find(|m| m.gloss == "Situated or living nearby or adjacent to")
        .context("own meaning of neighboring")?;
    let french: BTreeSet<&str> = own
        .translations
        .iter()
        .filter(|t| t.language == "fr")
        .map(|t| t.form.as_str())
        .collect();
    ensure!(
        own.word == "neighboring"
            && own.category.as_deref() == Some("adjective")
            && french == BTreeSet::from(["adjacent", "voisin", "avoisinant"]),
        "logical identity of an own meaning: {own:?}"
    );

    // Two runs give equal content; only the times may differ.
    ensure!(
        without_times(first) == without_times(read_lookups(&runs[1])?),
        "two runs give equal content:\n{}\n{}",
        runs[0],
        runs[1]
    );
    Ok(())
}
