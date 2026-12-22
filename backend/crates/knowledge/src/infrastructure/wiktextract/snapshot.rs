//! Wiktextract adapter of the `SnapshotSource` port: reads and maps one line at a
//! time with `wiktextract-mapping/2` (FR-015, FR-017).

use std::io::Read;

use super::mapping::{MappingCounts, map_line};
use super::reader::SnapshotReader;
use crate::application::import_snapshot::{
    EntrySenseRow, SnapshotDigest, SnapshotError, SnapshotRows, SnapshotSource, SnapshotSummary,
    TranslationRow,
};

/// A gzip Wiktextract snapshot mapped to L0 rows.
pub struct WiktextractSnapshot<R: Read> {
    reader: SnapshotReader<R>,
    counts: MappingCounts,
}

impl<R: Read> WiktextractSnapshot<R> {
    /// Wraps the compressed source, for example an opened `.jsonl.gz` file.
    pub fn new(compressed: R) -> Self {
        Self {
            reader: SnapshotReader::new(compressed),
            counts: MappingCounts::default(),
        }
    }
}

impl<R: Read> SnapshotSource for WiktextractSnapshot<R> {
    fn next_rows(&mut self) -> Result<Option<SnapshotRows>, SnapshotError> {
        let Some(line) = self
            .reader
            .next_line()
            .map_err(|error| SnapshotError(error.to_string()))?
        else {
            return Ok(None);
        };
        let mapped = map_line(self.counts.lines + 1, &line, &mut self.counts);
        Ok(Some(SnapshotRows {
            entry_senses: mapped
                .entry_senses
                .into_iter()
                .map(|row| EntrySenseRow {
                    sense_key: row.sense_key,
                    lang: row.lang.to_owned(),
                    lookup_key: row.lookup_key,
                    display_form: row.display_form,
                    pos: row.category.as_str().to_owned(),
                    gloss: row.gloss.as_str().to_owned(),
                    concept_key: row.concept_key,
                    base_form: row.base_form,
                })
                .collect(),
            translations: mapped
                .translations
                .into_iter()
                .map(|row| TranslationRow {
                    concept_key: row.concept_key,
                    lang: row.lang.to_owned(),
                    lookup_key: row.lookup_key,
                    search_key: row.search_key,
                    display_form: row.display_form,
                    position: i32::try_from(row.position).unwrap_or(i32::MAX),
                    variant_tags: row.variant_tags.iter().map(|&t| t.to_owned()).collect(),
                })
                .collect(),
        }))
    }

    fn finish(self) -> Result<SnapshotSummary, SnapshotError> {
        let hex = self
            .reader
            .finish()
            .map_err(|error| SnapshotError(error.to_string()))?;
        let digest = SnapshotDigest::parse_hex(&hex)
            .map_err(|_| SnapshotError("snapshot digest is not hexadecimal".to_owned()))?;
        let c = self.counts;
        Ok(SnapshotSummary {
            digest,
            lines: c.lines,
            dropped: vec![
                ("skipped_lines", c.skipped_lines),
                ("missing_gloss", c.missing_gloss),
                ("invalid_gloss", c.invalid_gloss),
                ("invalid_form", c.invalid_form),
                ("ambiguous_untagged", c.ambiguous_untagged),
                ("unmapped_code", c.unmapped_code),
                ("unmapped_variant", c.unmapped_variant),
                ("sr_out_of_scope_label", c.sr_out_of_scope_label),
                ("sr_ekavian_pair", c.sr_ekavian_pair),
                ("duplicates", c.duplicates),
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use sha2::{Digest as _, Sha256};

    use super::WiktextractSnapshot;
    use crate::application::import_snapshot::SnapshotSource;

    #[test]
    fn maps_lines_and_reports_the_compressed_digest() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder
            .write_all(
                br#"{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["animal"]}],"translations":[{"code":"ru","word":"sobaka"}]}
{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["animal"]
"#,
            )
            .expect("write");
        let compressed = encoder.finish().expect("gzip");
        let mut snapshot = WiktextractSnapshot::new(compressed.as_slice());
        let rows = snapshot.next_rows().expect("line 1").expect("some");
        assert_eq!(rows.entry_senses[0].pos, "noun");
        assert_eq!(rows.translations[0].lang, "ru");
        assert!(snapshot.next_rows().is_err(), "line 2 is malformed");

        let snapshot = WiktextractSnapshot::new(compressed.as_slice());
        let summary = snapshot.finish().expect("digest");
        let expected: String = Sha256::digest(&compressed)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(summary.digest.to_hex(), expected);
    }
}
