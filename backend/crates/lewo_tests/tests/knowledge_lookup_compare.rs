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
//! Each line also holds the links of the typed form and of its base words (027
//! FR-008), as `form_links` of the unmodified [`WiktionarySource`] returns them: per
//! link its owner word, kind, word and gloss.
//!
//! Lookup stores L1 and L2 rows, so the measured pass is preceded by a warm-up (027
//! FR-008): every word of the warm-up list is asked once, in byte order and one at a
//! time, for all languages of the run, through a wrapper that passes `lookup` through
//! and names no base or full word. The writer fails when the measured pass changes the
//! row counts of L1, L2 or provenance.
//!
//! Environment of the ignored test:
//!
//! - `LEWO_COMPARE_DATABASE_URL`: database address of the runtime `lewo_knowledge` role;
//! - `LEWO_COMPARE_WORDS`: path of the English word list, one word per line;
//! - `LEWO_COMPARE_NATIVE`: native languages, separated by commas;
//! - `LEWO_COMPARE_REQUESTED` (optional): other requested languages, separated by
//!   commas; without it only the native language is requested;
//! - `LEWO_COMPARE_WARM_UP` (optional): path of the warm-up word list, which also
//!   holds the base and full words the run reaches; without it the run's words are
//!   warmed;
//! - `LEWO_COMPARE_OUTPUT`: path of the file to write;
//! - `LEWO_KNOWLEDGE_SOURCES` (optional): the enabled sources, as in the runtime.
//!
//! Run it with
//! `cargo test -p lewo_tests --test knowledge_lookup_compare -- --ignored --exact
//! lookup_words_from_environment`.
//!
//! The ignored test `word_lists_from_environment` writes the two word lists of a run
//! (027 FR-008) from the active dictionary version of one database, each word as its
//! English match key:
//!
//! - the queue list: the first N positioned queue words, one `position<TAB>word` line
//!   each in queue order;
//! - the area list: the area of influence of 027 plan.md (research R12), namely the
//!   words with a link of rule `spelling-alt-of/1` or `spelling-gloss/1` and the forms
//!   whose base word has one, as `area<TAB>word` lines, followed by the base and full
//!   words their lookups reach that are needed for the warm-up only, as
//!   `warm-up<TAB>word` lines; each part in byte order.
//!
//! Its environment: `LEWO_COMPARE_LISTS_DATABASE_URL`, the database address of a role
//! that reads the queue (the import role `lewo_knowledge_import`);
//! `LEWO_COMPARE_QUEUE_LENGTH`, the number N; `LEWO_COMPARE_QUEUE_OUTPUT` and
//! `LEWO_COMPARE_AREA_OUTPUT`, the paths of the two lists. Run it with
//! `cargo test -p lewo_tests --test knowledge_lookup_compare -- --ignored --exact
//! word_lists_from_environment`.
//!
//! [`compare_lookups`] compares two such files (T015, AC-US3-001) by sets of logical
//! identities, line by line: added and removed meanings and translations, changed
//! identifiers, lost coverage and a changed first meaning. Meanings of one line with
//! equal logical identity are taken together, so that none hides another (027 FR-008).
//! Removed meanings are listed apart as structural notes, own meanings of the typed form
//! and resolved meanings of other words. A removed meaning is a structural note only
//! when a link of the old or new line whose owner is the meaning's word makes it one
//! under the note rule. A changed first meaning is a loss only when the native language
//! of the line had a translation in the old line; otherwise it is listed apart. Files of
//! two databases are compared with [`Identifiers::Ignore`], which ignores identifiers and
//! provenance counts.
//!
//! [`summarize`] reports a file's result sizes (mean, p95, lines above 20 and above 40
//! meanings; SC-006) and the p50 and p95 of its lookup times (SC-005). Percentiles use
//! the nearest rank. The ignored test `compare` reads the old file from
//! `LEWO_COMPARE_OLD` and the new one from `LEWO_COMPARE_NEW`, prints both summaries,
//! the p95 time change and every difference, and fails when the new file loses
//! anything besides structural notes. `LEWO_COMPARE_IDENTIFIERS` (optional) is
//! `compare`, the default, for two files of one database, or `ignore` for files of two
//! databases. `LEWO_COMPARE_QUEUE` (optional) is the path of the queue list of
//! `word_lists_from_environment`; with it, `compare` also prints [`coverage_summary`]
//! (027 AC-US2-001): for the first 1,000, 3,000 and 10,000 positions and each native
//! language, the coverage of the native language before and after, the difference, the
//! newly resolved words (native language covered now and not before), the added
//! translations into the native language and the lines with a loss. Run it with
//! `cargo test -p lewo_tests --test knowledge_lookup_compare -- --ignored --exact
//! compare --nocapture`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::form_note::is_structural_note;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{self, LookupError, LookupRequest, LookupResult, SenseView};
use knowledge::application::ports::{
    FormLink, FormLinkKind, KnowledgeSource, SourceAnswer, SourceDeclaration, SourceError,
    SourceRequest,
};
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::normalization::normalize;
use knowledge::domain::sense::Gloss;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktextract::spelling::{SPELLING_ALT_OF_RULE, SPELLING_GLOSS_RULE};
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::KnowledgeLookupRuntime;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Language of the typed words.
const TYPED_LANGUAGE: &str = "en";

/// Base words whose links are written, as many as lookup tries.
const MAX_BASE_WORDS: usize = 3;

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
    /// Links of the typed form, then those of each of its base words.
    links: Vec<LinkLine>,
}

/// Kind of a form link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LinkKind {
    Inflection,
    Alternative,
}

/// One form link of the typed form or of one of its base words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkLine {
    /// The typed word or the base word whose sense links.
    owner: String,
    kind: LinkKind,
    /// The base word or full word named by the link.
    word: String,
    /// English gloss of the linking sense.
    gloss: String,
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

fn link_line(owner: &str, link: &FormLink) -> LinkLine {
    LinkLine {
        owner: owner.to_owned(),
        kind: match link.kind {
            FormLinkKind::Inflection => LinkKind::Inflection,
            FormLinkKind::Alternative => LinkKind::Alternative,
        },
        word: link.word.clone(),
        gloss: link.gloss.as_str().to_owned(),
    }
}

/// Links of one form as `source` returns them; a form that cannot be normalized has
/// none, as its lookup is refused.
async fn links_of_form(source: &dyn KnowledgeSource, form: &str) -> Result<Vec<FormLink>> {
    let Ok(normalized) = normalize(TYPED_LANGUAGE, form) else {
        return Ok(Vec::new());
    };
    source
        .form_links(&lang(TYPED_LANGUAGE)?, normalized.key())
        .await
        .map_err(|e| anyhow::anyhow!("form links of {form}: {e}"))
}

/// Links of the typed `word`, then those of its first base words in link order.
async fn links_of(source: &dyn KnowledgeSource, word: &str) -> Result<Vec<LinkLine>> {
    let typed = links_of_form(source, word).await?;
    let mut bases: Vec<&str> = Vec::new();
    for link in typed.iter().filter(|l| l.kind == FormLinkKind::Inflection) {
        if !bases.contains(&link.word.as_str()) {
            bases.push(&link.word);
        }
    }
    bases.truncate(MAX_BASE_WORDS);
    let mut lines: Vec<LinkLine> = typed.iter().map(|l| link_line(word, l)).collect();
    for base in bases {
        let links = links_of_form(source, base).await?;
        lines.extend(links.iter().map(|l| link_line(base, l)));
    }
    Ok(lines)
}

/// Source of the warm-up: passes `lookup` through and names no base or full word, so
/// that each warmed word is asked only for itself (027 plan.md, research R11).
struct WithoutLinks(Arc<dyn KnowledgeSource>);

#[async_trait]
impl KnowledgeSource for WithoutLinks {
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

/// Asks every word once, in byte order and one at a time, for the native and other
/// languages of the run together, through [`WithoutLinks`] in place of `source`.
/// `sources` is the `LEWO_KNOWLEDGE_SOURCES` value. A refused form stores nothing.
async fn warm_up(
    pool: &PgPool,
    source: Arc<dyn KnowledgeSource>,
    sources: Option<&str>,
    words: &[String],
    natives: &[String],
    others: &[String],
) -> Result<()> {
    let native = natives
        .first()
        .context("the run names no native language")?;
    let wrapper: Arc<dyn KnowledgeSource> = Arc::new(WithoutLinks(source));
    let registry = SourceRegistry::from_config(sources, &[wrapper])
        .map_err(|e| anyhow::anyhow!("warm-up registry: {e:?}"))?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let mut requested: Vec<LanguageTag> = Vec::new();
    for tag in natives.iter().chain(others) {
        let tag = lang(tag)?;
        if !requested.contains(&tag) {
            requested.push(tag);
        }
    }
    let mut ordered: Vec<&String> = words.iter().collect();
    ordered.sort();
    ordered.dedup();
    for word in ordered {
        let request = LookupRequest {
            language: lang(TYPED_LANGUAGE)?,
            form: word.clone(),
            native_language: lang(native)?,
            requested_languages: requested.clone(),
        };
        match lookup::lookup(&store, &quota, &registry, &request).await {
            Ok(_) | Err(LookupError::InvalidForm(_)) => {}
            Err(error) => anyhow::bail!("warm-up of {word}: {error:?}"),
        }
    }
    Ok(())
}

/// Row counts of L1 (lookup records), L2 (lexemes, concepts, senses) and provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowCounts {
    lookup_records: i64,
    lexemes: i64,
    concepts: i64,
    senses: i64,
    provenance: i64,
}

async fn row_counts(pool: &PgPool) -> Result<RowCounts> {
    let (lookup_records, lexemes, concepts, senses, provenance) =
        sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM knowledge.lookup_records), \
             (SELECT count(*) FROM knowledge.lexemes), \
             (SELECT count(*) FROM knowledge.concepts), \
             (SELECT count(*) FROM knowledge.senses), \
             (SELECT count(*) FROM knowledge.provenance_entries)",
        )
        .fetch_one(pool)
        .await
        .context("count rows of L1, L2 and provenance")?;
    Ok(RowCounts {
        lookup_records,
        lexemes,
        concepts,
        senses,
        provenance,
    })
}

/// Looks up every word for every native language and writes one line each, with the
/// links that `source` names for the word. Fails when this measured pass changes the
/// row counts of L1, L2 or provenance in `pool`, which a [`warm_up`] prevents.
async fn write_lookups(
    runtime: &KnowledgeLookupRuntime,
    source: &dyn KnowledgeSource,
    pool: &PgPool,
    words: &[String],
    natives: &[String],
    others: &[String],
    out: &mut impl Write,
) -> Result<()> {
    let before = row_counts(pool).await?;
    for word in words {
        let links = links_of(source, word).await?;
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
                links: links.clone(),
            };
            serde_json::to_writer(&mut *out, &line).context("write line")?;
            out.write_all(b"\n").context("write line end")?;
        }
    }
    out.flush().context("flush output")?;
    let after = row_counts(pool).await?;
    ensure!(
        before == after,
        "the measured pass changed the row counts of L1, L2 or provenance; warm up first: \
         before {before:?}, after {after:?}"
    );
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

/// Identity of a line: typed word, native language and requested languages.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LineKey {
    word: String,
    native: String,
    requested: Vec<String>,
}

/// Logical identity of a meaning: typed word (display form), category and gloss.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MeaningKey {
    word: String,
    category: Option<String>,
    gloss: String,
}

/// Logical identity of a translation: its meaning, language and display form.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TranslationKey {
    meaning: MeaningKey,
    language: String,
    form: String,
}

/// A meaning or translation present in both files whose identifiers or number of
/// provenance records differ.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Changed {
    Meaning(MeaningKey),
    Translation(TranslationKey),
}

/// Differences of a new file against an old one, each list in line order.
#[derive(Debug, Default, PartialEq, Eq)]
struct Comparison {
    added_meanings: Vec<(LineKey, MeaningKey)>,
    /// Removed structural notes of the typed form or of a base word, as the links of
    /// the line decide; the only allowed removal (SC-002).
    removed_notes: Vec<(LineKey, MeaningKey)>,
    /// Removed own meanings of the typed form.
    removed_own: Vec<(LineKey, MeaningKey)>,
    /// Removed meanings of another word that the lookup resolved to.
    removed_resolved: Vec<(LineKey, MeaningKey)>,
    /// Added translations, including those of an added meaning.
    added_translations: Vec<(LineKey, TranslationKey)>,
    /// Removed translations, including those of a removed meaning.
    removed_translations: Vec<(LineKey, TranslationKey)>,
    changed_identifiers: Vec<(LineKey, Changed)>,
    /// Languages that had a translation in the old line and have none in the new one.
    lost_coverage: Vec<(LineKey, String)>,
    /// Lines whose first meaning was another one before and whose native language had
    /// a translation in the old line.
    changed_first: Vec<LineKey>,
    /// Lines whose first meaning was another one before and whose native language had
    /// no translation in the old line; no loss.
    changed_first_uncovered: Vec<LineKey>,
}

/// Whether a comparison reports changed identifiers and provenance counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identifiers {
    /// Two files of one database: identifiers and provenance counts must stay.
    Compare,
    /// Files of two databases, whose identifiers differ: both are ignored.
    Ignore,
}

impl Identifiers {
    /// The setting named by `LEWO_COMPARE_IDENTIFIERS`; `compare` when it is unset.
    fn from_env() -> Result<Self> {
        match std::env::var("LEWO_COMPARE_IDENTIFIERS").as_deref() {
            Err(std::env::VarError::NotPresent) | Ok("compare") => Ok(Self::Compare),
            Ok("ignore") => Ok(Self::Ignore),
            other => anyhow::bail!("LEWO_COMPARE_IDENTIFIERS is compare or ignore: {other:?}"),
        }
    }
}

impl Comparison {
    /// Whether anything other than gains and removed structural notes differs.
    fn has_loss(&self) -> bool {
        !(self.removed_own.is_empty()
            && self.removed_resolved.is_empty()
            && self.removed_translations.is_empty()
            && self.changed_identifiers.is_empty()
            && self.lost_coverage.is_empty()
            && self.changed_first.is_empty())
    }
}

fn line_key(line: &WordLookup) -> LineKey {
    LineKey {
        word: line.word.clone(),
        native: line.native.clone(),
        requested: line.requested.clone(),
    }
}

fn meaning_key(meaning: &MeaningLine) -> MeaningKey {
    MeaningKey {
        word: meaning.word.clone(),
        category: meaning.category.clone(),
        gloss: meaning.gloss.clone(),
    }
}

/// Translations by language and display form, each with the sense identifiers and
/// provenance counts of its occurrences.
type Translations<'a> = BTreeMap<(&'a str, &'a str), BTreeSet<(&'a str, usize)>>;

/// The meanings of one line with one logical identity, taken together.
#[derive(Default)]
struct Merged<'a> {
    /// Concept and sense identifiers and provenance count of each meaning.
    ids: BTreeSet<(&'a str, &'a str, usize)>,
    /// Translations of all the meanings.
    translations: Translations<'a>,
}

/// Meanings by logical identity; meanings of equal identity are taken together.
fn by_identity(meanings: &[MeaningLine]) -> BTreeMap<MeaningKey, Merged<'_>> {
    let mut map: BTreeMap<MeaningKey, Merged<'_>> = BTreeMap::new();
    for meaning in meanings {
        let merged = map.entry(meaning_key(meaning)).or_default();
        merged.ids.insert((
            meaning.concept_id.as_str(),
            meaning.sense_id.as_str(),
            meaning.provenance,
        ));
        for t in &meaning.translations {
            merged
                .translations
                .entry((t.language.as_str(), t.form.as_str()))
                .or_default()
                .insert((t.sense_id.as_str(), t.provenance));
        }
    }
    map
}

/// Languages with at least one translation.
fn coverage(meanings: &[MeaningLine]) -> BTreeSet<&str> {
    meanings
        .iter()
        .flat_map(|m| &m.translations)
        .map(|t| t.language.as_str())
        .collect()
}

/// Whether a meaning belongs to the typed form; lookup matches forms without case.
fn is_typed_form(typed: &str, meaning: &MeaningKey) -> bool {
    meaning.word.to_lowercase() == typed.to_lowercase()
}

/// Whether a meaning, `translated` or not, is a structural note of the `links` whose
/// owner is its word; lookup matches forms without case. The note rule of `form_note`
/// decides.
fn is_note(meaning: &MeaningKey, translated: bool, links: &[&LinkLine]) -> bool {
    let Ok(gloss) = Gloss::parse(&meaning.gloss) else {
        return false;
    };
    let owned: Vec<FormLink> = links
        .iter()
        .filter(|link| link.owner.to_lowercase() == meaning.word.to_lowercase())
        .filter_map(|link| {
            Some(FormLink {
                kind: match link.kind {
                    LinkKind::Inflection => FormLinkKind::Inflection,
                    LinkKind::Alternative => FormLinkKind::Alternative,
                },
                word: link.word.clone(),
                gloss: Gloss::parse(&link.gloss).ok()?,
            })
        })
        .collect();
    is_structural_note(&gloss, translated, &owned)
}

/// The meanings and links of one line.
#[derive(Clone, Copy, Default)]
struct LineContent<'a> {
    meanings: &'a [MeaningLine],
    links: &'a [LinkLine],
}

/// Compares the meanings of one line; the links of the old and new line decide
/// structural notes.
fn compare_line(
    key: &LineKey,
    old: LineContent<'_>,
    new: LineContent<'_>,
    identifiers: Identifiers,
    out: &mut Comparison,
) {
    let links: Vec<&LinkLine> = old.links.iter().chain(new.links).collect();
    let (old, new) = (old.meanings, new.meanings);
    let old_by = by_identity(old);
    let new_by = by_identity(new);

    for meaning in new_by.keys().filter(|k| !old_by.contains_key(*k)) {
        out.added_meanings.push((key.clone(), meaning.clone()));
    }
    for (meaning_id, meaning) in old_by.iter().filter(|(k, _)| !new_by.contains_key(*k)) {
        let list = if is_note(meaning_id, !meaning.translations.is_empty(), &links) {
            &mut out.removed_notes
        } else if !is_typed_form(&key.word, meaning_id) {
            &mut out.removed_resolved
        } else {
            &mut out.removed_own
        };
        list.push((key.clone(), meaning_id.clone()));
    }
    let compare_ids = identifiers == Identifiers::Compare;
    let none = Translations::new();
    // Every meaning of either file; a meaning missing from one file has no translations.
    let meaning_ids: BTreeSet<&MeaningKey> = old_by.keys().chain(new_by.keys()).collect();
    for meaning_id in meaning_ids {
        let before = old_by.get(meaning_id);
        let after = new_by.get(meaning_id);
        if compare_ids
            && let (Some(before), Some(after)) = (before, after)
            && before.ids != after.ids
        {
            out.changed_identifiers
                .push((key.clone(), Changed::Meaning(meaning_id.clone())));
        }
        let old_t = before.map_or(&none, |m| &m.translations);
        let new_t = after.map_or(&none, |m| &m.translations);
        let translation = |(language, form): &(&str, &str)| TranslationKey {
            meaning: meaning_id.clone(),
            language: (*language).to_owned(),
            form: (*form).to_owned(),
        };
        for id in old_t.keys().filter(|id| !new_t.contains_key(*id)) {
            out.removed_translations
                .push((key.clone(), translation(id)));
        }
        for id in new_t.keys().filter(|id| !old_t.contains_key(*id)) {
            out.added_translations.push((key.clone(), translation(id)));
        }
        for (id, was) in old_t {
            if compare_ids
                && let Some(now) = new_t.get(id)
                && was != now
            {
                out.changed_identifiers
                    .push((key.clone(), Changed::Translation(translation(id))));
            }
        }
    }
    let covered_before = coverage(old);
    for language in covered_before.difference(&coverage(new)) {
        out.lost_coverage
            .push((key.clone(), (*language).to_owned()));
    }
    if let Some(first) = old.first()
        && new.first().map(meaning_key) != Some(meaning_key(first))
    {
        let list = if covered_before.contains(key.native.as_str()) {
            &mut out.changed_first
        } else {
            &mut out.changed_first_uncovered
        };
        list.push(key.clone());
    }
}

/// The lines of both files matched by [`LineKey`] in any order, in key order; a line
/// missing from one file counts as a line without meanings.
fn paired_lines<'a>(
    old: &'a [WordLookup],
    new: &'a [WordLookup],
) -> Vec<(LineKey, LineContent<'a>, LineContent<'a>)> {
    fn index(lines: &[WordLookup]) -> BTreeMap<LineKey, LineContent<'_>> {
        lines
            .iter()
            .map(|line| {
                let content = LineContent {
                    meanings: &line.meanings,
                    links: &line.links,
                };
                (line_key(line), content)
            })
            .collect()
    }
    let mut old = index(old);
    let mut new = index(new);
    let keys: BTreeSet<LineKey> = old.keys().chain(new.keys()).cloned().collect();
    keys.into_iter()
        .map(|key| {
            let before = old.remove(&key).unwrap_or_default();
            let after = new.remove(&key).unwrap_or_default();
            (key, before, after)
        })
        .collect()
}

/// Compares a new file with an old one. Lines are matched by [`LineKey`] in any order;
/// a line missing from one file counts as a line without meanings.
fn compare_lookups(old: &[WordLookup], new: &[WordLookup], identifiers: Identifiers) -> Comparison {
    let mut out = Comparison::default();
    for (key, before, after) in paired_lines(old, new) {
        compare_line(&key, before, after, identifiers, &mut out);
    }
    out
}

/// Queue positions up to which [`coverage_summary`] counts (AC-US2-001).
const POSITION_LIMITS: [u32; 3] = [1_000, 3_000, 10_000];

/// Reads the queue list of `word_lists_from_environment`, one `position<TAB>word` line
/// each, as the position of each word; a repeated word keeps its first position.
fn read_positions(text: &str) -> Result<BTreeMap<String, u32>> {
    let mut positions = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let (position, word) = line
            .split_once('\t')
            .with_context(|| format!("queue line {}: {line}", index + 1))?;
        let position: u32 = position
            .parse()
            .with_context(|| format!("queue line {}: position {position}", index + 1))?;
        positions.entry(word.to_owned()).or_insert(position);
    }
    Ok(positions)
}

/// Coverage of one native language among the queue words up to one position.
#[derive(Debug, Default, PartialEq, Eq)]
struct Coverage {
    /// Lines of the native language whose word is within the positions.
    words: usize,
    /// Lines whose native language had a translation in the old file.
    covered_before: usize,
    /// Lines whose native language has a translation in the new file.
    covered_after: usize,
    /// Lines whose native language had no translation before and has one now.
    newly_resolved: usize,
    /// Added translations into the native language.
    added_translations: usize,
    /// Lines that lose anything besides structural notes ([`Comparison::has_loss`]).
    regressions: usize,
}

impl Coverage {
    /// Covered lines after minus covered lines before.
    fn difference(&self) -> i64 {
        self.covered_after as i64 - self.covered_before as i64
    }
}

impl fmt::Display for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} words; covered {} -> {} ({:+}); newly resolved {}; added translations {}; \
             regressions {}",
            self.words,
            self.covered_before,
            self.covered_after,
            self.difference(),
            self.newly_resolved,
            self.added_translations,
            self.regressions,
        )
    }
}

/// Coverage for each position limit of [`POSITION_LIMITS`] and each native language;
/// lines whose word has no position in `positions` are left out.
fn coverage_summary(
    old: &[WordLookup],
    new: &[WordLookup],
    positions: &BTreeMap<String, u32>,
    identifiers: Identifiers,
) -> BTreeMap<(u32, String), Coverage> {
    let mut summary: BTreeMap<(u32, String), Coverage> = BTreeMap::new();
    for (key, before, after) in paired_lines(old, new) {
        let Some(&position) = positions.get(&key.word) else {
            continue;
        };
        let mut line = Comparison::default();
        compare_line(&key, before, after, identifiers, &mut line);
        let native = key.native.as_str();
        let was = coverage(before.meanings).contains(native);
        let is = coverage(after.meanings).contains(native);
        let added = line
            .added_translations
            .iter()
            .filter(|(_, t)| t.language == native)
            .count();
        for limit in POSITION_LIMITS.into_iter().filter(|&l| position <= l) {
            let entry = summary.entry((limit, key.native.clone())).or_default();
            entry.words += 1;
            entry.covered_before += usize::from(was);
            entry.covered_after += usize::from(is);
            entry.newly_resolved += usize::from(!was && is);
            entry.added_translations += added;
            entry.regressions += usize::from(line.has_loss());
        }
    }
    summary
}

/// Result sizes and lookup times of one file (SC-005, SC-006).
#[derive(Debug, PartialEq)]
struct Summary {
    lines: usize,
    /// Mean number of meanings per line.
    size_mean: f64,
    size_p95: u64,
    /// Lines with more than 20 meanings.
    above_20: usize,
    /// Lines with more than 40 meanings.
    above_40: usize,
    micros_p50: u64,
    micros_p95: u64,
}

/// Nearest-rank percentile of sorted values; 0 for no values.
fn percentile(sorted: &[u64], percent: usize) -> u64 {
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or(0)
}

fn summarize(lines: &[WordLookup]) -> Summary {
    let mut sizes: Vec<u64> = lines.iter().map(|l| l.meanings.len() as u64).collect();
    let mut micros: Vec<u64> = lines.iter().map(|l| l.micros).collect();
    sizes.sort_unstable();
    micros.sort_unstable();
    let total: u64 = sizes.iter().sum();
    Summary {
        lines: lines.len(),
        size_mean: if lines.is_empty() {
            0.0
        } else {
            total as f64 / lines.len() as f64
        },
        size_p95: percentile(&sizes, 95),
        above_20: sizes.iter().filter(|&&s| s > 20).count(),
        above_40: sizes.iter().filter(|&&s| s > 40).count(),
        micros_p50: percentile(&micros, 50),
        micros_p95: percentile(&micros, 95),
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let share = |count: usize| 100.0 * count as f64 / self.lines.max(1) as f64;
        write!(
            f,
            "{} lines; meanings mean {:.1}, p95 {}, above 20 {} ({:.1}%), above 40 {} \
             ({:.1}%); time p50 {} µs, p95 {} µs",
            self.lines,
            self.size_mean,
            self.size_p95,
            self.above_20,
            share(self.above_20),
            self.above_40,
            share(self.above_40),
            self.micros_p50,
            self.micros_p95,
        )
    }
}

fn print_list<T: fmt::Debug>(name: &str, items: &[T]) {
    println!("{name}: {}", items.len());
    for item in items {
        println!("  {item:?}");
    }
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

/// A word list, one word per line; blank lines are left out.
fn read_words(path: &str) -> Result<Vec<String>> {
    Ok(fs::read_to_string(path)
        .with_context(|| format!("read word list {path}"))?
        .lines()
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect())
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

    let words = read_words(&words_path)?;
    let warm_words = match std::env::var("LEWO_COMPARE_WARM_UP") {
        Ok(path) => read_words(&path)?,
        Err(_) => words.clone(),
    };
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .context("connect to LEWO_COMPARE_DATABASE_URL")?;
    let sources = std::env::var("LEWO_KNOWLEDGE_SOURCES").ok();
    let source = Arc::new(
        dictionary_source::source(pool.clone())
            .map_err(|e| anyhow::anyhow!("wiktionary source: {e:?}"))?,
    );
    let runtime = dictionary_source::lookup_runtime(pool.clone(), sources.as_deref())
        .map_err(|e| anyhow::anyhow!("lookup runtime: {e:?}"))?;
    warm_up(
        &pool,
        source.clone(),
        sources.as_deref(),
        &warm_words,
        &natives,
        &others,
    )
    .await?;
    let file = fs::File::create(&output).with_context(|| format!("create {output}"))?;
    write_lookups(
        &runtime,
        source.as_ref(),
        &pool,
        &words,
        &natives,
        &others,
        &mut BufWriter::new(file),
    )
    .await
}

/// Positioned queue units of the active dictionary version in queue order.
const QUEUE_SQL: &str = "\
SELECT u.position, u.lookup_key
FROM knowledge.queue_units AS u
JOIN knowledge.source_versions AS v ON v.source_version_id = u.source_version_id
WHERE v.source_id = $1 AND v.status = 'active' AND u.position IS NOT NULL
ORDER BY u.position
LIMIT $2";

/// English words of the active dictionary version with a link of one of the rules.
const LINKED_SQL: &str = "\
SELECT DISTINCT s.lookup_key
FROM knowledge.l0_entry_senses AS s
JOIN knowledge.source_versions AS v ON v.source_version_id = s.source_version_id
WHERE v.source_id = $1 AND v.status = 'active' AND s.lang = 'en'
  AND s.alternative_rule = ANY($2)";

/// English forms of the active dictionary version with their base words.
const BASE_WORDS_SQL: &str = "\
SELECT DISTINCT s.lookup_key, s.base_form
FROM knowledge.l0_entry_senses AS s
JOIN knowledge.source_versions AS v ON v.source_version_id = s.source_version_id
WHERE v.source_id = $1 AND v.status = 'active' AND s.lang = 'en'
  AND s.base_form IS NOT NULL";

/// The first `length` positioned queue words with their positions, in queue order.
async fn queue_words(pool: &PgPool, length: i64) -> Result<Vec<(i32, String)>> {
    sqlx::query_as(QUEUE_SQL)
        .bind(WIKTIONARY_SOURCE_ID)
        .bind(length)
        .fetch_all(pool)
        .await
        .context("read the queue")
}

/// English match key of a word; none for a word that lookup refuses.
fn match_key(word: &str) -> Option<String> {
    normalize(TYPED_LANGUAGE, word)
        .ok()
        .map(|form| form.key().to_owned())
}

/// The area of influence of 027 (plan.md, research R12) and the words its warm-up
/// needs besides, each as match keys in byte order.
#[derive(Debug, PartialEq, Eq)]
struct Area {
    /// Words with a link of rule 5 and forms whose base word has one.
    words: Vec<String>,
    /// Base and full words that lookups of `words` reach, not in `words`.
    warm_up: Vec<String>,
}

/// Reads the area of influence from the active version; `source` names the links that
/// lookups of the area reach, as in the measurement.
async fn area_of_influence(pool: &PgPool, source: &dyn KnowledgeSource) -> Result<Area> {
    let linked: BTreeSet<String> = sqlx::query_scalar(LINKED_SQL)
        .bind(WIKTIONARY_SOURCE_ID)
        .bind([SPELLING_ALT_OF_RULE, SPELLING_GLOSS_RULE])
        .fetch_all(pool)
        .await
        .context("read words with a new link")?
        .into_iter()
        .collect();
    let forms: Vec<(String, String)> = sqlx::query_as(BASE_WORDS_SQL)
        .bind(WIKTIONARY_SOURCE_ID)
        .fetch_all(pool)
        .await
        .context("read base words")?;
    let mut words = linked.clone();
    for (form, base) in forms {
        if match_key(&base).is_some_and(|key| linked.contains(&key)) {
            words.insert(form);
        }
    }
    let mut warm_up = BTreeSet::new();
    for word in &words {
        for link in links_of(source, word).await? {
            for reached in [&link.owner, &link.word] {
                if let Some(key) = match_key(reached)
                    && !words.contains(&key)
                {
                    warm_up.insert(key);
                }
            }
        }
    }
    Ok(Area {
        words: words.into_iter().collect(),
        warm_up: warm_up.into_iter().collect(),
    })
}

/// Writes the queue list, one `position<TAB>word` line each.
fn write_queue(queue: &[(i32, String)], out: &mut impl Write) -> Result<()> {
    for (position, word) in queue {
        writeln!(out, "{position}\t{word}").context("write queue line")?;
    }
    out.flush().context("flush queue list")
}

/// Writes the area list: `area<TAB>word` lines, then `warm-up<TAB>word` lines.
fn write_area(area: &Area, out: &mut impl Write) -> Result<()> {
    for word in &area.words {
        writeln!(out, "area\t{word}").context("write area line")?;
    }
    for word in &area.warm_up {
        writeln!(out, "warm-up\t{word}").context("write warm-up line")?;
    }
    out.flush().context("flush area list")
}

#[tokio::test]
#[ignore = "reads the queue and links of a real dictionary database named by \
            LEWO_COMPARE_LISTS_DATABASE_URL"]
async fn word_lists_from_environment() -> Result<()> {
    let url = required_env("LEWO_COMPARE_LISTS_DATABASE_URL")?;
    let length: i64 = required_env("LEWO_COMPARE_QUEUE_LENGTH")?
        .parse()
        .context("LEWO_COMPARE_QUEUE_LENGTH")?;
    let queue_output = required_env("LEWO_COMPARE_QUEUE_OUTPUT")?;
    let area_output = required_env("LEWO_COMPARE_AREA_OUTPUT")?;
    ensure!(length > 0, "LEWO_COMPARE_QUEUE_LENGTH must be positive");

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .context("connect to LEWO_COMPARE_LISTS_DATABASE_URL")?;
    let source = dictionary_source::source(pool.clone())
        .map_err(|e| anyhow::anyhow!("wiktionary source: {e:?}"))?;
    let queue = queue_words(&pool, length).await?;
    let area = area_of_influence(&pool, &source).await?;
    let file = fs::File::create(&queue_output).with_context(|| format!("create {queue_output}"))?;
    write_queue(&queue, &mut BufWriter::new(file))?;
    let file = fs::File::create(&area_output).with_context(|| format!("create {area_output}"))?;
    write_area(&area, &mut BufWriter::new(file))?;
    println!(
        "{} queue words, {} area words, {} warm-up words",
        queue.len(),
        area.words.len(),
        area.warm_up.len()
    );
    Ok(())
}

fn read_file(variable: &str) -> Result<Vec<WordLookup>> {
    let path = required_env(variable)?;
    let text = fs::read_to_string(&path).with_context(|| format!("read {variable} {path}"))?;
    read_lookups(&text).with_context(|| format!("parse {variable} {path}"))
}

#[test]
#[ignore = "compares two files named by LEWO_COMPARE_OLD and LEWO_COMPARE_NEW"]
fn compare() -> Result<()> {
    let old = read_file("LEWO_COMPARE_OLD")?;
    let new = read_file("LEWO_COMPARE_NEW")?;
    let identifiers = Identifiers::from_env()?;
    let (old_summary, new_summary) = (summarize(&old), summarize(&new));
    println!("old: {old_summary}");
    println!("new: {new_summary}");
    if old_summary.micros_p95 > 0 {
        let change = 100.0 * new_summary.micros_p95 as f64 / old_summary.micros_p95 as f64;
        println!("time p95 new / old: {:.1}%", change);
    }
    let comparison = compare_lookups(&old, &new, identifiers);
    print_list("added meanings", &comparison.added_meanings);
    print_list("removed structural notes", &comparison.removed_notes);
    print_list("removed own meanings", &comparison.removed_own);
    print_list("removed resolved meanings", &comparison.removed_resolved);
    print_list("added translations", &comparison.added_translations);
    print_list("removed translations", &comparison.removed_translations);
    print_list("changed identifiers", &comparison.changed_identifiers);
    print_list("lost coverage", &comparison.lost_coverage);
    print_list("changed first meaning", &comparison.changed_first);
    print_list(
        "changed first meaning without earlier coverage",
        &comparison.changed_first_uncovered,
    );
    if let Ok(path) = std::env::var("LEWO_COMPARE_QUEUE") {
        let text = fs::read_to_string(&path).with_context(|| format!("read queue list {path}"))?;
        let positions = read_positions(&text).with_context(|| format!("parse {path}"))?;
        for ((limit, native), coverage) in coverage_summary(&old, &new, &positions, identifiers) {
            println!("first {limit}, {native}: {coverage}");
        }
    }
    ensure!(
        !comparison.has_loss(),
        "the new file loses more than structural notes"
    );
    Ok(())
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

/// A fresh database with the fixture active, read through the runtime role.
struct FixtureLookup {
    _env: PostgresTestEnv,
    _db: IsolatedDatabase,
    pool: PgPool,
    source: Arc<WiktionarySource>,
    runtime: KnowledgeLookupRuntime,
}

impl FixtureLookup {
    async fn start() -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env
            .create_isolated_database("knowledge_lookup_compare")
            .await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        activate_fixture(&db).await?;
        let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
        let source = Arc::new(
            dictionary_source::source(pool.clone())
                .map_err(|e| anyhow::anyhow!("source: {e:?}"))?,
        );
        let runtime = dictionary_source::lookup_runtime(pool.clone(), None)
            .map_err(|e| anyhow::anyhow!("runtime: {e:?}"))?;
        Ok(Self {
            _env: env,
            _db: db,
            pool,
            source,
            runtime,
        })
    }

    async fn warm_up(&self, words: &[String], natives: &[String], others: &[String]) -> Result<()> {
        warm_up(
            &self.pool,
            self.source.clone(),
            None,
            words,
            natives,
            others,
        )
        .await
    }

    async fn write(
        &self,
        words: &[String],
        natives: &[String],
        others: &[String],
    ) -> Result<String> {
        let mut out = Vec::new();
        let source = self.source.as_ref();
        write_lookups(
            &self.runtime,
            source,
            &self.pool,
            words,
            natives,
            others,
            &mut out,
        )
        .await?;
        Ok(String::from_utf8(out)?)
    }

    async fn row_counts(&self) -> Result<RowCounts> {
        row_counts(&self.pool).await
    }
}

/// Words of the fixture run.
fn fixture_words() -> Vec<String> {
    ["colours", "neighboring", "organised", "tab\tform"]
        .map(str::to_owned)
        .to_vec()
}

/// Words of the fixture run with the base and full words that its lookups reach.
fn fixture_warm_up_words() -> Vec<String> {
    let mut words = fixture_words();
    words.extend(["colour", "neighbor", "organise", "organized"].map(str::to_owned));
    words
}

#[tokio::test]
async fn fixture_file_has_one_line_per_word_and_native_language_and_repeats() -> Result<()> {
    let fixture = FixtureLookup::start().await?;
    let words = fixture_words();
    let natives = list("ru, sr-Latn");
    let others = list("ru, sr-Latn");
    fixture
        .warm_up(&fixture_warm_up_words(), &natives, &others)
        .await?;
    let mut runs = Vec::new();
    for _ in 0..2 {
        runs.push(fixture.write(&words, &natives, &others).await?);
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
        let other = if line.native == "ru" { "sr-Latn" } else { "ru" };
        ensure!(
            line.requested == [line.native.as_str(), other],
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
                    ["ru", "sr-Latn"].contains(&t.language.as_str())
                        && t.sense_id.len() == 36
                        && t.provenance > 0,
                    "a translation of a requested language: {text}"
                );
            }
        }
    }

    // `neighboring` holds its own meaning with its Russian translations.
    let neighboring = first
        .iter()
        .find(|l| l.word == "neighboring" && l.native == "ru")
        .context("neighboring with ru")?;
    let own = neighboring
        .meanings
        .iter()
        .find(|m| m.gloss == "Situated or living nearby or adjacent to")
        .context("own meaning of neighboring")?;
    let russian: BTreeSet<&str> = own
        .translations
        .iter()
        .filter(|t| t.language == "ru")
        .map(|t| t.form.as_str())
        .collect();
    ensure!(
        own.word == "neighboring"
            && own.category.as_deref() == Some("adjective")
            && russian == BTreeSet::from(["сосе\u{301}дний", "близлежа\u{301}щий"]),
        "logical identity of an own meaning: {own:?}"
    );

    // Each line holds the links of the typed form, then those of its base words.
    let links = |word: &str| -> Result<Vec<(String, LinkKind, String, String)>> {
        let line = first
            .iter()
            .find(|l| l.word == word && l.native == "sr-Latn")
            .with_context(|| format!("{word} with sr-Latn"))?;
        Ok(line
            .links
            .iter()
            .map(|l| (l.owner.clone(), l.kind, l.word.clone(), l.gloss.clone()))
            .collect())
    };
    let link = |owner: &str, kind, word: &str, gloss: &str| {
        (owner.to_owned(), kind, word.to_owned(), gloss.to_owned())
    };
    let inflection = LinkKind::Inflection;
    let alternative = LinkKind::Alternative;
    assert_eq!(
        links("colours")?,
        [
            link("colours", inflection, "colour", "plural of colour"),
            link(
                "colours",
                inflection,
                "colour",
                "third-person singular simple present indicative of colour"
            ),
        ]
    );
    assert_eq!(
        links("organised")?,
        [
            link(
                "organised",
                inflection,
                "organise",
                "simple past and past participle of organise"
            ),
            link(
                "organised",
                alternative,
                "organized",
                "Alternative spelling of organized."
            ),
        ]
    );
    // The base word `neighbor` has no link: its target `neighbour` is not imported.
    assert_eq!(
        links("neighboring")?,
        [link(
            "neighboring",
            inflection,
            "neighbor",
            "present participle and gerund of neighbor"
        )]
    );
    assert!(links("tab\tform")?.is_empty());

    // Two runs give equal content; only the times may differ.
    ensure!(
        without_times(first) == without_times(read_lookups(&runs[1])?),
        "two runs give equal content:\n{}\n{}",
        runs[0],
        runs[1]
    );
    Ok(())
}

#[tokio::test]
async fn a_warmed_run_adds_no_row_and_a_run_without_warm_up_fails() -> Result<()> {
    let natives = list("ru, sr-Latn");
    let others = list("ru, sr-Latn");
    let warmed = FixtureLookup::start().await?;

    // The wrapper gives the source's lookup answer and names no link.
    let source: Arc<dyn KnowledgeSource> = warmed.source.clone();
    let wrapper = WithoutLinks(source.clone());
    let request = SourceRequest {
        language: lang(TYPED_LANGUAGE)?,
        lookup_key: "colours".to_owned(),
        target_languages: vec![lang("ru")?, lang("sr-Latn")?],
    };
    let answer = source.lookup(&request).await?;
    ensure!(!answer.senses.is_empty(), "the source answers colours");
    assert_eq!(wrapper.lookup(&request).await?, answer);
    assert_eq!(wrapper.declaration(), source.declaration());
    assert_eq!(wrapper.mapping_rule(), source.mapping_rule());
    let typed = lang(TYPED_LANGUAGE)?;
    ensure!(!source.form_links(&typed, "colours").await?.is_empty());
    ensure!(wrapper.form_links(&typed, "colours").await?.is_empty());

    // The warm-up stores rows; the measured pass after it adds none.
    let empty = warmed.row_counts().await?;
    warmed
        .warm_up(&fixture_warm_up_words(), &natives, &others)
        .await?;
    let after_warm_up = warmed.row_counts().await?;
    ensure!(
        after_warm_up.lookup_records > empty.lookup_records
            && after_warm_up.senses > empty.senses
            && after_warm_up.provenance > empty.provenance,
        "the warm-up stores rows: {empty:?}, {after_warm_up:?}"
    );
    warmed.write(&fixture_words(), &natives, &others).await?;
    assert_eq!(warmed.row_counts().await?, after_warm_up);

    // Without the warm-up the measured pass stores rows and the writer fails.
    let cold = FixtureLookup::start().await?;
    let error = cold
        .write(&fixture_words(), &natives, &others)
        .await
        .expect_err("a run without warm-up fails");
    ensure!(
        error
            .to_string()
            .contains("changed the row counts of L1, L2 or provenance"),
        "the failure names the changed row counts: {error:#}"
    );
    Ok(())
}

/// The fixture under rule 5 links `coloured` by `spelling-gloss/1` to `colored`. An
/// inserted form `Coloureds` names the base word `Coloured`, whose match key is
/// `coloured`. `colours`, `neighboring` and `organised` are forms of words without a
/// new link, and `organised` has a 025 link.
#[tokio::test]
async fn the_word_lists_hold_the_queue_and_the_area_of_influence() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_compare_lists")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture(&db).await?;
    let pool = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, base_form)
         SELECT source_version_id, '990:s0', 'en', 'coloureds', 'Coloureds', 'noun',
                'plural of Coloured', 'c-coloureds', 'Coloured'
         FROM knowledge.source_versions WHERE status = 'active'",
    )
    .execute(&pool)
    .await
    .context("insert a form of a word with a new link")?;
    // One statement per query: a prepared statement holds a single command.
    sqlx::query(
        "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
             wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
         SELECT source_version_id, pg_catalog.decode(repeat('aa', 32), 'hex'),
                pg_catalog.decode(repeat('bb', 32), 'hex'), 'lexeme-normalization/2',
                'frequency-queue/1', 'wordnet-link/1', now()
         FROM knowledge.source_versions WHERE status = 'active'",
    )
    .execute(&pool)
    .await
    .context("insert a frequency build")?;
    sqlx::query(
        "INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
             position, folded_into)
         SELECT source_version_id, t.key, t.key, t.position, t.folded
         FROM knowledge.source_versions,
              (VALUES ('colour', 2, NULL), ('colours', NULL, 'colour'),
                      ('neighbor', 1, NULL), ('organise', 3, NULL))
              AS t (key, position, folded)
         WHERE status = 'active'",
    )
    .execute(&pool)
    .await
    .context("insert a queue")?;

    // The first two positioned words in queue order; a folded unit has no position.
    let queue = queue_words(&pool, 2).await?;
    assert_eq!(
        queue,
        [(1, "neighbor".to_owned()), (2, "colour".to_owned())]
    );
    let mut written = Vec::new();
    write_queue(&queue, &mut written)?;
    assert_eq!(String::from_utf8(written)?, "1\tneighbor\n2\tcolour\n");

    let source = dictionary_source::source(pool.clone()).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let area = area_of_influence(&pool, &source).await?;
    assert_eq!(
        area,
        Area {
            // The word with a new link and its form.
            words: vec!["coloured".to_owned(), "coloureds".to_owned()],
            // The full word of the new link and the base word of `coloured`.
            warm_up: vec!["colored".to_owned(), "colour".to_owned()],
        }
    );
    for unrelated in ["colours", "neighboring", "organised", "organized"] {
        ensure!(
            !area
                .words
                .iter()
                .chain(&area.warm_up)
                .any(|w| w == unrelated),
            "{unrelated} is outside the area: {area:?}"
        );
    }
    let mut written = Vec::new();
    write_area(&area, &mut written)?;
    assert_eq!(
        String::from_utf8(written)?,
        "area\tcoloured\narea\tcoloureds\nwarm-up\tcolored\nwarm-up\tcolour\n"
    );
    pool.close().await;
    Ok(())
}

fn small_translation(language: &str, form: &str) -> TranslationLine {
    TranslationLine {
        language: language.to_owned(),
        form: form.to_owned(),
        sense_id: format!("sense {language} {form}"),
        provenance: 1,
    }
}

fn small_meaning(word: &str, gloss: &str, translations: &[(&str, &str)]) -> MeaningLine {
    MeaningLine {
        word: word.to_owned(),
        category: Some("noun".to_owned()),
        gloss: gloss.to_owned(),
        concept_id: format!("concept {gloss}"),
        sense_id: format!("sense {word} {gloss}"),
        provenance: 1,
        translations: translations
            .iter()
            .map(|(language, form)| small_translation(language, form))
            .collect(),
    }
}

fn small_line(word: &str, meanings: Vec<MeaningLine>) -> WordLookup {
    WordLookup {
        word: word.to_owned(),
        native: "ru".to_owned(),
        requested: vec!["ru".to_owned(), "sr-Latn".to_owned()],
        outcome: "found".to_owned(),
        micros: 10,
        meanings,
        links: Vec::new(),
    }
}

fn small_link(owner: &str, kind: LinkKind, word: &str, gloss: &str) -> LinkLine {
    LinkLine {
        owner: owner.to_owned(),
        kind,
        word: word.to_owned(),
        gloss: gloss.to_owned(),
    }
}

const LIGHT: &str = "The spectral composition of visible light";
const NOTE: &str = "plural of colour";
const FLAG: &str = "Flag denoting the nationality of a vessel";
const NEAR: &str = "Situated or living nearby or adjacent to";

/// The old small file: `colours` resolved to `colour` with its own meaning and a
/// note of its link to `colour`, and `neighboring` directly.
fn old_lines() -> Vec<WordLookup> {
    let mut lines = vec![
        small_line(
            "colours",
            vec![
                small_meaning("colour", LIGHT, &[("ru", "цвет"), ("sr-Latn", "boja")]),
                small_meaning("colours", NOTE, &[]),
                small_meaning("colours", FLAG, &[]),
            ],
        ),
        small_line(
            "neighboring",
            vec![small_meaning(
                "neighboring",
                NEAR,
                &[("sr-Latn", "susedni"), ("sr-Latn", "obližnji")],
            )],
        ),
    ];
    lines[0].links = vec![small_link("colours", LinkKind::Inflection, "colour", NOTE)];
    lines
}

/// Writes the lines as a file and reads it back, as the comparison does.
fn small_file(lines: &[WordLookup]) -> Result<Vec<WordLookup>> {
    let mut text = String::new();
    for line in lines {
        text.push_str(&serde_json::to_string(line)?);
        text.push('\n');
    }
    read_lookups(&text)
}

fn compare_small(new: &[WordLookup]) -> Result<Comparison> {
    compare_files(&old_lines(), new, Identifiers::Compare)
}

/// Compares the lines as files of one database (`Compare`) or of two (`Ignore`).
fn compare_files(
    old: &[WordLookup],
    new: &[WordLookup],
    identifiers: Identifiers,
) -> Result<Comparison> {
    Ok(compare_lookups(
        &small_file(old)?,
        &small_file(new)?,
        identifiers,
    ))
}

fn key(word: &str) -> LineKey {
    line_key(&small_line(word, Vec::new()))
}

fn identity(word: &str, gloss: &str) -> MeaningKey {
    meaning_key(&small_meaning(word, gloss, &[]))
}

#[test]
fn a_gained_meaning_is_listed_and_is_no_loss() -> Result<()> {
    let mut new = old_lines();
    new[1].meanings.push(small_meaning(
        "neighboring",
        "Bordering",
        &[("ru", "соседний"), ("sr-Latn", "pogranični")],
    ));
    let comparison = compare_small(&new)?;
    let translation = |language: &str, form: &str| TranslationKey {
        meaning: identity("neighboring", "Bordering"),
        language: language.to_owned(),
        form: form.to_owned(),
    };
    assert_eq!(
        comparison,
        Comparison {
            added_meanings: vec![(key("neighboring"), identity("neighboring", "Bordering"))],
            added_translations: vec![
                (key("neighboring"), translation("ru", "соседний")),
                (key("neighboring"), translation("sr-Latn", "pogranični")),
            ],
            ..Comparison::default()
        }
    );
    assert!(!comparison.has_loss());
    Ok(())
}

#[test]
fn a_lost_meaning_is_listed_apart_and_is_a_loss() -> Result<()> {
    let mut new = old_lines();
    new[0].meanings.retain(|m| m.gloss != FLAG);
    let comparison = compare_small(&new)?;
    assert_eq!(
        comparison,
        Comparison {
            removed_own: vec![(key("colours"), identity("colours", FLAG))],
            ..Comparison::default()
        }
    );
    assert!(comparison.has_loss());

    let mut new = old_lines();
    new[0].meanings.remove(0);
    let comparison = compare_small(&new)?;
    assert_eq!(
        comparison.removed_resolved,
        [(key("colours"), identity("colour", LIGHT))],
        "a lost meaning of the resolved word: {comparison:?}"
    );
    assert!(comparison.removed_own.is_empty() && comparison.removed_notes.is_empty());
    let light = |language: &str, form: &str| {
        (
            key("colours"),
            TranslationKey {
                meaning: identity("colour", LIGHT),
                language: language.to_owned(),
                form: form.to_owned(),
            },
        )
    };
    assert_eq!(
        comparison.removed_translations,
        [light("ru", "цвет"), light("sr-Latn", "boja")],
        "the translations of a lost meaning are lost: {comparison:?}"
    );
    assert!(comparison.added_translations.is_empty());
    assert_eq!(comparison.changed_first, [key("colours")]);
    assert_eq!(
        comparison.lost_coverage,
        [
            (key("colours"), "ru".to_owned()),
            (key("colours"), "sr-Latn".to_owned())
        ]
    );
    assert!(comparison.has_loss());

    // The same meaning gained back brings its translations as gains.
    let gained = compare_files(&new, &old_lines(), Identifiers::Compare)?;
    assert_eq!(
        gained.added_meanings,
        [(key("colours"), identity("colour", LIGHT))]
    );
    assert_eq!(
        gained.added_translations,
        [light("ru", "цвет"), light("sr-Latn", "boja")]
    );
    assert!(gained.removed_translations.is_empty());
    Ok(())
}

#[test]
fn a_lost_structural_note_is_listed_apart_and_is_no_loss() -> Result<()> {
    let mut new = old_lines();
    new[0].meanings.retain(|m| m.gloss != NOTE);
    let comparison = compare_small(&new)?;
    assert_eq!(
        comparison,
        Comparison {
            removed_notes: vec![(key("colours"), identity("colours", NOTE))],
            ..Comparison::default()
        }
    );
    assert!(!comparison.has_loss());
    Ok(())
}

/// A source that names fixed links per lookup key and answers no lookup.
struct FixedLinks {
    declaration: SourceDeclaration,
    links: BTreeMap<&'static str, Vec<(FormLinkKind, &'static str, &'static str)>>,
}

#[async_trait]
impl KnowledgeSource for FixedLinks {
    fn declaration(&self) -> &SourceDeclaration {
        &self.declaration
    }

    async fn lookup(&self, _: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        Err(SourceError::Unavailable)
    }

    async fn form_links(&self, _: &LanguageTag, key: &str) -> Result<Vec<FormLink>, SourceError> {
        let named = self.links.get(key).cloned().unwrap_or_default();
        Ok(named
            .into_iter()
            .map(|(kind, word, gloss)| FormLink {
                kind,
                word: word.to_owned(),
                gloss: Gloss::parse(gloss).expect("valid gloss"),
            })
            .collect())
    }
}

#[tokio::test]
async fn links_of_the_typed_form_and_its_first_three_base_words_are_written() -> Result<()> {
    use FormLinkKind::{Alternative, Inflection};
    let source = FixedLinks {
        declaration: dictionary_source::declaration().map_err(|e| anyhow::anyhow!("{e:?}"))?,
        links: BTreeMap::from([
            (
                "forms",
                vec![
                    (Inflection, "form1", "plural of form1"),
                    (Inflection, "form1", "verb of form1"),
                    (Inflection, "form2", "plural of form2"),
                    (Inflection, "form3", "plural of form3"),
                    (Inflection, "form4", "plural of form4"),
                    (Alternative, "full", "Alternative form of full."),
                ],
            ),
            (
                "form1",
                vec![(Alternative, "form-one", "Alternative form of form-one.")],
            ),
            (
                "form4",
                vec![(Alternative, "form-four", "Alternative form of form-four.")],
            ),
        ]),
    };
    let written = links_of(&source, "Forms").await?;
    let listed: Vec<(&str, LinkKind, &str)> = written
        .iter()
        .map(|l| (l.owner.as_str(), l.kind, l.word.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("Forms", LinkKind::Inflection, "form1"),
            ("Forms", LinkKind::Inflection, "form1"),
            ("Forms", LinkKind::Inflection, "form2"),
            ("Forms", LinkKind::Inflection, "form3"),
            ("Forms", LinkKind::Inflection, "form4"),
            ("Forms", LinkKind::Alternative, "full"),
            ("form1", LinkKind::Alternative, "form-one"),
        ],
        "the fourth base word is not tried, as in lookup"
    );
    assert_eq!(written[6].gloss, "Alternative form of form-one.");
    assert!(links_of(&source, "tab\tform").await?.is_empty());
    Ok(())
}

#[test]
fn a_removed_note_whose_target_is_not_in_the_result_is_no_loss() -> Result<()> {
    const GREY_NOTE: &str = "plural of grey";
    let horse = small_meaning("greys", "A grey horse", &[("ru", "серая лошадь")]);
    let note = small_meaning("greys", GREY_NOTE, &[]);
    let link = small_link("greys", LinkKind::Inflection, "grey", GREY_NOTE);
    let mut old = small_line("greys", vec![horse.clone(), note]);
    let mut new = small_line("greys", vec![horse]);
    let expected = Comparison {
        removed_notes: vec![(key("greys"), identity("greys", GREY_NOTE))],
        ..Comparison::default()
    };
    // No meaning of `grey` is in either result; the link of the old line decides.
    old.links = vec![link.clone()];
    let comparison = compare_files(&[old.clone()], &[new.clone()], Identifiers::Compare)?;
    assert_eq!(comparison, expected);
    assert!(!comparison.has_loss());

    // A link of the new line decides as well.
    (old.links, new.links) = (Vec::new(), vec![link]);
    let comparison = compare_files(&[old], &[new], Identifiers::Compare)?;
    assert_eq!(comparison, expected);
    Ok(())
}

#[test]
fn a_removed_meaning_worded_like_a_note_without_a_link_is_a_loss() -> Result<()> {
    // `colour` is in the result, but neither line has a link of `colours`.
    let mut old = old_lines();
    old[0].links.clear();
    let mut new = old.clone();
    new[0].meanings.retain(|m| m.gloss != NOTE);
    let comparison = compare_files(&old, &new, Identifiers::Compare)?;
    assert_eq!(
        comparison,
        Comparison {
            removed_own: vec![(key("colours"), identity("colours", NOTE))],
            ..Comparison::default()
        }
    );
    assert!(comparison.has_loss());

    // A link of another owner does not make it a note.
    old[0].links = vec![small_link("colour", LinkKind::Inflection, "colour", NOTE)];
    new[0].links = old[0].links.clone();
    let comparison = compare_files(&old, &new, Identifiers::Compare)?;
    assert_eq!(
        comparison.removed_own,
        [(key("colours"), identity("colours", NOTE))]
    );
    assert!(comparison.removed_notes.is_empty() && comparison.has_loss());
    Ok(())
}

#[test]
fn another_order_of_lines_meanings_and_translations_is_no_difference() -> Result<()> {
    let mut new = old_lines();
    new.reverse();
    new[1].meanings.swap(1, 2);
    new[1].meanings[0].translations.reverse();
    new[0].meanings[0].translations.reverse();
    assert_eq!(compare_small(&new)?, Comparison::default());
    Ok(())
}

#[test]
fn one_translation_replaced_by_another_with_the_same_count_is_a_loss() -> Result<()> {
    let mut new = old_lines();
    new[1].meanings[0].translations[1] = small_translation("sr-Latn", "blizak");
    assert_eq!(
        new[1].meanings[0].translations.len(),
        old_lines()[1].meanings[0].translations.len()
    );
    let comparison = compare_small(&new)?;
    let translation = |form: &str| TranslationKey {
        meaning: identity("neighboring", NEAR),
        language: "sr-Latn".to_owned(),
        form: form.to_owned(),
    };
    assert_eq!(
        comparison,
        Comparison {
            removed_translations: vec![(key("neighboring"), translation("obližnji"))],
            added_translations: vec![(key("neighboring"), translation("blizak"))],
            ..Comparison::default()
        }
    );
    assert!(comparison.has_loss());
    Ok(())
}

#[test]
fn two_meanings_with_one_logical_key_are_taken_together() -> Result<()> {
    // Two senses of `colour` with one gloss, each with its own Russian translation.
    let first = small_meaning("colour", LIGHT, &[("ru", "цвет")]);
    let mut second = small_meaning("colour", LIGHT, &[("ru", "окраска")]);
    second.concept_id = "concept second".to_owned();
    second.sense_id = "sense second".to_owned();
    let old = [small_line("colour", vec![first.clone(), second.clone()])];
    // The second loses its translation; the first, of equal identity, keeps its own.
    second.translations.clear();
    let new = [small_line("colour", vec![first, second])];
    let lost = (
        key("colour"),
        TranslationKey {
            meaning: identity("colour", LIGHT),
            language: "ru".to_owned(),
            form: "окраска".to_owned(),
        },
    );
    for identifiers in [Identifiers::Compare, Identifiers::Ignore] {
        let comparison = compare_files(&old, &new, identifiers)?;
        assert_eq!(
            comparison,
            Comparison {
                removed_translations: vec![lost.clone()],
                ..Comparison::default()
            },
            "{identifiers:?}"
        );
        assert!(comparison.has_loss());
    }
    Ok(())
}

#[test]
fn other_identifiers_are_a_change_only_without_the_setting() -> Result<()> {
    // Another database: other identifiers and provenance counts, equal logical content.
    let mut new = old_lines();
    for line in &mut new {
        for meaning in &mut line.meanings {
            meaning.concept_id.push_str(" b");
            meaning.sense_id.push_str(" b");
            meaning.provenance += 1;
            for t in &mut meaning.translations {
                t.sense_id.push_str(" b");
                t.provenance += 1;
            }
        }
    }
    let ignored = compare_files(&old_lines(), &new, Identifiers::Ignore)?;
    assert_eq!(ignored, Comparison::default());
    assert!(!ignored.has_loss());

    let compared = compare_files(&old_lines(), &new, Identifiers::Compare)?;
    let colours = |gloss: &str| (key("colours"), Changed::Meaning(identity("colours", gloss)));
    let translation = |meaning: MeaningKey, language: &str, form: &str| {
        Changed::Translation(TranslationKey {
            meaning,
            language: language.to_owned(),
            form: form.to_owned(),
        })
    };
    let light = || identity("colour", LIGHT);
    let near = || identity("neighboring", NEAR);
    assert_eq!(
        compared.changed_identifiers,
        [
            (key("colours"), Changed::Meaning(light())),
            (key("colours"), translation(light(), "ru", "цвет")),
            (key("colours"), translation(light(), "sr-Latn", "boja")),
            colours(FLAG),
            colours(NOTE),
            (key("neighboring"), Changed::Meaning(near())),
            (
                key("neighboring"),
                translation(near(), "sr-Latn", "obližnji")
            ),
            (
                key("neighboring"),
                translation(near(), "sr-Latn", "susedni")
            ),
        ]
    );
    assert_eq!(
        compared,
        Comparison {
            changed_identifiers: compared.changed_identifiers.clone(),
            ..Comparison::default()
        }
    );
    assert!(compared.has_loss());
    Ok(())
}

#[test]
fn a_changed_first_meaning_is_a_loss_only_with_earlier_coverage() -> Result<()> {
    // `colours` had a Russian translation, `neighboring` Serbian ones only; the native
    // language of both lines is Russian.
    let mut old = old_lines();
    old[1]
        .meanings
        .push(small_meaning("neighboring", "Bordering", &[]));
    let mut new = old.clone();
    new[0].meanings.swap(0, 2);
    new[1].meanings.swap(0, 1);
    for identifiers in [Identifiers::Compare, Identifiers::Ignore] {
        let comparison = compare_files(&old, &new, identifiers)?;
        assert_eq!(
            comparison,
            Comparison {
                changed_first: vec![key("colours")],
                changed_first_uncovered: vec![key("neighboring")],
                ..Comparison::default()
            },
            "{identifiers:?}"
        );
        assert!(comparison.has_loss());
    }

    // Without earlier coverage of the native language the change is listed, not lost.
    let comparison = compare_files(&old[1..], &new[1..], Identifiers::Ignore)?;
    assert_eq!(
        comparison,
        Comparison {
            changed_first_uncovered: vec![key("neighboring")],
            ..Comparison::default()
        }
    );
    assert!(!comparison.has_loss());
    Ok(())
}

#[test]
fn the_summary_reports_result_sizes_and_times_of_two_small_files() -> Result<()> {
    // Old file: sizes 3 and 1, both 10 µs.
    let old = summarize(&small_file(&old_lines())?);
    assert_eq!(
        old,
        Summary {
            lines: 2,
            size_mean: 2.0,
            size_p95: 3,
            above_20: 0,
            above_40: 0,
            micros_p50: 10,
            micros_p95: 10,
        }
    );

    // New file: 18 lines of 5 meanings, one of 25 and one of 45, in mixed order;
    // the times are 2000, 1900, …, 100 µs.
    let sizes = [25, 5, 5, 5, 5, 5, 5, 5, 5, 45, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5];
    let new: Vec<WordLookup> = sizes
        .iter()
        .enumerate()
        .map(|(i, &size)| {
            let word = format!("word{i}");
            let meanings = (0..size)
                .map(|m| small_meaning(&word, &format!("gloss {m}"), &[]))
                .collect();
            let mut line = small_line(&word, meanings);
            line.micros = (20 - i as u64) * 100;
            line
        })
        .collect();
    let summary = summarize(&small_file(&new)?);
    assert_eq!(
        summary,
        Summary {
            lines: 20,
            size_mean: 8.0,
            size_p95: 25,
            above_20: 2,
            above_40: 1,
            micros_p50: 1000,
            micros_p95: 1900,
        }
    );
    assert_eq!(
        summary.to_string(),
        "20 lines; meanings mean 8.0, p95 25, above 20 2 (10.0%), above 40 1 (5.0%); \
         time p50 1000 µs, p95 1900 µs"
    );

    // An empty file gives zeros.
    let empty = summarize(&[]);
    assert_eq!((empty.lines, empty.size_p95, empty.micros_p95), (0, 0, 0));
    assert_eq!(empty.size_mean, 0.0);
    Ok(())
}

#[test]
fn the_coverage_summary_counts_each_limit_and_native_language() -> Result<()> {
    // The queue list as `word_lists_from_environment` writes it.
    let queue: Vec<(i32, String)> = [
        (10, "colour"),
        (2500, "tire"),
        (9000, "grey"),
        (20000, "meter"),
    ]
    .into_iter()
    .map(|(position, word)| (position, word.to_owned()))
    .collect();
    let mut written = Vec::new();
    write_queue(&queue, &mut written)?;
    let positions = read_positions(&String::from_utf8(written)?)?;
    assert_eq!(positions.get("tire"), Some(&2500));

    // One line per word and native language, Russian and Serbian both requested.
    let lines = |word: &str, meanings: Vec<MeaningLine>| {
        let ru = small_line(word, meanings.clone());
        let mut sr = small_line(word, meanings);
        sr.native = "sr-Latn".to_owned();
        sr.requested = vec!["sr-Latn".to_owned(), "ru".to_owned()];
        [ru, sr]
    };
    let colour = |t: &[(&str, &str)]| vec![small_meaning("colour", LIGHT, t)];
    let grey = |t: &[(&str, &str)]| vec![small_meaning("grey", "A colour", t)];
    let tire = vec![small_meaning(
        "tire",
        "A wheel covering",
        &[("ru", "шина"), ("sr-Latn", "guma")],
    )];
    let meter = vec![small_meaning(
        "meter",
        "A unit",
        &[("ru", "метр"), ("sr-Latn", "metar")],
    )];
    // `colour` gains Serbian, `tire` is new, `grey` loses Russian, `meter` is beyond
    // 10,000 and `other` is not in the queue; neither of the last two is counted.
    let old: Vec<WordLookup> = [
        lines("colour", colour(&[("ru", "цвет")])),
        lines("grey", grey(&[("ru", "серый"), ("sr-Latn", "siv")])),
        lines("meter", Vec::new()),
        lines("other", Vec::new()),
    ]
    .concat();
    let new: Vec<WordLookup> = [
        lines("colour", colour(&[("ru", "цвет"), ("sr-Latn", "boja")])),
        lines("tire", tire),
        lines("grey", grey(&[("sr-Latn", "siv")])),
        lines("meter", meter.clone()),
        lines("other", meter),
    ]
    .concat();
    let summary = coverage_summary(
        &small_file(&old)?,
        &small_file(&new)?,
        &positions,
        Identifiers::Ignore,
    );
    let entry = |limit: u32, native: &str, counts: [usize; 6]| {
        let [
            words,
            covered_before,
            covered_after,
            newly_resolved,
            added,
            regressions,
        ] = counts;
        let coverage = Coverage {
            words,
            covered_before,
            covered_after,
            newly_resolved,
            added_translations: added,
            regressions,
        };
        ((limit, native.to_owned()), coverage)
    };
    assert_eq!(
        summary,
        BTreeMap::from([
            entry(1_000, "ru", [1, 1, 1, 0, 0, 0]),
            entry(1_000, "sr-Latn", [1, 0, 1, 1, 1, 0]),
            entry(3_000, "ru", [2, 1, 2, 1, 1, 0]),
            entry(3_000, "sr-Latn", [2, 0, 2, 2, 2, 0]),
            // Both lines of `grey` lose the Russian translation.
            entry(10_000, "ru", [3, 2, 2, 1, 1, 1]),
            entry(10_000, "sr-Latn", [3, 1, 3, 2, 2, 1]),
        ])
    );
    let ru = &summary[&(10_000, "ru".to_owned())];
    assert_eq!(ru.difference(), 0);
    assert_eq!(
        ru.to_string(),
        "3 words; covered 2 -> 2 (+0); newly resolved 1; added translations 1; regressions 1"
    );
    assert_eq!(summary[&(3_000, "sr-Latn".to_owned())].difference(), 2);
    assert!(read_positions("tire").is_err() && read_positions("x\ttire").is_err());
    Ok(())
}
