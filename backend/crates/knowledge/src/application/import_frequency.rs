//! Operator use case `import_frequency` (feature 020 FR-010, data-model.md
//! "Retention" and "Locks", research.md R8, FM-001).
//!
//! One source file is loaded in one unit of work that holds the advisory lock
//! `knowledge.frequency`. The file is always read to the end and its digest
//! compared with the operator-pinned one:
//!
//! - a digest unlike the pinned one drops the unit of work, so the old rows stay;
//! - a pinned digest equal to the stored one changes nothing (`unchanged`);
//! - otherwise the rows of that source are replaced and every queue build is
//!   deleted in the same unit of work.
//!
//! Keys are English search keys of `lexeme-normalization/2`. A form that has no
//! key under that rule (too long, a control character) is skipped and counted.
//! One audit line names source, version, digest, counts and duration.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::application::import_snapshot::{AuditError, SnapshotDigest, VersionLabel};
use crate::domain::frequency::Zipf;
use crate::domain::normalization::normalize;

/// Rows per storage batch.
pub const FREQUENCY_BATCH_ROWS: usize = 10_000;

/// Language whose rule gives the keys of both sources.
const ENGLISH: &str = "en";

/// A frequency source of feature ADR 0001 with its licence and notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencySource {
    /// Wordfreq 3.1.1, English list `large`.
    WordfreqEn,
    /// WordNet 3.0 sense counts and definitions.
    Wordnet3,
}

impl FrequencySource {
    /// Parses the `--source` value of the operator command.
    pub fn parse(value: &str) -> Result<Self, FrequencyImportError> {
        match value {
            "wordfreq-en" => Ok(Self::WordfreqEn),
            "wordnet-3" => Ok(Self::Wordnet3),
            _ => Err(FrequencyImportError::UnknownSource),
        }
    }

    /// The `source_id` of `frequency_sources`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WordfreqEn => "wordfreq-en",
            Self::Wordnet3 => "wordnet-3",
        }
    }

    #[must_use]
    pub const fn source_name(self) -> &'static str {
        match self {
            Self::WordfreqEn => "Wordfreq",
            Self::Wordnet3 => "WordNet",
        }
    }

    #[must_use]
    pub const fn licence_spdx(self) -> &'static str {
        match self {
            Self::WordfreqEn => "CC-BY-SA-4.0",
            Self::Wordnet3 => "LicenseRef-WordNet-3.0",
        }
    }

    #[must_use]
    pub const fn licence_url(self) -> &'static str {
        match self {
            Self::WordfreqEn => "https://creativecommons.org/licenses/by-sa/4.0/",
            Self::Wordnet3 => "https://wordnet.princeton.edu/license-and-commercial-use",
        }
    }

    /// How LEWO changed the data (feature ADR 0001 item 6).
    #[must_use]
    pub const fn change_notice(self) -> &'static str {
        match self {
            Self::WordfreqEn => {
                "Zipf values of the English list large; words keyed by LEWO search keys."
            }
            Self::Wordnet3 => {
                "Sense counts and definitions of WordNet 3.0; words keyed by LEWO search keys."
            }
        }
    }
}

/// One record of a source file, before its key is derived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrequencyRecord {
    /// A Wordfreq form with its Zipf value.
    Form { form: String, zipf: Zipf },
    /// A WordNet sense of `word`.
    Sense {
        sense_key: String,
        word: String,
        /// WordNet part of speech: `n`, `v`, `a`, `s` or `r`.
        pos: String,
        gloss: String,
        /// SemCor count; `None` when not counted.
        tag_count: Option<u32>,
    },
}

/// The source file could not be read: an I/O error or a bad record (FM-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrequencyFileError(pub String);

/// Streaming reader of one source file.
pub trait FrequencyFile {
    /// The next record, or `None` after the last one.
    fn next_record(&mut self) -> Result<Option<FrequencyRecord>, FrequencyFileError>;

    /// Reads the rest of the file and returns the digest of its bytes.
    fn finish(self) -> Result<SnapshotDigest, FrequencyFileError>;
}

/// One `form_frequencies` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormFrequencyRow {
    pub lookup_key: String,
    pub zipf: Zipf,
}

/// One `sense_counts` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenseCountRow {
    pub sense_key: String,
    pub lookup_key: String,
    pub pos: String,
    pub gloss: String,
    pub tag_count: Option<u32>,
}

/// What a committed replacement stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredSource {
    /// Rows of the source after the replacement.
    pub rows: u64,
    /// Queue builds deleted with the old rows.
    pub builds_deleted: u64,
}

/// Storage failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyStoreError {
    /// A row violates a table constraint.
    RowRejected,
    Unavailable,
}

/// Opens the unit of work of one frequency import.
#[async_trait]
pub trait FrequencyStore: Send + Sync {
    /// Starts a unit of work that holds the lock `knowledge.frequency`.
    async fn begin(
        &self,
        source: FrequencySource,
    ) -> Result<Box<dyn FrequencySession>, FrequencyStoreError>;
}

/// Unit of work of one frequency import. Dropping it without
/// [`commit`](Self::commit) discards every change.
#[async_trait]
pub trait FrequencySession: Send {
    /// Digest of the stored file of the source, read under the lock.
    fn stored_digest(&self) -> Option<SnapshotDigest>;

    /// Deletes the rows of the source and writes its new source row.
    async fn replace_source(
        &mut self,
        label: &VersionLabel,
        digest: &SnapshotDigest,
    ) -> Result<(), FrequencyStoreError>;

    /// Stores Wordfreq rows; a key stored by an earlier batch keeps the higher value.
    async fn insert_forms(&mut self, rows: &[FormFrequencyRow]) -> Result<(), FrequencyStoreError>;

    async fn insert_senses(&mut self, rows: &[SenseCountRow]) -> Result<(), FrequencyStoreError>;

    /// Deletes every queue build and commits.
    async fn commit(self: Box<Self>) -> Result<StoredSource, FrequencyStoreError>;
}

/// Writes the audit line of a finished frequency import.
pub trait FrequencyAuditLog: Send + Sync {
    fn record_frequency_import(&self, report: &FrequencyImport) -> Result<(), AuditError>;
}

/// What an import did to the stored source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyOutcome {
    /// The file has the stored digest; nothing changed.
    Unchanged,
    /// The source was replaced by the file.
    Loaded(StoredSource),
}

/// Result of a finished import, used for the operator report and audit line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrequencyImport {
    pub source: FrequencySource,
    pub version_label: VersionLabel,
    pub file_digest: SnapshotDigest,
    pub outcome: FrequencyOutcome,
    /// Records read from the file.
    pub records: u64,
    /// Records without a search key.
    pub skipped: u64,
    pub duration: Duration,
}

/// Why a frequency import failed. Every variant except `Audit` changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrequencyImportError {
    UnknownSource,
    File(FrequencyFileError),
    /// A record of the other source's kind.
    WrongRecord,
    DigestMismatch {
        expected: SnapshotDigest,
        actual: SnapshotDigest,
    },
    Store(FrequencyStoreError),
    /// The import finished but its audit line could not be written.
    Audit(AuditError),
}

impl fmt::Display for FrequencyImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSource => write!(f, "source must be wordfreq-en or wordnet-3"),
            Self::File(FrequencyFileError(message)) => write!(f, "{message}"),
            Self::WrongRecord => write!(f, "file does not belong to the source"),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "file digest {} does not match the expected {}",
                actual.to_hex(),
                expected.to_hex()
            ),
            Self::Store(FrequencyStoreError::RowRejected) => {
                write!(f, "a frequency row violates a table constraint")
            }
            Self::Store(FrequencyStoreError::Unavailable) => write!(f, "database unavailable"),
            Self::Audit(error) => write!(f, "import finished but audit record failed: {}", error.0),
        }
    }
}

impl std::error::Error for FrequencyImportError {}

impl From<FrequencyFileError> for FrequencyImportError {
    fn from(error: FrequencyFileError) -> Self {
        Self::File(error)
    }
}

impl From<FrequencyStoreError> for FrequencyImportError {
    fn from(error: FrequencyStoreError) -> Self {
        Self::Store(error)
    }
}

/// Rows waiting for the next batch. Forms are kept per key with the highest value.
#[derive(Default)]
struct Batch {
    forms: BTreeMap<String, Zipf>,
    senses: Vec<SenseCountRow>,
}

impl Batch {
    fn len(&self) -> usize {
        self.forms.len() + self.senses.len()
    }
}

/// Imports one source file (FR-010).
pub async fn import_frequency<F: FrequencyFile>(
    store: &dyn FrequencyStore,
    audit: &dyn FrequencyAuditLog,
    mut file: F,
    source: FrequencySource,
    label: VersionLabel,
    expected_digest: SnapshotDigest,
) -> Result<FrequencyImport, FrequencyImportError> {
    let started = Instant::now();
    let mut session = store.begin(source).await?;
    let unchanged = session.stored_digest() == Some(expected_digest);
    if !unchanged {
        session.replace_source(&label, &expected_digest).await?;
    }

    let mut records = 0;
    let mut skipped = 0;
    let mut batch = Batch::default();
    while let Some(record) = file.next_record()? {
        records += 1;
        if !add_record(source, record, &mut batch)? {
            skipped += 1;
        }
        if batch.len() >= FREQUENCY_BATCH_ROWS {
            flush(&mut *session, &mut batch, unchanged).await?;
        }
    }
    flush(&mut *session, &mut batch, unchanged).await?;

    let actual = file.finish()?;
    if actual != expected_digest {
        return Err(FrequencyImportError::DigestMismatch {
            expected: expected_digest,
            actual,
        });
    }
    let outcome = if unchanged {
        FrequencyOutcome::Unchanged
    } else {
        FrequencyOutcome::Loaded(session.commit().await?)
    };

    let report = FrequencyImport {
        source,
        version_label: label,
        file_digest: actual,
        outcome,
        records,
        skipped,
        duration: started.elapsed(),
    };
    audit
        .record_frequency_import(&report)
        .map_err(FrequencyImportError::Audit)?;
    Ok(report)
}

/// Adds the row of `record` to `batch`; `false` when the record has no search key.
fn add_record(
    source: FrequencySource,
    record: FrequencyRecord,
    batch: &mut Batch,
) -> Result<bool, FrequencyImportError> {
    match (source, record) {
        (FrequencySource::WordfreqEn, FrequencyRecord::Form { form, zipf }) => {
            let Ok(normalized) = normalize(ENGLISH, &form) else {
                return Ok(false);
            };
            let stored = batch
                .forms
                .entry(normalized.key().to_owned())
                .or_insert(zipf);
            *stored = (*stored).max(zipf);
            Ok(true)
        }
        (
            FrequencySource::Wordnet3,
            FrequencyRecord::Sense {
                sense_key,
                word,
                pos,
                gloss,
                tag_count,
            },
        ) => {
            let Ok(normalized) = normalize(ENGLISH, &word) else {
                return Ok(false);
            };
            batch.senses.push(SenseCountRow {
                sense_key,
                lookup_key: normalized.key().to_owned(),
                pos,
                gloss,
                tag_count,
            });
            Ok(true)
        }
        _ => Err(FrequencyImportError::WrongRecord),
    }
}

/// Stores and clears the batch; an unchanged source only clears it.
async fn flush(
    session: &mut dyn FrequencySession,
    batch: &mut Batch,
    unchanged: bool,
) -> Result<(), FrequencyStoreError> {
    let Batch { forms, senses } = std::mem::take(batch);
    if unchanged {
        return Ok(());
    }
    if !forms.is_empty() {
        let rows: Vec<FormFrequencyRow> = forms
            .into_iter()
            .map(|(lookup_key, zipf)| FormFrequencyRow { lookup_key, zipf })
            .collect();
        session.insert_forms(&rows).await?;
    }
    if !senses.is_empty() {
        session.insert_senses(&senses).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;

    use super::{
        AuditError, FormFrequencyRow, FrequencyAuditLog, FrequencyFile, FrequencyFileError,
        FrequencyImport, FrequencyImportError, FrequencyOutcome, FrequencyRecord, FrequencySession,
        FrequencySource, FrequencyStore, FrequencyStoreError, SenseCountRow, SnapshotDigest,
        StoredSource, VersionLabel, import_frequency,
    };
    use crate::domain::frequency::Zipf;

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
        stored: Option<SnapshotDigest>,
        replaced: bool,
        forms: Vec<FormFrequencyRow>,
        committed: bool,
        audited: usize,
    }

    struct Fake(Arc<Mutex<Log>>);

    #[async_trait]
    impl FrequencyStore for Fake {
        async fn begin(
            &self,
            _: FrequencySource,
        ) -> Result<Box<dyn FrequencySession>, FrequencyStoreError> {
            Ok(Box::new(Fake(Arc::clone(&self.0))))
        }
    }

    #[async_trait]
    impl FrequencySession for Fake {
        fn stored_digest(&self) -> Option<SnapshotDigest> {
            self.0.lock().expect("log").stored
        }

        async fn replace_source(
            &mut self,
            _: &VersionLabel,
            _: &SnapshotDigest,
        ) -> Result<(), FrequencyStoreError> {
            self.0.lock().expect("log").replaced = true;
            Ok(())
        }

        async fn insert_forms(
            &mut self,
            rows: &[FormFrequencyRow],
        ) -> Result<(), FrequencyStoreError> {
            self.0.lock().expect("log").forms.extend_from_slice(rows);
            Ok(())
        }

        async fn insert_senses(&mut self, _: &[SenseCountRow]) -> Result<(), FrequencyStoreError> {
            Ok(())
        }

        async fn commit(self: Box<Self>) -> Result<StoredSource, FrequencyStoreError> {
            self.0.lock().expect("log").committed = true;
            Ok(StoredSource {
                rows: 1,
                builds_deleted: 2,
            })
        }
    }

    impl FrequencyAuditLog for Fake {
        fn record_frequency_import(&self, _: &FrequencyImport) -> Result<(), AuditError> {
            self.0.lock().expect("log").audited += 1;
            Ok(())
        }
    }

    struct Forms(Vec<FrequencyRecord>, SnapshotDigest);

    impl FrequencyFile for Forms {
        fn next_record(&mut self) -> Result<Option<FrequencyRecord>, FrequencyFileError> {
            Ok((!self.0.is_empty()).then(|| self.0.remove(0)))
        }

        fn finish(self) -> Result<SnapshotDigest, FrequencyFileError> {
            Ok(self.1)
        }
    }

    fn digest(byte: &str) -> SnapshotDigest {
        SnapshotDigest::parse_hex(&byte.repeat(32)).expect("digest")
    }

    fn form(form: &str, hundredths: u16) -> FrequencyRecord {
        FrequencyRecord::Form {
            form: form.to_owned(),
            zipf: Zipf::from_hundredths(hundredths).expect("zipf"),
        }
    }

    fn run(
        stored: Option<SnapshotDigest>,
        file: SnapshotDigest,
    ) -> (
        Result<FrequencyImport, FrequencyImportError>,
        Arc<Mutex<Log>>,
    ) {
        let log = Arc::new(Mutex::new(Log {
            stored,
            ..Log::default()
        }));
        let fake = Fake(Arc::clone(&log));
        let records = vec![
            form("The", 700),
            form("the", 750),
            form(&"x".repeat(101), 300),
        ];
        let result = block_on(import_frequency(
            &fake,
            &fake,
            Forms(records, file),
            FrequencySource::WordfreqEn,
            VersionLabel::parse("3.1.1").expect("label"),
            digest("aa"),
        ));
        (result, log)
    }

    #[test]
    fn a_new_digest_replaces_the_source_with_the_highest_value_per_key() {
        let (result, log) = run(Some(digest("bb")), digest("aa"));
        let report = result.expect("import");
        assert_eq!(
            report.outcome,
            FrequencyOutcome::Loaded(StoredSource {
                rows: 1,
                builds_deleted: 2
            })
        );
        assert_eq!((report.records, report.skipped), (3, 1));
        let log = log.lock().expect("log");
        assert!(log.replaced && log.committed);
        assert_eq!(log.audited, 1);
        assert_eq!(log.forms.len(), 1);
        assert_eq!(log.forms[0].lookup_key, "the");
        assert_eq!(log.forms[0].zipf.to_string(), "7.50");
    }

    #[test]
    fn the_stored_digest_writes_nothing() {
        let (result, log) = run(Some(digest("aa")), digest("aa"));
        assert_eq!(result.expect("import").outcome, FrequencyOutcome::Unchanged);
        let log = log.lock().expect("log");
        assert!(!log.replaced && !log.committed && log.forms.is_empty());
        assert_eq!(log.audited, 1);
    }

    #[test]
    fn a_digest_unlike_the_pinned_one_never_commits() {
        let (result, log) = run(None, digest("cc"));
        assert!(matches!(
            result,
            Err(FrequencyImportError::DigestMismatch { .. })
        ));
        let log = log.lock().expect("log");
        assert!(!log.committed);
        assert_eq!(log.audited, 0);
    }

    #[test]
    fn parses_only_the_two_sources() {
        assert_eq!(
            FrequencySource::parse("wordnet-3"),
            Ok(FrequencySource::Wordnet3)
        );
        assert_eq!(
            FrequencySource::parse("subtlex"),
            Err(FrequencyImportError::UnknownSource)
        );
    }
}
