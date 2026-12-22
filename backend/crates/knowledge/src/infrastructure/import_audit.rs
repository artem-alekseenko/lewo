//! Operator import and activation audit records (FR-025).
//!
//! `knowledge` has no audit table and the import role has no audit grant
//! (data-model.md, migration 6004), so the record is one JSON line on the
//! operator's audit stream. It holds identifiers, the digest and counts only,
//! never dictionary or typed text.

use std::io::Write;
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use crate::application::activate_version::{Activation, ActivationAuditLog};
use crate::application::import_frequency::{FrequencyAuditLog, FrequencyImport, FrequencyOutcome};
use crate::application::import_snapshot::{AuditError, ImportAuditLog, ImportReport};
use crate::domain::provenance::SourceId;

/// Writes one JSON line per committed import or activation.
pub struct JsonLinesImportAudit<W: Write + Send> {
    out: Mutex<W>,
}

impl<W: Write + Send> JsonLinesImportAudit<W> {
    pub const fn new(out: W) -> Self {
        Self {
            out: Mutex::new(out),
        }
    }

    /// Returns the underlying writer.
    pub fn into_inner(self) -> W {
        self.out
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<W: Write + Send> ImportAuditLog for JsonLinesImportAudit<W> {
    fn record_import(&self, source_id: &SourceId, report: &ImportReport) -> Result<(), AuditError> {
        let languages: Map<String, Value> = report
            .languages
            .iter()
            .map(|(lang, counts)| {
                let value = json!({
                    "entry_senses": counts.entry_senses,
                    "translations": counts.translations,
                });
                (lang.clone(), value)
            })
            .collect();
        let record = json!({
            "audit": "knowledge_snapshot_import",
            "source_id": source_id.as_str(),
            "source_version_id": uuid_text(report.source_version_id.as_bytes()),
            "version_label": report.version_label.as_str(),
            "file_digest_sha256": report.file_digest.to_hex(),
            "imported_at_unix_micros": report.imported_at.as_unix_micros(),
            "lines": report.lines,
            "languages": languages,
        });
        self.write_line(&record)
    }
}

impl<W: Write + Send> ActivationAuditLog for JsonLinesImportAudit<W> {
    fn record_activation(
        &self,
        source_id: &SourceId,
        activation: &Activation,
    ) -> Result<(), AuditError> {
        let superseded = activation.superseded.as_ref();
        let record = json!({
            "audit": "knowledge_version_activation",
            "source_id": source_id.as_str(),
            "source_version_id": uuid_text(activation.source_version_id.as_bytes()),
            "version_label": activation.version_label.as_str(),
            "activated_at_unix_micros": activation.activated_at.as_unix_micros(),
            "superseded_source_version_id":
                superseded.map(|version| uuid_text(version.source_version_id.as_bytes())),
            "superseded_version_label": superseded.map(|version| version.version_label.as_str()),
            "superseded_delete_after_unix_micros":
                superseded.map(|version| version.delete_after.as_unix_micros()),
        });
        self.write_line(&record)
    }
}

/// Feature 020: source, version, digest, counts and duration; no typed text.
impl<W: Write + Send> FrequencyAuditLog for JsonLinesImportAudit<W> {
    fn record_frequency_import(&self, report: &FrequencyImport) -> Result<(), AuditError> {
        let (outcome, rows, builds_deleted) = match report.outcome {
            FrequencyOutcome::Unchanged => ("unchanged", None, None),
            FrequencyOutcome::Loaded(stored) => {
                ("loaded", Some(stored.rows), Some(stored.builds_deleted))
            }
        };
        let record = json!({
            "audit": "knowledge_frequency_import",
            "source_id": report.source.as_str(),
            "version_label": report.version_label.as_str(),
            "file_digest_sha256": report.file_digest.to_hex(),
            "outcome": outcome,
            "records": report.records,
            "skipped": report.skipped,
            "rows": rows,
            "builds_deleted": builds_deleted,
            "duration_ms": u64::try_from(report.duration.as_millis()).unwrap_or(u64::MAX),
        });
        self.write_line(&record)
    }
}

impl<W: Write + Send> JsonLinesImportAudit<W> {
    fn write_line(&self, record: &Value) -> Result<(), AuditError> {
        let mut out = self
            .out
            .lock()
            .map_err(|_| AuditError("audit writer poisoned".to_owned()))?;
        writeln!(out, "{record}")
            .and_then(|()| out.flush())
            .map_err(|error| AuditError(error.to_string()))
    }
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use shared_kernel::ServerInstant;

    use super::JsonLinesImportAudit;
    use crate::application::activate_version::{Activation, ActivationAuditLog, SupersededVersion};
    use crate::application::import_snapshot::{
        ImportAuditLog, ImportReport, LanguageCountMap, LanguageCounts, SnapshotDigest,
        VersionLabel,
    };
    use crate::domain::provenance::{SourceId, SourceVersionId};

    #[test]
    fn writes_one_json_line_without_dictionary_text() {
        let mut languages = LanguageCountMap::new();
        languages.insert(
            "ru".to_owned(),
            LanguageCounts {
                entry_senses: 0,
                translations: 2,
            },
        );
        let report = ImportReport {
            source_version_id: SourceVersionId::from_bytes([0xab; 16]),
            version_label: VersionLabel::parse("v1").expect("label"),
            file_digest: SnapshotDigest::parse_hex(&"0f".repeat(32)).expect("digest"),
            imported_at: ServerInstant::from_unix_micros(5),
            lines: 3,
            batches: 1,
            languages,
            dropped: Vec::new(),
            derived: Vec::new(),
        };
        let audit = JsonLinesImportAudit::new(Vec::new());
        audit
            .record_import(
                &SourceId::parse("wiktionary-en-wiktextract").expect("id"),
                &report,
            )
            .expect("audit written");
        let text = String::from_utf8(audit.into_inner()).expect("utf-8");
        assert_eq!(text.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["audit"], "knowledge_snapshot_import");
        assert_eq!(
            value["source_version_id"],
            "abababab-abab-abab-abab-abababababab"
        );
        assert_eq!(value["languages"]["ru"]["translations"], 2);
    }

    #[test]
    fn writes_activation_with_superseded_deadline() {
        let activation = Activation {
            source_version_id: SourceVersionId::from_bytes([0x02; 16]),
            version_label: VersionLabel::parse("v2").expect("label"),
            activated_at: ServerInstant::from_unix_micros(7),
            superseded: Some(SupersededVersion {
                source_version_id: SourceVersionId::from_bytes([0x01; 16]),
                version_label: VersionLabel::parse("v1").expect("label"),
                delete_after: ServerInstant::from_unix_micros(9),
            }),
        };
        let audit = JsonLinesImportAudit::new(Vec::new());
        audit
            .record_activation(
                &SourceId::parse("wiktionary-en-wiktextract").expect("id"),
                &activation,
            )
            .expect("audit written");
        let text = String::from_utf8(audit.into_inner()).expect("utf-8");
        assert_eq!(text.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["audit"], "knowledge_version_activation");
        assert_eq!(value["version_label"], "v2");
        assert_eq!(value["superseded_version_label"], "v1");
        assert_eq!(value["superseded_delete_after_unix_micros"], 9);
    }
}
