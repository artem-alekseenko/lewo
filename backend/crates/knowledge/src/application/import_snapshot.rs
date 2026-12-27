//! Operator use case `import_snapshot` (FR-015, FR-025, FM-011, feature ADR 0001).
//!
//! Filtered snapshot rows are loaded in batches of [`IMPORT_BATCH_ROWS`] into a new
//! source version with status `imported`. The whole load is one unit of work that
//! is committed only after the digest of the compressed file matches the
//! operator-pinned digest. A digest mismatch, a malformed line or a storage error
//! drops the unit of work, so no partial version becomes visible.
//!
//! An entry sense with a spelling candidate is held until the last line. The
//! session then tells, in batches of [`TARGET_QUERY_PAIRS`], which target match key
//! and lexical category pairs the version holds; held rows count as existing. Each
//! held row is stored with its link when its pair exists and without it otherwise
//! (feature 027 FR-003, FR-005, FM-001). Rows are only inserted, never updated.
//! More held rows than [`HELD_ROWS_LIMIT`] stop the import (FR-010, FM-004).
//! A held row whose headword has a 025 link to a word with another match key that
//! has a translation in the version keeps no link (FR-009); the 025 link stays.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::domain::normalization::normalize;
use crate::domain::provenance::{SourceId, SourceVersionId};

/// Rows per storage batch (research R5).
pub const IMPORT_BATCH_ROWS: usize = 10_000;

/// Target pairs per question to the session (feature 027 data-model.md
/// "Import limits").
pub const TARGET_QUERY_PAIRS: usize = 1_000;

/// Rows with a spelling candidate that one import may hold (feature 027
/// data-model.md "Import limits").
pub const HELD_ROWS_LIMIT: usize = 10_000;

const MAX_VERSION_LABEL_CHARS: usize = 128;

/// Operator-chosen label of a source version, 1 to 128 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionLabel(String);

impl VersionLabel {
    pub fn parse(value: &str) -> Result<Self, ImportError> {
        let chars = value.chars().count();
        if (1..=MAX_VERSION_LABEL_CHARS).contains(&chars) && !value.chars().any(char::is_control) {
            Ok(Self(value.to_owned()))
        } else {
            Err(ImportError::InvalidVersionLabel)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// SHA-256 of the compressed snapshot file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotDigest([u8; 32]);

impl SnapshotDigest {
    /// Parses 64 hexadecimal digits, in either case.
    pub fn parse_hex(value: &str) -> Result<Self, ImportError> {
        let digits = value.as_bytes();
        if digits.len() != 64 {
            return Err(ImportError::InvalidDigest);
        }
        let mut bytes = [0_u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
            let text = std::str::from_utf8(pair).map_err(|_| ImportError::InvalidDigest)?;
            *byte = u8::from_str_radix(text, 16).map_err(|_| ImportError::InvalidDigest)?;
        }
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hexadecimal form.
    #[must_use]
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// One filtered `l0_entry_senses` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySenseRow {
    pub sense_key: String,
    pub lang: String,
    pub lookup_key: String,
    pub display_form: String,
    pub pos: String,
    pub gloss: String,
    pub concept_key: String,
    /// Display form of the word this sense inflects.
    pub base_form: Option<String>,
    /// Display form of the full word of a short form or spelling variant
    /// (feature 025 FR-001, FR-002).
    pub alternative_of: Option<String>,
    /// Rule that produced `alternative_of`, set only together with it (feature 027
    /// FR-005).
    pub alternative_rule: Option<&'static str>,
    /// Spelling target still to be checked against the whole file; the import
    /// holds such a row until the last line (feature 027 FR-003).
    pub spelling_candidate: Option<SpellingCandidate>,
}

/// Spelling target of an entry sense without a link (feature 027 FR-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingCandidate {
    /// Display form stored in `alternative_of` when the link is kept.
    pub display_form: String,
    /// Match key of the target.
    pub match_key: String,
    /// Rule stored in `alternative_rule` when the link is kept.
    pub rule: &'static str,
    /// Whether the structured link of the source named the target; counted as
    /// `spelling_alt_of`, otherwise as `spelling_gloss`.
    pub structured: bool,
}

/// A target word in the lexical category of the sense that names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetPair {
    pub lang: String,
    /// Match key of the target.
    pub match_key: String,
    pub category: String,
}

/// A word of one language by its match key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WordKey {
    pub lang: String,
    pub match_key: String,
}

/// What the version holds for one [`TargetPair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPresence {
    /// No entry sense with the language and match key.
    Missing,
    /// Entry senses with the match key, none in the category.
    OtherCategory,
    /// An entry sense with the match key in the category.
    Present,
}

/// One filtered `l0_translations` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationRow {
    pub concept_key: String,
    pub lang: String,
    /// Match key.
    pub lookup_key: String,
    /// Search key, only where it differs from the match key (020 FR-004).
    pub search_key: Option<String>,
    pub display_form: String,
    pub variant_tags: Vec<String>,
    /// Order of the row in its source line, from 0.
    pub position: i32,
    /// Rule of a derived row (020 FR-008); set together with `derived_from`.
    pub derivation: Option<String>,
    /// Display form the derived row comes from.
    pub derived_from: Option<String>,
}

/// Rows of one snapshot line, or one storage batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotRows {
    pub entry_senses: Vec<EntrySenseRow>,
    pub translations: Vec<TranslationRow>,
}

impl SnapshotRows {
    #[must_use]
    pub fn len(&self) -> usize {
        self.entry_senses.len() + self.translations.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Stored rows of one language.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LanguageCounts {
    pub entry_senses: u64,
    pub translations: u64,
}

/// Stored rows per catalogue language tag.
pub type LanguageCountMap = BTreeMap<String, LanguageCounts>;

/// What the snapshot reader reports after the last line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSummary {
    /// Digest of every compressed byte of the file.
    pub digest: SnapshotDigest,
    pub lines: u64,
    /// Named counts of source data that the mapping dropped (research R2, R3).
    pub dropped: Vec<(&'static str, u64)>,
    /// Named counts of rows that the mapping derived (020 FR-009).
    pub derived: Vec<(&'static str, u64)>,
}

/// The snapshot could not be read: an I/O error, an oversized or malformed line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotError(pub String);

/// Streaming source of mapped snapshot rows.
pub trait SnapshotSource {
    /// Rows of the next line, or `None` after the last line.
    fn next_rows(&mut self) -> Result<Option<SnapshotRows>, SnapshotError>;

    /// Reads the rest of the file and returns its digest and counts.
    fn finish(self) -> Result<SnapshotSummary, SnapshotError>;
}

/// Version created by [`L0ImportStore::begin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedVersion {
    pub source_version_id: SourceVersionId,
    pub imported_at: ServerInstant,
}

/// Storage failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStoreError {
    /// No declaration exists for the source.
    UnknownSource,
    /// The source already has a version with this label.
    VersionLabelExists,
    /// A row violates a table constraint.
    RowRejected,
    /// The role may not analyse an L0 table (029 FR-002).
    MissingMaintain,
    Unavailable,
}

/// Opens the unit of work of one import.
#[async_trait]
pub trait L0ImportStore: Send + Sync {
    /// Creates the version with status `imported` inside a new unit of work.
    async fn begin(
        &self,
        source_id: &SourceId,
        label: &VersionLabel,
        expected_digest: &SnapshotDigest,
    ) -> Result<Box<dyn L0ImportSession>, ImportStoreError>;
}

/// Unit of work of one import. Dropping it without [`commit`](Self::commit)
/// discards the version and every row.
#[async_trait]
pub trait L0ImportSession: Send {
    fn version(&self) -> StartedVersion;

    /// Stores one batch and returns the stored rows per language.
    async fn insert_batch(
        &mut self,
        batch: &SnapshotRows,
    ) -> Result<LanguageCountMap, ImportStoreError>;

    /// Refreshes the planner statistics of the L0 tables, so that the checks below are
    /// not planned on statistics that do not know the rows of this import (029 FR-001).
    async fn refresh_statistics(&mut self) -> Result<(), ImportStoreError>;

    /// What the rows stored so far hold for each pair, in the order of `pairs`.
    /// Called with at most [`TARGET_QUERY_PAIRS`] pairs.
    async fn find_targets(
        &mut self,
        pairs: &[TargetPair],
    ) -> Result<Vec<TargetPresence>, ImportStoreError>;

    /// Display forms of the full words that the entry senses stored so far link to,
    /// for each word in the order of `words`. Called before any held row is stored,
    /// so every link is a 025 link. Called with at most [`TARGET_QUERY_PAIRS`] words.
    async fn find_alternatives(
        &mut self,
        words: &[WordKey],
    ) -> Result<Vec<Vec<String>>, ImportStoreError>;

    /// Whether each word, in the order of `words`, has an entry sense whose concept
    /// has at least one translation. Called with at most [`TARGET_QUERY_PAIRS`] words.
    async fn find_translated(&mut self, words: &[WordKey]) -> Result<Vec<bool>, ImportStoreError>;

    async fn commit(self: Box<Self>) -> Result<(), ImportStoreError>;
}

/// Writes the operator audit record of a committed import (FR-025). The record
/// holds identifiers, the digest and counts, never dictionary or typed text.
pub trait ImportAuditLog: Send + Sync {
    fn record_import(&self, source_id: &SourceId, report: &ImportReport) -> Result<(), AuditError>;
}

/// The audit record could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditError(pub String);

/// Result of a committed import, used for the operator report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub source_version_id: SourceVersionId,
    pub version_label: VersionLabel,
    pub file_digest: SnapshotDigest,
    pub imported_at: ServerInstant,
    pub lines: u64,
    pub batches: u64,
    pub languages: LanguageCountMap,
    pub dropped: Vec<(&'static str, u64)>,
    pub derived: Vec<(&'static str, u64)>,
}

/// Why an import failed. Every variant except `Audit` leaves no version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    InvalidVersionLabel,
    InvalidDigest,
    Snapshot(SnapshotError),
    DigestMismatch {
        expected: SnapshotDigest,
        actual: SnapshotDigest,
    },
    Store(ImportStoreError),
    /// More rows with a spelling candidate than `limit` would be held.
    TooManyHeldRows {
        limit: usize,
    },
    /// The version was committed but its audit record could not be written.
    Audit {
        source_version_id: SourceVersionId,
        error: AuditError,
    },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersionLabel => write!(f, "version label must have 1 to 128 characters"),
            Self::InvalidDigest => write!(f, "digest must be 64 hexadecimal digits"),
            Self::Snapshot(SnapshotError(message)) => write!(f, "{message}"),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "snapshot digest {} does not match the expected {}",
                actual.to_hex(),
                expected.to_hex()
            ),
            Self::Store(ImportStoreError::UnknownSource) => write!(f, "source is not declared"),
            Self::Store(ImportStoreError::VersionLabelExists) => {
                write!(f, "version label already exists for the source")
            }
            Self::Store(ImportStoreError::MissingMaintain) => write!(
                f,
                "role lacks MAINTAIN on the L0 sense or translation table; apply the current migrations"
            ),
            Self::Store(ImportStoreError::RowRejected) => {
                write!(f, "a snapshot row violates a table constraint")
            }
            Self::Store(ImportStoreError::Unavailable) => write!(f, "database unavailable"),
            Self::TooManyHeldRows { limit } => write!(
                f,
                "the import holds at most {limit} rows with a spelling candidate (held-row limit)"
            ),
            Self::Audit { error, .. } => {
                write!(f, "version imported but audit record failed: {}", error.0)
            }
        }
    }
}

impl std::error::Error for ImportError {}

impl From<SnapshotError> for ImportError {
    fn from(error: SnapshotError) -> Self {
        Self::Snapshot(error)
    }
}

impl From<ImportStoreError> for ImportError {
    fn from(error: ImportStoreError) -> Self {
        Self::Store(error)
    }
}

/// Imports a snapshot as a new `imported` version of `source_id`, holding at most
/// `held_limit` rows with a spelling candidate ([`HELD_ROWS_LIMIT`] in production).
pub async fn import_snapshot<S: SnapshotSource>(
    store: &dyn L0ImportStore,
    audit: &dyn ImportAuditLog,
    mut source: S,
    source_id: &SourceId,
    label: VersionLabel,
    expected_digest: SnapshotDigest,
    held_limit: usize,
) -> Result<ImportReport, ImportError> {
    let mut session = store.begin(source_id, &label, &expected_digest).await?;
    let mut languages = LanguageCountMap::new();
    let mut batches = 0;
    let mut batch = SnapshotRows::default();
    let mut held = Vec::new();
    while let Some(rows) = source.next_rows()? {
        for row in rows.entry_senses {
            if row.spelling_candidate.is_some() {
                if held.len() >= held_limit {
                    return Err(ImportError::TooManyHeldRows { limit: held_limit });
                }
                held.push(row);
                continue;
            }
            batch.entry_senses.push(row);
            flush_if_full(&mut *session, &mut batch, &mut languages, &mut batches).await?;
        }
        for row in rows.translations {
            batch.translations.push(row);
            flush_if_full(&mut *session, &mut batch, &mut languages, &mut batches).await?;
        }
    }
    if !batch.is_empty() {
        flush(&mut *session, &mut batch, &mut languages, &mut batches).await?;
    }
    let links = link_held_rows(&mut *session, &mut held).await?;
    for row in held {
        batch.entry_senses.push(row);
        flush_if_full(&mut *session, &mut batch, &mut languages, &mut batches).await?;
    }
    if !batch.is_empty() {
        flush(&mut *session, &mut batch, &mut languages, &mut batches).await?;
    }

    let mut summary = source.finish()?;
    if summary.digest != expected_digest {
        return Err(ImportError::DigestMismatch {
            expected: expected_digest,
            actual: summary.digest,
        });
    }
    summary.dropped.extend([
        ("spelling_missing_target", links.missing_target),
        ("spelling_other_category", links.other_category),
        ("spelling_existing_link", links.existing_link),
    ]);
    summary.derived.extend([
        ("spelling_alt_of", links.alt_of),
        ("spelling_gloss", links.gloss),
    ]);
    let version = session.version();
    session.commit().await?;

    let report = ImportReport {
        source_version_id: version.source_version_id,
        version_label: label,
        file_digest: summary.digest,
        imported_at: version.imported_at,
        lines: summary.lines,
        batches,
        languages,
        dropped: summary.dropped,
        derived: summary.derived,
    };
    audit
        .record_import(source_id, &report)
        .map_err(|error| ImportError::Audit {
            source_version_id: report.source_version_id,
            error,
        })?;
    Ok(report)
}

/// Outcome of the checks that need every line (feature 027 data-model.md
/// "Import counters", checks 8 to 10).
#[derive(Debug, Default)]
struct LinkCounts {
    missing_target: u64,
    other_category: u64,
    existing_link: u64,
    alt_of: u64,
    gloss: u64,
}

fn own_pair(row: &EntrySenseRow) -> TargetPair {
    TargetPair {
        lang: row.lang.clone(),
        match_key: row.lookup_key.clone(),
        category: row.pos.clone(),
    }
}

fn target_pair(row: &EntrySenseRow, candidate: &SpellingCandidate) -> TargetPair {
    TargetPair {
        match_key: candidate.match_key.clone(),
        ..own_pair(row)
    }
}

fn word_key(row: &EntrySenseRow) -> WordKey {
    WordKey {
        lang: row.lang.clone(),
        match_key: row.lookup_key.clone(),
    }
}

/// Sets the link of each held row whose target pair exists in the version or
/// among the held rows and whose headword keeps no translated 025 target with
/// another match key, and drops the candidate of every held row.
async fn link_held_rows(
    session: &mut dyn L0ImportSession,
    held: &mut [EntrySenseRow],
) -> Result<LinkCounts, ImportStoreError> {
    if held.is_empty() {
        return Ok(LinkCounts::default());
    }
    session.refresh_statistics().await?;
    let held_pairs: BTreeSet<TargetPair> = held.iter().map(own_pair).collect();
    let held_words: BTreeSet<(&str, &str)> = held_pairs
        .iter()
        .map(|pair| (pair.lang.as_str(), pair.match_key.as_str()))
        .collect();
    let asked: Vec<TargetPair> = held
        .iter()
        .filter_map(|row| Some(target_pair(row, row.spelling_candidate.as_ref()?)))
        .filter(|pair| !held_pairs.contains(pair))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut stored = BTreeMap::new();
    for pairs in asked.chunks(TARGET_QUERY_PAIRS) {
        let answers = session.find_targets(pairs).await?;
        if answers.len() != pairs.len() {
            return Err(ImportStoreError::Unavailable);
        }
        stored.extend(pairs.iter().cloned().zip(answers));
    }
    let presence = |pair: &TargetPair| {
        if held_pairs.contains(pair) {
            TargetPresence::Present
        } else {
            match stored.get(pair) {
                Some(TargetPresence::Present) => TargetPresence::Present,
                _ if held_words.contains(&(pair.lang.as_str(), pair.match_key.as_str())) => {
                    TargetPresence::OtherCategory
                }
                Some(&found) => found,
                None => TargetPresence::Missing,
            }
        }
    };
    let mut counts = LinkCounts::default();
    let mut linkable = Vec::new();
    for (index, row) in held.iter_mut().enumerate() {
        let Some(candidate) = row.spelling_candidate.take() else {
            continue;
        };
        match presence(&target_pair(row, &candidate)) {
            TargetPresence::Missing => counts.missing_target += 1,
            TargetPresence::OtherCategory => counts.other_category += 1,
            TargetPresence::Present => linkable.push((index, candidate)),
        }
    }
    let protected = protected_targets(session, held, &linkable).await?;
    for (index, candidate) in linkable {
        let row = &mut held[index];
        if protected
            .get(&word_key(row))
            .is_some_and(|keys| keys.iter().any(|key| *key != candidate.match_key))
        {
            counts.existing_link += 1;
            continue;
        }
        if candidate.structured {
            counts.alt_of += 1;
        } else {
            counts.gloss += 1;
        }
        row.alternative_of = Some(candidate.display_form);
        row.alternative_rule = Some(candidate.rule);
    }
    Ok(counts)
}

/// For each headword of the `linkable` held rows, the match keys of its 025
/// targets that have at least one translation in the version (FR-009). Words
/// without such a target are left out.
async fn protected_targets(
    session: &mut dyn L0ImportSession,
    held: &[EntrySenseRow],
    linkable: &[(usize, SpellingCandidate)],
) -> Result<BTreeMap<WordKey, BTreeSet<String>>, ImportStoreError> {
    let words: Vec<WordKey> = linkable
        .iter()
        .map(|(index, _)| word_key(&held[*index]))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut targets: BTreeMap<WordKey, BTreeSet<String>> = BTreeMap::new();
    for chunk in words.chunks(TARGET_QUERY_PAIRS) {
        let answers = session.find_alternatives(chunk).await?;
        if answers.len() != chunk.len() {
            return Err(ImportStoreError::Unavailable);
        }
        for (word, forms) in chunk.iter().zip(answers) {
            let keys: BTreeSet<String> = forms
                .iter()
                .filter_map(|form| Some(normalize(&word.lang, form).ok()?.match_key().to_owned()))
                .collect();
            if !keys.is_empty() {
                targets.insert(word.clone(), keys);
            }
        }
    }
    let asked: Vec<WordKey> = targets
        .iter()
        .flat_map(|(word, keys)| {
            keys.iter().map(|key| WordKey {
                lang: word.lang.clone(),
                match_key: key.clone(),
            })
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut translated = BTreeSet::new();
    for chunk in asked.chunks(TARGET_QUERY_PAIRS) {
        let answers = session.find_translated(chunk).await?;
        if answers.len() != chunk.len() {
            return Err(ImportStoreError::Unavailable);
        }
        translated.extend(
            chunk
                .iter()
                .zip(answers)
                .filter(|(_, found)| *found)
                .map(|(word, _)| word.clone()),
        );
    }
    for (word, keys) in &mut targets {
        keys.retain(|key| {
            translated.contains(&WordKey {
                lang: word.lang.clone(),
                match_key: key.clone(),
            })
        });
    }
    targets.retain(|_, keys| !keys.is_empty());
    Ok(targets)
}

async fn flush_if_full(
    session: &mut dyn L0ImportSession,
    batch: &mut SnapshotRows,
    languages: &mut LanguageCountMap,
    batches: &mut u64,
) -> Result<(), ImportStoreError> {
    if batch.len() >= IMPORT_BATCH_ROWS {
        flush(session, batch, languages, batches).await?;
    }
    Ok(())
}

async fn flush(
    session: &mut dyn L0ImportSession,
    batch: &mut SnapshotRows,
    languages: &mut LanguageCountMap,
    batches: &mut u64,
) -> Result<(), ImportStoreError> {
    let stored = session.insert_batch(batch).await?;
    for (lang, counts) in stored {
        let total = languages.entry(lang).or_default();
        total.entry_senses += counts.entry_senses;
        total.translations += counts.translations;
    }
    *batches += 1;
    *batch = SnapshotRows::default();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::{
        AuditError, EntrySenseRow, HELD_ROWS_LIMIT, IMPORT_BATCH_ROWS, ImportAuditLog, ImportError,
        ImportReport, ImportStoreError, L0ImportSession, L0ImportStore, LanguageCountMap,
        SnapshotDigest, SnapshotError, SnapshotRows, SnapshotSource, SnapshotSummary,
        SpellingCandidate, StartedVersion, TARGET_QUERY_PAIRS, TargetPair, TargetPresence,
        TranslationRow, VersionLabel, WordKey, import_snapshot,
    };
    use crate::domain::provenance::{SourceId, SourceVersionId};

    /// The fakes never return `Pending`, so polling once completes the future.
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("fake future pending"),
        }
    }

    #[derive(Default)]
    struct Log {
        batches: Vec<usize>,
        committed: bool,
        audited: Vec<String>,
        /// Pairs of each `find_targets` call.
        asked: Vec<Vec<TargetPair>>,
        /// Linked entry senses stored: sense key, full word and rule.
        linked: Vec<(String, String, &'static str)>,
    }

    struct FakeStore(Arc<Mutex<Log>>);
    struct FakeSession(Arc<Mutex<Log>>);

    #[async_trait]
    impl L0ImportStore for FakeStore {
        async fn begin(
            &self,
            _: &SourceId,
            _: &VersionLabel,
            _: &SnapshotDigest,
        ) -> Result<Box<dyn L0ImportSession>, ImportStoreError> {
            Ok(Box::new(FakeSession(Arc::clone(&self.0))))
        }
    }

    #[async_trait]
    impl L0ImportSession for FakeSession {
        fn version(&self) -> StartedVersion {
            StartedVersion {
                source_version_id: SourceVersionId::from_bytes([7; 16]),
                imported_at: ServerInstant::from_unix_micros(1),
            }
        }

        async fn insert_batch(
            &mut self,
            batch: &SnapshotRows,
        ) -> Result<LanguageCountMap, ImportStoreError> {
            let mut log = self.0.lock().expect("log");
            log.batches.push(batch.len());
            for row in &batch.entry_senses {
                assert!(
                    row.spelling_candidate.is_none(),
                    "candidates are never stored"
                );
                if let (Some(word), Some(rule)) = (&row.alternative_of, row.alternative_rule) {
                    log.linked.push((row.sense_key.clone(), word.clone(), rule));
                }
            }
            let mut counts = LanguageCountMap::new();
            for row in &batch.entry_senses {
                counts.entry(row.lang.clone()).or_default().entry_senses += 1;
            }
            for row in &batch.translations {
                counts.entry(row.lang.clone()).or_default().translations += 1;
            }
            Ok(counts)
        }

        /// Only `stored` (match key `stored`) exists, as a noun.
        async fn refresh_statistics(&mut self) -> Result<(), ImportStoreError> {
            Ok(())
        }

        async fn find_targets(
            &mut self,
            pairs: &[TargetPair],
        ) -> Result<Vec<TargetPresence>, ImportStoreError> {
            self.0.lock().expect("log").asked.push(pairs.to_vec());
            Ok(pairs
                .iter()
                .map(
                    |pair| match (pair.match_key.as_str(), pair.category.as_str()) {
                        ("stored", "noun") => TargetPresence::Present,
                        ("stored", _) => TargetPresence::OtherCategory,
                        _ => TargetPresence::Missing,
                    },
                )
                .collect())
        }

        /// No word has a 025 link.
        async fn find_alternatives(
            &mut self,
            words: &[WordKey],
        ) -> Result<Vec<Vec<String>>, ImportStoreError> {
            Ok(vec![Vec::new(); words.len()])
        }

        async fn find_translated(
            &mut self,
            words: &[WordKey],
        ) -> Result<Vec<bool>, ImportStoreError> {
            Ok(vec![false; words.len()])
        }

        async fn commit(self: Box<Self>) -> Result<(), ImportStoreError> {
            self.0.lock().expect("log").committed = true;
            Ok(())
        }
    }

    impl ImportAuditLog for FakeStore {
        fn record_import(&self, _: &SourceId, report: &ImportReport) -> Result<(), AuditError> {
            self.0
                .lock()
                .expect("log")
                .audited
                .push(report.version_label.as_str().to_owned());
            Ok(())
        }
    }

    struct FakeSource {
        lines: Vec<Result<SnapshotRows, SnapshotError>>,
        digest: SnapshotDigest,
    }

    impl SnapshotSource for FakeSource {
        fn next_rows(&mut self) -> Result<Option<SnapshotRows>, SnapshotError> {
            if self.lines.is_empty() {
                Ok(None)
            } else {
                self.lines.remove(0).map(Some)
            }
        }

        fn finish(self) -> Result<SnapshotSummary, SnapshotError> {
            Ok(SnapshotSummary {
                digest: self.digest,
                lines: 3,
                dropped: vec![("ambiguous_untagged", 1)],
                derived: vec![("sr_derived_latin", 2)],
            })
        }
    }

    fn rows(senses: usize, translations: usize) -> SnapshotRows {
        SnapshotRows {
            entry_senses: (0..senses)
                .map(|i| EntrySenseRow {
                    sense_key: format!("1:s{i}"),
                    lang: "en".to_owned(),
                    lookup_key: "dog".to_owned(),
                    display_form: "dog".to_owned(),
                    pos: "noun".to_owned(),
                    gloss: "animal".to_owned(),
                    concept_key: format!("k{i}"),
                    base_form: None,
                    alternative_of: None,
                    alternative_rule: None,
                    spelling_candidate: None,
                })
                .collect(),
            translations: (0..translations)
                .map(|i| TranslationRow {
                    concept_key: format!("k{i}"),
                    lang: "ru".to_owned(),
                    lookup_key: "собака".to_owned(),
                    search_key: None,
                    display_form: "собака".to_owned(),
                    variant_tags: Vec::new(),
                    position: 0,
                    derivation: None,
                    derived_from: None,
                })
                .collect(),
        }
    }

    const DIGEST: &str = "00112233445566778899aabbccddeeff00112233445566778899AABBCCDDEEFF";

    fn run(
        lines: Vec<Result<SnapshotRows, SnapshotError>>,
        actual: &str,
    ) -> (Result<ImportReport, ImportError>, Arc<Mutex<Log>>) {
        let log = Arc::new(Mutex::new(Log::default()));
        let store = FakeStore(Arc::clone(&log));
        let source = FakeSource {
            lines,
            digest: SnapshotDigest::parse_hex(actual).expect("digest"),
        };
        let result = block_on(import_snapshot(
            &store,
            &store,
            source,
            &SourceId::parse("wiktionary-en-wiktextract").expect("source id"),
            VersionLabel::parse("2026-12-01").expect("label"),
            SnapshotDigest::parse_hex(DIGEST).expect("digest"),
            HELD_ROWS_LIMIT,
        ));
        (result, log)
    }

    #[test]
    fn loads_batches_of_ten_thousand_and_audits_the_commit() {
        let (result, log) = run(vec![Ok(rows(4_000, 8_000)), Ok(rows(0, 13_000))], DIGEST);
        let report = result.expect("import succeeds");
        let log = log.lock().expect("log");
        assert_eq!(log.batches, [IMPORT_BATCH_ROWS, IMPORT_BATCH_ROWS, 5_000]);
        assert!(log.committed);
        assert_eq!(log.audited, ["2026-12-01"]);
        assert_eq!(report.batches, 3);
        assert_eq!(report.languages["en"].entry_senses, 4_000);
        assert_eq!(report.languages["ru"].translations, 21_000);
        assert_eq!(
            report.dropped,
            [
                ("ambiguous_untagged", 1),
                ("spelling_missing_target", 0),
                ("spelling_other_category", 0),
                ("spelling_existing_link", 0)
            ]
        );
        assert_eq!(
            report.derived,
            [
                ("sr_derived_latin", 2),
                ("spelling_alt_of", 0),
                ("spelling_gloss", 0)
            ]
        );
        assert!(log.asked.is_empty(), "no candidate, no question");
    }

    /// An English noun sense of `word` with a spelling candidate for `target`.
    fn candidate(word: &str, target: &str, pos: &str, structured: bool) -> EntrySenseRow {
        EntrySenseRow {
            sense_key: format!("{word}:{pos}"),
            lang: "en".to_owned(),
            lookup_key: word.to_owned(),
            display_form: word.to_owned(),
            pos: pos.to_owned(),
            gloss: format!("British standard spelling of {target}."),
            concept_key: format!("{word}|{pos}"),
            base_form: None,
            alternative_of: None,
            alternative_rule: None,
            spelling_candidate: Some(SpellingCandidate {
                display_form: target.to_owned(),
                match_key: target.to_owned(),
                rule: if structured {
                    "spelling-alt-of/1"
                } else {
                    "spelling-gloss/1"
                },
                structured,
            }),
        }
    }

    #[test]
    fn checks_held_targets_in_batches_of_one_thousand_pairs() {
        // 2,500 distinct missing targets, asked in three batches, each pair once.
        let mut senses: Vec<_> = (0..2_500)
            .map(|i| candidate(&format!("w{i}"), &format!("t{i}"), "noun", false))
            .collect();
        senses.push(candidate("again", "t0", "noun", false));
        // Held rows count as existing: `grey` and `gray` name each other.
        senses.push(candidate("grey", "gray", "adj", false));
        senses.push(candidate("gray", "grey", "adj", true));
        // `stored` exists in the version, as a noun only.
        senses.push(candidate("honour", "stored", "noun", true));
        senses.push(candidate("flavour", "stored", "verb", false));
        // `grey` is held as an adjective only.
        senses.push(candidate("greying", "grey", "verb", false));
        let lines = vec![Ok(SnapshotRows {
            entry_senses: senses,
            translations: Vec::new(),
        })];
        let (result, log) = run(lines, DIGEST);
        let report = result.expect("import succeeds");
        let log = log.lock().expect("log");
        let sizes: Vec<usize> = log.asked.iter().map(Vec::len).collect();
        assert_eq!(sizes, [TARGET_QUERY_PAIRS, TARGET_QUERY_PAIRS, 503]);
        assert!(
            log.asked
                .iter()
                .flatten()
                .all(|pair| pair.category != "adj"),
            "pairs held in the import are not asked"
        );
        assert_eq!(
            log.linked,
            [
                ("grey:adj".to_owned(), "gray".to_owned(), "spelling-gloss/1"),
                (
                    "gray:adj".to_owned(),
                    "grey".to_owned(),
                    "spelling-alt-of/1"
                ),
                (
                    "honour:noun".to_owned(),
                    "stored".to_owned(),
                    "spelling-alt-of/1"
                ),
            ]
        );
        assert!(report.dropped.contains(&("spelling_missing_target", 2_501)));
        assert!(report.dropped.contains(&("spelling_other_category", 2)));
        assert!(report.derived.contains(&("spelling_alt_of", 2)));
        assert!(report.derived.contains(&("spelling_gloss", 1)));
        assert_eq!(report.languages["en"].entry_senses, 2_506);
        assert!(log.committed);
    }

    #[test]
    fn held_rows_above_the_limit_stop_the_import() {
        let senses = |count: usize| {
            vec![Ok(SnapshotRows {
                entry_senses: (0..count)
                    .map(|i| candidate(&format!("w{i}"), "stored", "noun", true))
                    .collect(),
                translations: Vec::new(),
            })]
        };
        let log = Arc::new(Mutex::new(Log::default()));
        let store = FakeStore(Arc::clone(&log));
        let import = |count| {
            block_on(import_snapshot(
                &store,
                &store,
                FakeSource {
                    lines: senses(count),
                    digest: SnapshotDigest::parse_hex(DIGEST).expect("digest"),
                },
                &SourceId::parse("wiktionary-en-wiktextract").expect("source id"),
                VersionLabel::parse("2026-12-01").expect("label"),
                SnapshotDigest::parse_hex(DIGEST).expect("digest"),
                3,
            ))
        };
        import(3).expect("at the limit");
        assert!(log.lock().expect("log").committed);
        *log.lock().expect("log") = Log::default();
        let error = import(4).expect_err("above the limit");
        assert_eq!(error, ImportError::TooManyHeldRows { limit: 3 });
        assert!(error.to_string().contains("at most 3 rows"));
        let log = log.lock().expect("log");
        assert!(!log.committed);
        assert!(log.audited.is_empty());
    }

    #[test]
    fn digest_mismatch_never_commits() {
        let other = "ff".repeat(32);
        let (result, log) = run(vec![Ok(rows(2, 2))], &other);
        assert!(matches!(result, Err(ImportError::DigestMismatch { .. })));
        let log = log.lock().expect("log");
        assert!(!log.committed);
        assert!(log.audited.is_empty());
    }

    #[test]
    fn malformed_line_never_commits() {
        let lines = vec![
            Ok(rows(2, 2)),
            Err(SnapshotError("snapshot line 2: malformed".to_owned())),
        ];
        let (result, log) = run(lines, DIGEST);
        assert!(matches!(result, Err(ImportError::Snapshot(_))));
        let log = log.lock().expect("log");
        assert!(!log.committed);
        assert!(log.audited.is_empty());
    }

    #[test]
    fn rejects_invalid_digest_and_label() {
        assert_eq!(
            SnapshotDigest::parse_hex("abc"),
            Err(ImportError::InvalidDigest)
        );
        assert_eq!(
            SnapshotDigest::parse_hex(&"zz".repeat(32)),
            Err(ImportError::InvalidDigest)
        );
        assert_eq!(
            VersionLabel::parse(""),
            Err(ImportError::InvalidVersionLabel)
        );
        assert_eq!(
            VersionLabel::parse(&"a".repeat(129)),
            Err(ImportError::InvalidVersionLabel)
        );
    }
}
