//! Module-owned construction boundary for the operator commands `frequency`,
//! `rank`, `queue` and `coverage` (feature 020 contracts/README.md "Operator
//! command").
//!
//! Cross-crate composition supplies a prepared `lewo_knowledge_import` pool and the
//! compressed source file without importing this module's private infrastructure
//! namespace.

use std::fmt;
use std::io::{Read, Write};

use sqlx::PgPool;

use crate::application::build_queue::{
    QueueBuild, QueueBuildError, QueueEntry, QueueReadError, build_queue,
};
use crate::application::coverage::{CoverageReport, coverage_report, report_languages};
use crate::application::import_frequency::{
    FrequencyFileError, FrequencyImport, FrequencyImportError, FrequencySource, import_frequency,
};
use crate::application::import_snapshot::{SnapshotDigest, VersionLabel};
use crate::domain::DomainError;
use crate::domain::language::LanguageCatalogue;
use crate::infrastructure::coverage_store::PgCoverageStore;
use crate::infrastructure::frequency_files::{WordfreqReader, WordnetRecords, read_wordnet};
use crate::infrastructure::frequency_store::{PgFrequencyStore, PgQueueStore};
use crate::infrastructure::import_audit::JsonLinesImportAudit;
use crate::infrastructure::wiktionary_source::wiktionary_declaration;

/// Why the coverage report cannot be counted.
#[derive(Debug)]
pub enum CoverageReadError {
    /// A language of the dictionary declaration is not a catalogue option.
    Languages(DomainError),
    /// No current build exists, or the store failed.
    Read(QueueReadError),
}

impl fmt::Display for CoverageReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Languages(error) => write!(f, "dictionary languages: {error}"),
            Self::Read(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CoverageReadError {}

/// Frequency import, queue and coverage facade with private adapter construction.
#[derive(Debug, Clone)]
pub struct FrequencyImportRuntime {
    sources: PgFrequencyStore,
    queue: PgQueueStore,
    coverage: PgCoverageStore,
}

impl FrequencyImportRuntime {
    /// Construct the facade from a prepared import-capability pool.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self {
            sources: PgFrequencyStore::new(pool.clone()),
            queue: PgQueueStore::new(pool.clone()),
            coverage: PgCoverageStore::new(pool),
        }
    }

    /// Loads one gzip source file of `source` and writes its audit record as one
    /// JSON line to `audit_out` (FR-010).
    pub async fn import_source<R: Read, W: Write + Send>(
        &self,
        source: FrequencySource,
        compressed: R,
        label: VersionLabel,
        expected_digest: SnapshotDigest,
        audit_out: W,
    ) -> Result<FrequencyImport, FrequencyImportError> {
        let audit = JsonLinesImportAudit::new(audit_out);
        let file_error = |error: &dyn std::fmt::Display| {
            FrequencyImportError::File(FrequencyFileError(error.to_string()))
        };
        match source {
            FrequencySource::WordfreqEn => {
                let file = WordfreqReader::new(compressed).map_err(|error| file_error(&error))?;
                import_frequency(&self.sources, &audit, file, source, label, expected_digest).await
            }
            FrequencySource::Wordnet3 => {
                let file = WordnetRecords::from(
                    read_wordnet(compressed).map_err(|error| file_error(&error))?,
                );
                import_frequency(&self.sources, &audit, file, source, label, expected_digest).await
            }
        }
    }

    /// Builds the queue and meaning ranks of the active dictionary version
    /// (FR-011..015, FR-017, FR-018).
    pub async fn build_queue(&self) -> Result<QueueBuild, QueueBuildError> {
        build_queue(&self.queue).await
    }

    /// The first `limit` units of the current build, or why none is current (FR-017).
    pub async fn read_queue(&self, limit: u32) -> Result<Vec<QueueEntry>, QueueReadError> {
        self.queue.read_queue(limit).await
    }

    /// The coverage report of data-model.md for the first N units of the current
    /// build, for each N of `tops`, from one read. The report languages are those
    /// of the dictionary declaration, which declares the catalogue tags `languages`,
    /// that `catalogue` lists (FR-019).
    pub async fn coverage(
        &self,
        tops: &[u32],
        languages: Vec<String>,
        catalogue: &dyn LanguageCatalogue,
    ) -> Result<Vec<CoverageReport>, CoverageReadError> {
        let declared = wiktionary_declaration(languages).map_err(CoverageReadError::Languages)?;
        let languages = report_languages(&declared.languages, catalogue)
            .map_err(CoverageReadError::Languages)?;
        let data = self
            .coverage
            .read_coverage(tops.iter().copied().max().unwrap_or(0), &languages)
            .await
            .map_err(CoverageReadError::Read)?;
        Ok(tops
            .iter()
            .map(|&top| coverage_report(&data, top, &languages))
            .collect())
    }
}
