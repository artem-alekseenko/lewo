//! Coverage report (feature 020 FR-019, data-model.md "Coverage report").
//!
//! The store reads, from one snapshot of the current build and its active
//! dictionary version, the first units of the queue with their meanings and the
//! rows of those meanings in the report languages. [`coverage_report`] counts
//! every metric of data-model.md as numerator and denominator for the first N
//! of those units, so one read serves several values of N.
//!
//! - Units `U`: the first N positioned units of the current queue.
//! - Languages `T`: the dictionary declaration's languages that are catalogue
//!   options, without `en` and without a tag that has a script variant in the
//!   list ([`report_languages`]).
//! - Known meanings `M`: distinct concepts of the English senses of units in
//!   `D`, the units with an English sense.
//!
//! Also counted: cells filled only by derived `sr-Latn` rows, and listed:
//! Serbian forms of `M` with `je` that no label or pair confirms.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::DomainError;
use crate::domain::language::{LanguageCatalogue, LanguageTag};
use crate::domain::serbian::ekavian_counterparts;

/// Language of the entry senses, never a report language.
const ENGLISH: &str = "en";
/// Primary subtag of the Serbian report languages.
const SERBIAN: &str = "sr";
/// Report language whose derived rows are counted separately.
const SERBIAN_LATIN: &str = "sr-Latn";
/// Labels that confirm a Serbian form (data-model.md "Serbian rules").
const CONFIRMING_LABELS: [&str; 3] = ["Ekavian", "Serbia", "Serbian"];
/// The sequence that makes a Serbian form a candidate for "not verified".
const JE: &str = "je";

/// One positioned unit of the current queue, in queue order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageUnit {
    pub key: String,
    /// Whether the unit has an English sense in the active version.
    pub english_sense: bool,
    /// Distinct concept keys of its English senses.
    pub meanings: Vec<String>,
}

/// One stored Serbian row of a meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerbianForm {
    pub language: String,
    pub display_form: String,
    /// Rule 2 search key, in Latin letters.
    pub search_key: String,
    pub variant_tags: Vec<String>,
    /// Whether the row was derived (`sr-cyrl-latn/1`) instead of listed.
    pub derived: bool,
}

/// Rows of one meaning in the report languages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeaningRows {
    /// Report languages with a row, each with whether all its rows are derived.
    pub languages: BTreeMap<String, bool>,
    /// Whether the meaning has a `prefix_rank` in the current build.
    pub ranked: bool,
    pub serbian_forms: Vec<SerbianForm>,
}

/// What the store reads for a report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverageData {
    pub units: Vec<CoverageUnit>,
    /// Rows by concept key, for the meanings of `units`.
    pub meanings: BTreeMap<String, MeaningRows>,
}

/// A metric as numerator over denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ratio {
    pub numerator: u64,
    pub denominator: u64,
}

/// The per-language metrics of one report language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageCoverage {
    pub language: LanguageTag,
    /// Meanings in `M` with a row in the language, over `M`.
    pub meanings: Ratio,
    /// Units in `D` with a meaning in the language, over `D`.
    pub units: Ratio,
}

/// A Serbian form of `M` with `je` that no label or pair confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnverifiedForm {
    pub concept_key: String,
    pub language: String,
    pub display_form: String,
}

/// The coverage report of data-model.md for the first `top` units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageReport {
    pub top: u32,
    /// Units with an English sense (`D`), over `U`.
    pub words_in_dictionary: Ratio,
    /// Units in `D` with a meaning that has a row in any `T` language, over `D`.
    pub words_translated: Ratio,
    /// Meanings in `M` with no row in `T`, over `M`.
    pub meanings_untranslated: Ratio,
    /// Meanings in `M` with a row in a `T` language, over `M`.
    pub meanings_translated: Ratio,
    /// (meaning, language) pairs of `M` × `T` with a row, over `M` × `T`.
    pub filled_cells: Ratio,
    /// Meanings in `M` with a row in every `T` language, over `M`.
    pub fully_translated: Ratio,
    /// One entry per `T` language, in the order of `T`.
    pub per_language: Vec<LanguageCoverage>,
    /// Meanings in `M` with a `prefix_rank`, over `M`.
    pub ranked_meanings: Ratio,
    /// Cells of `M` filled only by derived `sr-Latn` rows.
    pub derived_latin_cells: u64,
    /// Ordered by concept key, language and display form.
    pub unverified_serbian: Vec<UnverifiedForm>,
}

/// The report languages `T`: tags of `declared` that are catalogue options,
/// without `en` and without a tag that has a script variant in `declared`
/// (`sr` beside `sr-Latn`). The order of `declared` is kept.
///
/// # Errors
///
/// A declared tag that is not a catalogue option.
pub fn report_languages(
    declared: &[String],
    catalogue: &dyn LanguageCatalogue,
) -> Result<Vec<LanguageTag>, DomainError> {
    let has_variant = |tag: &str| {
        declared.iter().any(|other| {
            other
                .strip_prefix(tag)
                .is_some_and(|rest| rest.starts_with('-'))
        })
    };
    declared
        .iter()
        .filter(|tag| tag.as_str() != ENGLISH && !has_variant(tag))
        .map(|tag| LanguageTag::parse(tag, catalogue))
        .collect()
}

/// The Serbian tags of `languages`, whose forms are checked for "not verified".
#[must_use]
pub fn serbian_languages(languages: &[LanguageTag]) -> Vec<LanguageTag> {
    languages
        .iter()
        .filter(|tag| tag.as_str().split('-').next() == Some(SERBIAN))
        .cloned()
        .collect()
}

/// Counts every metric for the first `top` units of `data` in `languages`.
#[must_use]
pub fn coverage_report(data: &CoverageData, top: u32, languages: &[LanguageTag]) -> CoverageReport {
    let units = &data.units[..data
        .units
        .len()
        .min(usize::try_from(top).unwrap_or(usize::MAX))];
    let dictionary: Vec<&CoverageUnit> = units.iter().filter(|unit| unit.english_sense).collect();
    let known: BTreeSet<&str> = dictionary
        .iter()
        .flat_map(|unit| unit.meanings.iter().map(String::as_str))
        .collect();
    let empty = MeaningRows::default();
    let rows = |concept: &str| data.meanings.get(concept).unwrap_or(&empty);
    let has_row = |concept: &str, language: &str| rows(concept).languages.contains_key(language);
    let any_row = |concept: &str| {
        languages
            .iter()
            .any(|language| has_row(concept, language.as_str()))
    };

    let u = count(units.len());
    let d = count(dictionary.len());
    let m = count(known.len());
    let ratio = |numerator: usize, denominator: u64| Ratio {
        numerator: count(numerator),
        denominator,
    };
    let translated = known.iter().filter(|concept| any_row(concept)).count();
    let filled = known
        .iter()
        .map(|concept| {
            languages
                .iter()
                .filter(|language| has_row(concept, language.as_str()))
                .count()
        })
        .sum();
    let full = known
        .iter()
        .filter(|concept| {
            languages
                .iter()
                .all(|language| has_row(concept, language.as_str()))
        })
        .count();
    let per_language = languages
        .iter()
        .map(|language| LanguageCoverage {
            language: language.clone(),
            meanings: ratio(
                known
                    .iter()
                    .filter(|concept| has_row(concept, language.as_str()))
                    .count(),
                m,
            ),
            units: ratio(
                dictionary
                    .iter()
                    .filter(|unit| {
                        unit.meanings
                            .iter()
                            .any(|concept| has_row(concept, language.as_str()))
                    })
                    .count(),
                d,
            ),
        })
        .collect();
    let reports_latin = languages.iter().any(|tag| tag.as_str() == SERBIAN_LATIN);
    let derived_latin_cells = if reports_latin {
        known
            .iter()
            .filter(|concept| rows(concept).languages.get(SERBIAN_LATIN) == Some(&true))
            .count()
    } else {
        0
    };
    let serbian = serbian_languages(languages);
    let mut unverified_serbian: Vec<UnverifiedForm> = known
        .iter()
        .flat_map(|concept| {
            unverified(&rows(concept).serbian_forms, &serbian)
                .into_iter()
                .map(|form| UnverifiedForm {
                    concept_key: (*concept).to_owned(),
                    language: form.language.clone(),
                    display_form: form.display_form.clone(),
                })
        })
        .collect();
    unverified_serbian.sort_by(|a, b| {
        (&a.concept_key, &a.language, &a.display_form).cmp(&(
            &b.concept_key,
            &b.language,
            &b.display_form,
        ))
    });

    CoverageReport {
        top,
        words_in_dictionary: Ratio {
            numerator: d,
            denominator: u,
        },
        words_translated: ratio(
            dictionary
                .iter()
                .filter(|unit| unit.meanings.iter().any(|concept| any_row(concept)))
                .count(),
            d,
        ),
        meanings_untranslated: ratio(known.len() - translated, m),
        meanings_translated: ratio(translated, m),
        filled_cells: ratio(filled, m * count(languages.len())),
        fully_translated: ratio(full, m),
        per_language,
        ranked_meanings: ratio(
            known.iter().filter(|concept| rows(concept).ranked).count(),
            m,
        ),
        derived_latin_cells: count(derived_latin_cells),
        unverified_serbian,
    }
}

/// Listed Serbian forms of one meaning, in a Serbian report language, with `je`
/// in the search key, without a confirming label, and not the ekavian
/// counterpart of another form of the same meaning. Derived rows repeat a
/// listed Cyrillic form and are not checked.
fn unverified<'a>(forms: &'a [SerbianForm], serbian: &[LanguageTag]) -> Vec<&'a SerbianForm> {
    let listed: Vec<&SerbianForm> = forms
        .iter()
        .filter(|form| !form.derived && serbian.iter().any(|tag| tag.as_str() == form.language))
        .collect();
    listed
        .iter()
        .filter(|form| form.search_key.contains(JE))
        .filter(|form| {
            !form
                .variant_tags
                .iter()
                .any(|tag| CONFIRMING_LABELS.contains(&tag.as_str()))
        })
        .filter(|form| {
            !listed.iter().any(|other| {
                other.search_key != form.search_key
                    && ekavian_counterparts(&other.search_key).contains(&form.search_key)
            })
        })
        .copied()
        .collect()
}

fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{CONFIRMING_LABELS, SerbianForm, report_languages, unverified};
    use crate::domain::language::{LanguageCatalogue, LanguageTag};

    struct All;

    impl LanguageCatalogue for All {
        fn contains(&self, _tag: &str) -> bool {
            true
        }
    }

    fn form(key: &str, tags: &[&str], derived: bool) -> SerbianForm {
        SerbianForm {
            language: "sr-Latn".to_owned(),
            display_form: key.to_owned(),
            search_key: key.to_owned(),
            variant_tags: tags.iter().map(|&tag| tag.to_owned()).collect(),
            derived,
        }
    }

    #[test]
    fn report_languages_drop_english_and_tags_with_script_variants() {
        let declared: Vec<String> = ["en", "fr", "sr", "sr-Cyrl", "sr-Latn", "zh", "zh-Hans"]
            .iter()
            .map(|&tag| tag.to_owned())
            .collect();
        let tags = report_languages(&declared, &All).expect("catalogue options");
        let tags: Vec<&str> = tags.iter().map(LanguageTag::as_str).collect();
        assert_eq!(tags, ["fr", "sr-Cyrl", "sr-Latn", "zh-Hans"]);
    }

    #[test]
    fn a_label_or_a_pair_confirms_a_serbian_form() {
        let serbian = [LanguageTag::parse("sr-Latn", &All).expect("tag")];
        let forms = [
            form("polje", &[], false),
            form("mleko", &[], false),
            form("vaseljena", &[CONFIRMING_LABELS[0]], false),
            form("pjesme", &[], true),
            // `beljenje`, which keeps a `je`, is a counterpart of `bijeljenje`:
            // the pair confirms it, but nothing confirms `bijeljenje`.
            form("bijeljenje", &[], false),
            form("beljenje", &[], false),
        ];
        let found: Vec<&str> = unverified(&forms, &serbian)
            .iter()
            .map(|form| form.search_key.as_str())
            .collect();
        assert_eq!(found, ["polje", "bijeljenje"]);
    }
}
