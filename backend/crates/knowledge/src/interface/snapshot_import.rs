//! Module-owned construction boundary for the operator snapshot import and version
//! activation (feature ADR 0001).
//!
//! Cross-crate composition supplies a prepared `lewo_knowledge_import` pool and the
//! compressed snapshot reader without importing this module's private infrastructure
//! namespace.

use std::io::{Read, Write};

use sqlx::PgPool;

use crate::application::activate_version::{
    Activation, ActivationError, ActivationStoreError, activate_version,
};
use crate::application::import_snapshot::{
    HELD_ROWS_LIMIT, ImportError, ImportReport, ImportStoreError, SnapshotDigest, VersionLabel,
    import_snapshot,
};
use crate::domain::provenance::SourceId;
use crate::infrastructure::import_audit::JsonLinesImportAudit;
use crate::infrastructure::l0_repository::PgL0ImportStore;
use crate::infrastructure::wiktextract::snapshot::WiktextractSnapshot;

/// Source whose Wiktextract snapshot the importer loads (ADR 0004).
pub const WIKTEXTRACT_SOURCE_ID: &str = "wiktionary-en-wiktextract";

/// Snapshot import facade with private adapter construction.
#[derive(Debug, Clone)]
pub struct SnapshotImportRuntime {
    store: PgL0ImportStore,
    held_limit: usize,
}

impl SnapshotImportRuntime {
    /// Construct the facade from a prepared import-capability pool.
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self {
            store: PgL0ImportStore::new(pool),
            held_limit: HELD_ROWS_LIMIT,
        }
    }

    /// Replaces [`HELD_ROWS_LIMIT`] with a smaller limit, for tests (feature 027
    /// FR-010).
    #[must_use]
    pub const fn with_held_limit(mut self, held_limit: usize) -> Self {
        self.held_limit = held_limit;
        self
    }

    /// Imports a gzip Wiktextract snapshot as a new `imported` version and writes
    /// its audit record as one JSON line to `audit_out`.
    pub async fn import_wiktextract<R: Read, W: Write + Send>(
        &self,
        compressed: R,
        label: VersionLabel,
        expected_digest: SnapshotDigest,
        audit_out: W,
    ) -> Result<ImportReport, ImportError> {
        let source_id = SourceId::parse(WIKTEXTRACT_SOURCE_ID)
            .map_err(|_| ImportError::Store(ImportStoreError::UnknownSource))?;
        let audit = JsonLinesImportAudit::new(audit_out);
        import_snapshot(
            &self.store,
            &audit,
            WiktextractSnapshot::new(compressed),
            &source_id,
            label,
            expected_digest,
            self.held_limit,
        )
        .await
    }

    /// Activates the imported Wiktextract version `label`, supersedes the active
    /// one and writes the audit record as one JSON line to `audit_out`.
    pub async fn activate_wiktextract<W: Write + Send>(
        &self,
        label: &VersionLabel,
        audit_out: W,
    ) -> Result<Activation, ActivationError> {
        let source_id = SourceId::parse(WIKTEXTRACT_SOURCE_ID)
            .map_err(|_| ActivationError::Store(ActivationStoreError::UnknownVersion))?;
        let audit = JsonLinesImportAudit::new(audit_out);
        activate_version(&self.store, &audit, &source_id, label).await
    }
}
