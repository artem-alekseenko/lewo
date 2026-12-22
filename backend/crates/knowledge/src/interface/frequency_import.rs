//! Module-owned construction boundary for the operator commands `frequency`,
//! `rank` and `queue` (feature 020 contracts/README.md "Operator command").
//!
//! Cross-crate composition supplies a prepared `lewo_knowledge_import` pool and the
//! compressed source file without importing this module's private infrastructure
//! namespace.

use std::io::{Read, Write};

use sqlx::PgPool;

use crate::application::build_queue::{
    QueueBuild, QueueBuildError, QueueEntry, QueueReadError, build_queue,
};
use crate::application::import_frequency::{
    FrequencyFileError, FrequencyImport, FrequencyImportError, FrequencySource, import_frequency,
};
use crate::application::import_snapshot::{SnapshotDigest, VersionLabel};
use crate::infrastructure::frequency_files::{WordfreqReader, WordnetRecords, read_wordnet};
use crate::infrastructure::frequency_store::{PgFrequencyStore, PgQueueStore};
use crate::infrastructure::import_audit::JsonLinesImportAudit;

/// Frequency import and queue facade with private adapter construction.
#[derive(Debug, Clone)]
pub struct FrequencyImportRuntime {
    sources: PgFrequencyStore,
    queue: PgQueueStore,
}

impl FrequencyImportRuntime {
    /// Construct the facade from a prepared import-capability pool.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self {
            sources: PgFrequencyStore::new(pool.clone()),
            queue: PgQueueStore::new(pool),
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
}
