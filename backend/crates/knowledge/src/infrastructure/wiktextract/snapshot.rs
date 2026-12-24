//! Wiktextract adapter of the `SnapshotSource` port: reads and maps one line at a
//! time with `wiktextract-mapping/5` (FR-015, FR-017).

use std::io::Read;

use super::mapping::{L0Translation, MappingCounts, SerbianRows};
use super::reader::SnapshotReader;
use super::spelling::{SPELLING_ALT_OF_RULE, SpellingTarget};
use crate::application::import_snapshot::{
    EntrySenseRow, SnapshotDigest, SnapshotError, SnapshotRows, SnapshotSource, SnapshotSummary,
    SpellingCandidate, TranslationRow,
};

/// A gzip Wiktextract snapshot mapped to L0 rows. Serbian rows come after the last
/// line, once every line has been seen: ekavian pairs are decided over the whole
/// snapshot before derived Latin rows are made (feature 021 FR-001, research R4).
pub struct WiktextractSnapshot<R: Read> {
    reader: SnapshotReader<R>,
    counts: MappingCounts,
    /// `None` once the Serbian rows were returned.
    serbian: Option<SerbianRows>,
}

impl<R: Read> WiktextractSnapshot<R> {
    /// Wraps the compressed source, for example an opened `.jsonl.gz` file.
    pub fn new(compressed: R) -> Self {
        Self {
            reader: SnapshotReader::new(compressed),
            counts: MappingCounts::default(),
            serbian: Some(SerbianRows::default()),
        }
    }
}

/// The import checks the target against the whole file (feature 027 FR-003).
fn spelling_candidate(target: SpellingTarget) -> SpellingCandidate {
    SpellingCandidate {
        structured: target.rule == SPELLING_ALT_OF_RULE,
        display_form: target.display_form,
        match_key: target.match_key,
        rule: target.rule,
    }
}

fn translation_row(row: L0Translation) -> TranslationRow {
    TranslationRow {
        concept_key: row.concept_key,
        lang: row.lang.to_owned(),
        lookup_key: row.lookup_key,
        search_key: row.search_key,
        display_form: row.display_form,
        position: i32::try_from(row.position).unwrap_or(i32::MAX),
        variant_tags: row.variant_tags.iter().map(|&t| t.to_owned()).collect(),
        derivation: row.derivation.map(str::to_owned),
        derived_from: row.derived_from,
    }
}

impl<R: Read> SnapshotSource for WiktextractSnapshot<R> {
    fn next_rows(&mut self) -> Result<Option<SnapshotRows>, SnapshotError> {
        let Some(line) = self
            .reader
            .next_line()
            .map_err(|error| SnapshotError(error.to_string()))?
        else {
            let Some(serbian) = self.serbian.take() else {
                return Ok(None);
            };
            let translations = serbian.release(&mut self.counts);
            return Ok(Some(SnapshotRows {
                entry_senses: Vec::new(),
                translations: translations.into_iter().map(translation_row).collect(),
            }));
        };
        let line_number = self.counts.lines + 1;
        let mapped =
            self.serbian
                .get_or_insert_default()
                .map_line(line_number, &line, &mut self.counts);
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
                    alternative_of: row.alternative_of,
                    alternative_rule: row.alternative_rule,
                    spelling_candidate: row.spelling_candidate.map(spelling_candidate),
                })
                .collect(),
            translations: mapped
                .translations
                .into_iter()
                .map(translation_row)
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
                ("spelling_malformed_link", c.spelling_malformed_link),
                ("spelling_ambiguous_link", c.spelling_ambiguous_link),
                ("spelling_unsupported_ending", c.spelling_unsupported_ending),
                ("spelling_target_mismatch", c.spelling_target_mismatch),
                ("spelling_oxford_form", c.spelling_oxford_form),
                ("spelling_refused_tag", c.spelling_refused_tag),
                ("spelling_same_word", c.spelling_same_word),
            ],
            derived: vec![("sr_derived_latin", c.sr_derived_latin)],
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
    use crate::application::import_snapshot::{SnapshotSource, SnapshotSummary, TranslationRow};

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

    /// Rows and the summary of a snapshot read to its end.
    fn read_all(lines: &[&str]) -> (Vec<TranslationRow>, SnapshotSummary) {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        for line in lines {
            encoder.write_all(line.as_bytes()).expect("write");
            encoder.write_all(b"\n").expect("write");
        }
        let compressed = encoder.finish().expect("gzip");
        let mut snapshot = WiktextractSnapshot::new(compressed.as_slice());
        let mut translations = Vec::new();
        while let Some(rows) = snapshot.next_rows().expect("line") {
            translations.extend(rows.translations);
        }
        (translations, snapshot.finish().expect("digest"))
    }

    #[test]
    fn derives_latin_only_for_meanings_no_line_lists_in_latin() {
        // Feature 020 FR-008, FR-009: lines that share a meaning decide together.
        let water_cyrillic = r#"{"word":"water","lang_code":"en","pos":"noun","senses":[{"glosses":["liquid"]}],"translations":[{"code":"sh","word":"вода","tags":["Cyrillic"]}]}"#;
        let water_latin = r#"{"word":"water","lang_code":"en","pos":"noun","senses":[{"glosses":["liquid"]}],"translations":[{"code":"sh","word":"voda","tags":["Latin"]}]}"#;
        let life = r#"{"word":"life","lang_code":"en","pos":"noun","senses":[{"glosses":["being alive"]}],"translations":[{"code":"sh","word":"живот","tags":["Cyrillic"]}]}"#;
        for lines in [
            [water_cyrillic, water_latin, life, life],
            [water_latin, life, water_cyrillic, life],
        ] {
            let (translations, summary) = read_all(&lines);
            let rows: Vec<_> = translations
                .iter()
                .filter(|t| t.lang == "sr-Latn")
                .map(|t| (t.display_form.as_str(), t.derivation.as_deref()))
                .collect();
            assert_eq!(
                rows,
                [("voda", None), ("život", Some("sr-cyrl-latn/1"))],
                "{lines:?}"
            );
            assert_eq!(summary.derived, [("sr_derived_latin", 1)], "{lines:?}");
        }
    }

    #[test]
    fn drops_ekavian_pairs_listed_on_other_lines() {
        // Feature 021 FR-001: `mleko` on a later line drops `млијеко` of the same
        // meaning, compared in Latin letters, and the report counts the pair.
        let milk = |translation: &str| {
            format!(
                r#"{{"word":"milk","lang_code":"en","pos":"noun","senses":[{{"glosses":["liquid"]}}],"translations":[{translation}]}}"#
            )
        };
        let ijekavian = milk(r#"{"code":"sh","word":"млијеко","tags":["Cyrillic"]}"#);
        let ekavian = milk(r#"{"code":"sh","word":"mleko"}"#);
        let (translations, summary) = read_all(&[&ijekavian, &ekavian]);
        let rows: Vec<_> = translations
            .iter()
            .map(|t| (t.lang.as_str(), t.display_form.as_str()))
            .collect();
        assert_eq!(rows, [("sr-Latn", "mleko")]);
        assert!(summary.dropped.contains(&("sr_ekavian_pair", 1)));
        assert_eq!(summary.derived, [("sr_derived_latin", 0)]);
    }
}
