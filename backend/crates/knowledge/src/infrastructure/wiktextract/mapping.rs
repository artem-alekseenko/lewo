//! Mapping rule `wiktextract-mapping/6` (research R2, R3, FR-017; feature 020
//! FR-005, FR-006, FR-007; feature 021 FR-002, FR-003; feature 025 FR-001, FR-003;
//! feature 027 FR-001, FR-004, FR-006; feature 030 FR-006).
//!
//! One English entry line becomes filtered L0 rows:
//!
//! - every English sense with a gloss becomes an entry-sense row whose
//!   `Concept` key is (English normalized form, lexical category, normalized
//!   gloss);
//! - every translation into a catalogue language becomes a translation row.
//!   A translation with a `sense` label refers to the `Concept` keyed by that
//!   label, not to a matched gloss. When no English sense has the same key,
//!   an English entry-sense row is added with the label as its gloss;
//! - a translation without a `sense` label is attached only when the entry has
//!   exactly one sense. Otherwise it is dropped and counted.
//!
//! Language codes map to catalogue tags through the fixed table of feature 030
//! data-model.md: `en`, `ru` and Serbo-Croatian `sh`. Any other code is dropped
//! and counted as `unmapped_code`. A Serbo-Croatian form whose tags do not select
//! a script, or that carries a tag outside its labels and the grammatical
//! `NEUTRAL_TAGS`, is dropped and counted as `unmapped_variant`, never guessed.
//! Only a form with no such tag uses the untagged fallback. `sr` has no rows of its
//! own: it is served from `sr-Cyrl` or `sr-Latn` by the script the user chose.
//!
//! Serbo-Croatian (`sh`) forms follow the label table of feature 020: `Latin` selects
//! `sr-Latn` like `Roman`, and `Ekavian`, `Serbia` and `Serbian` keep a form. A form
//! labelled `Ijekavian`, `Ikavian`, `Kajkavian` or `Chakavian`, or labelled with a
//! Croatian, Bosnian or Montenegrin region without `Ekavian`, `Serbia` or `Serbian`,
//! is out of scope: it is dropped and counted as `sr_out_of_scope_label`. A kept form
//! stores its script tags and then these confirming labels in `variant_tags`; the
//! `Concept` key does not depend on them. Rows equal in meaning, language and match
//! key are stored once; the kept row takes the union of their confirming labels, in
//! table order after its script tags, within a line and across lines (feature 022
//! FR-004). A kept
//! Serbian form is dropped and counted as `sr_ekavian_pair` when one of its ekavian
//! counterparts, compared on the search key in Latin letters, is listed for the same
//! meaning in either script. Forms of other meanings never decide.
//!
//! Where a meaning keeps a Serbian Cyrillic form and no Latin form, each Cyrillic row
//! is followed by a derived `sr-Latn` row (feature 020 FR-008). It carries the rule
//! `sr-cyrl-latn/1` and the Cyrillic display form, and is counted as `sr_derived_latin`.
//! A form with a letter outside the Serbian alphabet gets no derived row. Lines can
//! share a meaning, so a whole snapshot decides pairs over all its lines first and
//! derives Latin rows only for the kept forms of meanings that keep no Latin form
//! ([`SerbianRows`], feature 021 FR-001).
//!
//! A sense that the source marks as an inflection keeps its base word, so lookup can
//! fall back to it. Apart from it, a sense tagged `alternative` or `abbreviation` and
//! none of `REFUSED_ALTERNATIVE_TAGS` keeps the first word of its `alt_of` as its
//! full word (feature 025 FR-001, FR-002) with the rule `alt-of/1`. A base or full word
//! whose match key equals that of the headword is not kept.
//!
//! A stored sense without such a link whose definition names a regional spelling of
//! another word carries the target of [`spelling_link`] as a candidate (feature 027
//! FR-001). The import stores it as the full word only after the checks that need
//! other lines. A candidate refused in the mapping keeps no target and increments
//! exactly one `spelling_*` counter; a sense that is no candidate changes no counter
//! (feature 027 FR-004).
//!
//! `lookup_key` holds the match key of `lexeme-normalization/2`, which equals the
//! rule 1 key. A translation also holds its search key where it differs, and rows
//! are deduplicated by match key, so forms that differ only in stress marks, such
//! as `за́мок` and `замо́к`, stay separate rows (feature 020 FR-003).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

use super::model::{WiktextractLine, WiktextractSense, WiktextractTranslation};
use super::spelling::{SpellingLink, SpellingRefusal, SpellingTarget, spelling_link};
use crate::domain::lexeme::LexicalCategory;
use crate::domain::normalization::normalize;
use crate::domain::sense::Gloss;
use crate::domain::serbian::{SERBIAN_DERIVATION_RULE, derive_latin, ekavian_counterparts};

/// Versioned identifier of this rule, recorded with every stored record.
pub const WIKTEXTRACT_MAPPING_RULE: &str = "wiktextract-mapping/6";

/// Rule of a full word named by feature 025 FR-001 (feature 027 data-model.md).
pub const ALTERNATIVE_OF_RULE: &str = "alt-of/1";

/// Sense tags that make `alt_of` name a full word (feature 025 FR-001).
const ALTERNATIVE_TAGS: [&str; 2] = ["alternative", "abbreviation"];

/// Sense tags that keep `alt_of` from naming a full word (feature 025 FR-001).
const REFUSED_ALTERNATIVE_TAGS: [&str; 6] = [
    "misspelling",
    "pronunciation-spelling",
    "nonstandard",
    "obsolete",
    "archaic",
    "contraction",
];

/// The only entry language whose senses become `Concept`s (R2).
const ENTRY_LANGUAGE: &str = "en";

/// Separates the parts of a `Concept` key. Parts never contain controls.
const KEY_SEPARATOR: char = '\u{1F}';

/// An English sense row for `knowledge.l0_entry_senses`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L0EntrySense {
    /// Unique within one source version: `<line>:s<sense>` or `<line>:t<group>`.
    pub sense_key: String,
    pub lang: &'static str,
    pub lookup_key: String,
    pub display_form: String,
    pub category: LexicalCategory,
    pub gloss: Gloss,
    pub concept_key: String,
    /// Display form of the word this sense inflects, if the source names one.
    pub base_form: Option<String>,
    /// Display form of the full word of a short form or spelling variant
    /// (feature 025 FR-001).
    pub alternative_of: Option<String>,
    /// Rule that set `alternative_of`: [`ALTERNATIVE_OF_RULE`] or `None`.
    pub alternative_rule: Option<&'static str>,
    /// Spelling target of a sense without a 025 link, still to be checked
    /// against the other lines of the file (feature 027 FR-001, FR-003).
    pub spelling_candidate: Option<SpellingTarget>,
}

/// A translation row for `knowledge.l0_translations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L0Translation {
    pub concept_key: String,
    /// Catalogue tag.
    pub lang: &'static str,
    /// Match key.
    pub lookup_key: String,
    /// Search key, only where it differs from the match key.
    pub search_key: Option<String>,
    pub display_form: String,
    /// Source tags that selected the variant, in table order.
    pub variant_tags: Vec<&'static str>,
    /// Order of the row in the source line, from 0.
    pub position: usize,
    /// Rule of a derived row (`sr-cyrl-latn/1`); set together with `derived_from`.
    pub derivation: Option<&'static str>,
    /// Display form of the Cyrillic row a derived row comes from.
    pub derived_from: Option<String>,
}

/// Rows produced from one line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MappedLine {
    pub entry_senses: Vec<L0EntrySense>,
    pub translations: Vec<L0Translation>,
}

/// Counts for the import report. Each dropped item increments exactly one
/// reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MappingCounts {
    /// Lines read.
    pub lines: u64,
    /// Lines that are not an English entry with a word and part of speech.
    pub skipped_lines: u64,
    pub entry_senses: u64,
    pub translations: u64,
    /// English senses without a gloss.
    pub missing_gloss: u64,
    /// English senses or translation labels that are not a valid gloss.
    pub invalid_gloss: u64,
    /// English headwords (whole line) or translations failing
    /// `lexeme-normalization/2`.
    pub invalid_form: u64,
    /// Translations without a `sense` label in an entry with other than one sense.
    pub ambiguous_untagged: u64,
    /// Translations whose code is absent or outside the R3 table.
    pub unmapped_code: u64,
    /// Translations whose catalogue code has tags that select no variant or
    /// include an unknown variant label.
    pub unmapped_variant: u64,
    /// Serbo-Croatian translations whose labels put them outside standard
    /// ekavian Serbian (feature 020 FR-006).
    pub sr_out_of_scope_label: u64,
    /// Serbian translations with an ekavian counterpart listed for the same
    /// meaning (feature 020 FR-007).
    pub sr_ekavian_pair: u64,
    /// Latin rows derived from Cyrillic ones (feature 020 FR-008). Not a drop.
    pub sr_derived_latin: u64,
    /// Rows equal in key to a row already produced from the same line, or to a
    /// Serbian row of an earlier line held by [`SerbianRows`].
    pub duplicates: u64,
    /// Spelling candidates refused in the mapping, one counter per first failed
    /// check of feature 027 data-model.md "Import counters". The sense itself
    /// is stored; only its link is dropped.
    pub spelling_malformed_link: u64,
    pub spelling_ambiguous_link: u64,
    pub spelling_unsupported_ending: u64,
    pub spelling_target_mismatch: u64,
    pub spelling_oxford_form: u64,
    pub spelling_refused_tag: u64,
    pub spelling_same_word: u64,
}

impl MappingCounts {
    fn count_refusal(&mut self, refusal: SpellingRefusal) {
        let counter = match refusal {
            SpellingRefusal::MalformedLink => &mut self.spelling_malformed_link,
            SpellingRefusal::AmbiguousLink => &mut self.spelling_ambiguous_link,
            SpellingRefusal::UnsupportedEnding => &mut self.spelling_unsupported_ending,
            SpellingRefusal::TargetMismatch => &mut self.spelling_target_mismatch,
            SpellingRefusal::OxfordForm => &mut self.spelling_oxford_form,
            SpellingRefusal::RefusedTag => &mut self.spelling_refused_tag,
            SpellingRefusal::SameWord => &mut self.spelling_same_word,
        };
        *counter += 1;
    }
}

/// Maps a Wiktextract part of speech to the lexical category list.
#[must_use]
pub fn lexical_category(pos: &str) -> LexicalCategory {
    match pos {
        "noun" => LexicalCategory::Noun,
        "verb" => LexicalCategory::Verb,
        "adj" => LexicalCategory::Adjective,
        "adv" => LexicalCategory::Adverb,
        "pron" => LexicalCategory::Pronoun,
        "prep" => LexicalCategory::Preposition,
        "conj" => LexicalCategory::Conjunction,
        "num" => LexicalCategory::Numeral,
        "intj" => LexicalCategory::Interjection,
        "particle" => LexicalCategory::Particle,
        _ => LexicalCategory::Other,
    }
}

/// Maps line number `line_number` (unique within the file) to L0 rows.
pub fn map_line(
    line_number: u64,
    line: &WiktextractLine,
    counts: &mut MappingCounts,
) -> MappedLine {
    map_line_listing(line_number, line, true, counts).0
}

/// [`map_line`] together with the meaning and search key of every Serbian row the
/// line listed before pairs were dropped. Without `derive` the line gets no derived
/// Latin rows; each Serbian Cyrillic row then keeps the next position free for the
/// derived row that [`SerbianRows::release`] may add.
fn map_line_listing(
    line_number: u64,
    line: &WiktextractLine,
    derive: bool,
    counts: &mut MappingCounts,
) -> (MappedLine, HashSet<(String, String)>) {
    counts.lines += 1;
    let mut mapped = MappedLine::default();

    let (Some(word), Some(pos)) = (line.word.as_deref(), line.pos.as_deref()) else {
        counts.skipped_lines += 1;
        return (mapped, HashSet::new());
    };
    if line.lang_code.as_deref() != Some(ENTRY_LANGUAGE) {
        counts.skipped_lines += 1;
        return (mapped, HashSet::new());
    }
    let Ok(headword) = normalize(ENTRY_LANGUAGE, word) else {
        counts.invalid_form += 1;
        return (mapped, HashSet::new());
    };
    let category = lexical_category(pos);
    let entry_row = |sense_key: String, gloss: Gloss, concept_key: String| L0EntrySense {
        sense_key,
        lang: ENTRY_LANGUAGE,
        lookup_key: headword.match_key().to_owned(),
        display_form: headword.display().to_owned(),
        category,
        gloss,
        concept_key,
        base_form: None,
        alternative_of: None,
        alternative_rule: None,
        spelling_candidate: None,
    };
    let other_word = |word: Option<&str>| {
        let other = normalize(ENTRY_LANGUAGE, word?).ok()?;
        (other.match_key() != headword.match_key()).then(|| other.display().to_owned())
    };
    let base_form = |sense: &WiktextractSense| other_word(sense.form_of.first()?.word.as_deref());
    let alternative_of = |sense: &WiktextractSense| {
        let tagged = |tags: &[&str]| sense.tags.iter().any(|tag| tags.contains(&tag.as_str()));
        if !tagged(&ALTERNATIVE_TAGS) || tagged(&REFUSED_ALTERNATIVE_TAGS) {
            return None;
        }
        other_word(sense.alt_of.as_deref()?.first()?.word.as_deref())
    };

    let mut concept_keys = HashSet::new();
    let mut single_sense_key = None;
    for (index, sense) in line.senses.iter().enumerate() {
        let Some(text) = sense.gloss().map(str::trim).filter(|g| !g.is_empty()) else {
            counts.missing_gloss += 1;
            continue;
        };
        let Ok(gloss) = Gloss::parse(text) else {
            counts.invalid_gloss += 1;
            continue;
        };
        let key = concept_key(headword.normalized(), category, text);
        if line.senses.len() == 1 {
            single_sense_key = Some(key.clone());
        }
        if !concept_keys.insert(key.clone()) {
            counts.duplicates += 1;
            continue;
        }
        let alternative = alternative_of(sense);
        let spelling_candidate = if alternative.is_some() {
            None
        } else {
            match spelling_link(text, &headword, sense.alt_of.as_deref(), &sense.tags) {
                SpellingLink::NoCandidate => None,
                SpellingLink::Refused(refusal) => {
                    counts.count_refusal(refusal);
                    None
                }
                SpellingLink::Target(target) => Some(target),
            }
        };
        mapped.entry_senses.push(L0EntrySense {
            base_form: base_form(sense),
            alternative_rule: alternative.is_some().then_some(ALTERNATIVE_OF_RULE),
            alternative_of: alternative,
            spelling_candidate,
            ..entry_row(format!("{line_number}:s{index}"), gloss, key)
        });
    }

    let mut group_rows = HashMap::new();
    let mut translation_keys: HashMap<(String, &str, String), usize> = HashMap::new();
    for translation in &line.translations {
        let Some(word) = translation.word.as_deref() else {
            counts.invalid_form += 1;
            continue;
        };
        let (tag, variant_tags) = match resolve_language(translation, word) {
            Ok(resolved) => resolved,
            Err(Unmapped::Code) => {
                counts.unmapped_code += 1;
                continue;
            }
            Err(Unmapped::Variant) => {
                counts.unmapped_variant += 1;
                continue;
            }
            Err(Unmapped::SerbianOutOfScope) => {
                counts.sr_out_of_scope_label += 1;
                continue;
            }
        };
        let label = translation
            .sense
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let key = match label {
            Some(label) => {
                let Ok(gloss) = Gloss::parse(label) else {
                    counts.invalid_gloss += 1;
                    continue;
                };
                let key = concept_key(headword.normalized(), category, label);
                if !concept_keys.contains(&key) {
                    group_rows.entry(key.clone()).or_insert(gloss);
                }
                key
            }
            None => match &single_sense_key {
                Some(key) => key.clone(),
                None => {
                    counts.ambiguous_untagged += 1;
                    continue;
                }
            },
        };
        let Ok(form) = normalize(tag, word) else {
            counts.invalid_form += 1;
            continue;
        };
        match translation_keys.entry((key.clone(), tag, form.match_key().to_owned())) {
            Entry::Occupied(kept) => {
                counts.duplicates += 1;
                let kept = &mut mapped.translations[*kept.get()];
                merge_labels(&mut kept.variant_tags, &variant_tags);
                continue;
            }
            Entry::Vacant(slot) => {
                slot.insert(mapped.translations.len());
            }
        }
        mapped.translations.push(L0Translation {
            position: mapped.translations.len(),
            concept_key: key,
            lang: tag,
            lookup_key: form.match_key().to_owned(),
            search_key: (form.key() != form.match_key()).then(|| form.key().to_owned()),
            display_form: form.display().to_owned(),
            variant_tags,
            derivation: None,
            derived_from: None,
        });
    }

    let listed = serbian_listed(&mapped.translations);
    drop_ekavian_pairs(&mut mapped.translations, &listed, counts);
    if derive {
        add_derived_latin(&mut mapped.translations, counts);
    }
    let mut position = 0;
    for translation in &mut mapped.translations {
        translation.position = position;
        position += if !derive && translation.lang == "sr-Cyrl" {
            2
        } else {
            1
        };
    }

    // English senses for translation groups whose label matched no gloss, in
    // order of first appearance.
    let mut group_index = 0;
    for translation in &mapped.translations {
        if let Some(gloss) = group_rows.remove(&translation.concept_key) {
            mapped.entry_senses.push(entry_row(
                format!("{line_number}:t{group_index}"),
                gloss,
                translation.concept_key.clone(),
            ));
            group_index += 1;
        }
    }

    counts.entry_senses += mapped.entry_senses.len() as u64;
    counts.translations += mapped.translations.len() as u64;
    (mapped, listed)
}

fn is_serbian(translation: &L0Translation) -> bool {
    matches!(translation.lang, "sr-Cyrl" | "sr-Latn")
}

fn serbian_search_key(translation: &L0Translation) -> String {
    translation
        .search_key
        .as_deref()
        .unwrap_or(&translation.lookup_key)
        .to_owned()
}

/// Adds the confirming labels of a duplicate row to the kept row's tags, after its
/// script tags and in table order (feature 022 FR-004). Rows of other languages carry
/// no such label and stay unchanged.
fn merge_labels(kept: &mut Vec<&'static str>, duplicate: &[&'static str]) {
    let labels: Vec<_> = SR_SERBIAN_TAGS
        .iter()
        .copied()
        .filter(|label| kept.contains(label) || duplicate.contains(label))
        .collect();
    kept.retain(|tag| !SR_SERBIAN_TAGS.contains(tag));
    kept.extend(labels);
}

/// Meaning and search key of each Serbian row.
fn serbian_listed(translations: &[L0Translation]) -> HashSet<(String, String)> {
    translations
        .iter()
        .filter(|t| is_serbian(t))
        .map(|t| (t.concept_key.clone(), serbian_search_key(t)))
        .collect()
}

/// Drops each Serbian row that has an ekavian counterpart in `listed` for the same
/// meaning. Returns the number of dropped rows.
fn drop_ekavian_pairs(
    translations: &mut Vec<L0Translation>,
    listed: &HashSet<(String, String)>,
    counts: &mut MappingCounts,
) -> u64 {
    let before = translations.len();
    translations.retain(|t| {
        !(is_serbian(t)
            && ekavian_counterparts(&serbian_search_key(t))
                .into_iter()
                .any(|counterpart| listed.contains(&(t.concept_key.clone(), counterpart))))
    });
    let dropped = (before - translations.len()) as u64;
    counts.sr_ekavian_pair += dropped;
    dropped
}

/// Adds after each Serbian Cyrillic row of a meaning without a Latin row its derived
/// Latin row, once per meaning and match key.
fn add_derived_latin(translations: &mut Vec<L0Translation>, counts: &mut MappingCounts) {
    let with_latin: HashSet<String> = translations
        .iter()
        .filter(|t| t.lang == "sr-Latn")
        .map(|t| t.concept_key.clone())
        .collect();
    let mut derived_keys = HashSet::new();
    for row in std::mem::take(translations) {
        let derived = (row.lang == "sr-Cyrl" && !with_latin.contains(&row.concept_key))
            .then(|| derived_latin_row(&row))
            .flatten()
            .filter(|d| derived_keys.insert((d.concept_key.clone(), d.lookup_key.clone())));
        translations.push(row);
        if let Some(derived) = derived {
            counts.sr_derived_latin += 1;
            translations.push(derived);
        }
    }
}

/// The `sr-cyrl-latn/1` Latin row of a Serbian Cyrillic row, if its form derives.
fn derived_latin_row(cyrillic: &L0Translation) -> Option<L0Translation> {
    let form = normalize("sr-Latn", &derive_latin(&cyrillic.display_form)?).ok()?;
    Some(L0Translation {
        concept_key: cyrillic.concept_key.clone(),
        lang: "sr-Latn",
        lookup_key: form.match_key().to_owned(),
        search_key: (form.key() != form.match_key()).then(|| form.key().to_owned()),
        display_form: form.display().to_owned(),
        variant_tags: Vec::new(),
        position: cyrillic.position,
        derivation: Some(SERBIAN_DERIVATION_RULE),
        derived_from: Some(cyrillic.display_form.clone()),
    })
}

/// Serbian rows of a whole snapshot (feature 021 FR-001, research R4; feature 020
/// FR-007, FR-008). Several lines can give rows to one meaning, so the Serbian rows of
/// every line are held until the last line. Ekavian pairs are then decided per
/// meaning over all lines with the rule of [`map_line`], and only the kept rows get
/// derived Latin rows. A row equal in meaning, language and match key to a held row is
/// counted as a duplicate and only adds its confirming labels (feature 022 FR-004).
#[derive(Debug, Default)]
pub struct SerbianRows {
    /// Meaning and search key of every Serbian row listed, before any drop.
    listed: HashSet<(String, String)>,
    /// Serbian rows kept on their own line, without derived rows.
    held: Vec<L0Translation>,
    /// Index in `held` of each meaning, language and match key.
    held_keys: HashMap<(String, &'static str, String), usize>,
}

impl SerbianRows {
    /// Maps one line like [`map_line`], but without derived Latin rows, and takes its
    /// Serbian rows out of the result. Derived rows are made only by [`Self::release`].
    pub fn map_line(
        &mut self,
        line_number: u64,
        line: &WiktextractLine,
        counts: &mut MappingCounts,
    ) -> MappedLine {
        let (mut mapped, listed) = map_line_listing(line_number, line, false, counts);
        self.listed.extend(listed);
        for row in std::mem::take(&mut mapped.translations) {
            if !is_serbian(&row) {
                mapped.translations.push(row);
                continue;
            }
            let key = (row.concept_key.clone(), row.lang, row.lookup_key.clone());
            match self.held_keys.entry(key) {
                Entry::Occupied(kept) => {
                    merge_labels(&mut self.held[*kept.get()].variant_tags, &row.variant_tags);
                    counts.duplicates += 1;
                    counts.translations -= 1;
                }
                Entry::Vacant(slot) => {
                    slot.insert(self.held.len());
                    self.held.push(row);
                }
            }
        }
        mapped
    }

    /// The held rows without those whose ekavian counterpart some line lists for the
    /// same meaning, each followed by its derived Latin row where the meaning keeps
    /// no Latin row. A derived row takes the position its line kept free after its
    /// Cyrillic row.
    pub fn release(self, counts: &mut MappingCounts) -> Vec<L0Translation> {
        let mut rows = self.held;
        counts.translations -= drop_ekavian_pairs(&mut rows, &self.listed, counts);
        let kept = rows.len();
        add_derived_latin(&mut rows, counts);
        counts.translations += (rows.len() - kept) as u64;
        for row in rows.iter_mut().filter(|row| row.derivation.is_some()) {
            row.position += 1;
        }
        rows
    }
}

/// Why a translation's language has no catalogue tag.
enum Unmapped {
    Code,
    Variant,
    /// A Serbo-Croatian label outside standard ekavian Serbian.
    SerbianOutOfScope,
}

/// Source tags that describe grammar or usage, never a region or script.
/// Every tag of a Serbo-Croatian form must be one of these or one of its
/// labels; any other tag is an unknown variant label.
const NEUTRAL_TAGS: &[&str] = &[
    "masculine",
    "feminine",
    "neuter",
    "common",
    "singular",
    "plural",
    "animate",
    "inanimate",
    "perfective",
    "imperfective",
    "transitive",
    "intransitive",
    "reflexive",
    "formal",
    "informal",
    "colloquial",
    "slang",
    "vulgar",
    "dated",
    "archaic",
    "obsolete",
    "rare",
    "literary",
    "diminutive",
];

/// Serbo-Croatian script labels, in table order.
const SR_SCRIPT_TAGS: &[&str] = &["Cyrillic", "Latin", "Roman"];
/// Serbo-Croatian labels that keep a form, including one with a region label.
const SR_SERBIAN_TAGS: &[&str] = &["Ekavian", "Serbia", "Serbian"];
/// Serbo-Croatian dialect labels that drop a form whatever else it has.
const SR_DIALECT_TAGS: &[&str] = &["Ijekavian", "Ikavian", "Kajkavian", "Chakavian"];
/// Serbo-Croatian region labels that drop a form without one of `SR_SERBIAN_TAGS`.
const SR_REGION_TAGS: &[&str] = &[
    "Croatia",
    "Croatian",
    "Bosnia",
    "Bosnian",
    "Montenegro",
    "Montenegrin",
];

/// The language table of feature 030 data-model.md: the catalogue tag and the source
/// tags that selected it. A Serbian row also keeps its confirming labels after the
/// script tags (feature 021 FR-002).
fn resolve_language(
    translation: &WiktextractTranslation,
    word: &str,
) -> Result<(&'static str, Vec<&'static str>), Unmapped> {
    match translation.language_code().unwrap_or_default() {
        "en" => Ok(("en", Vec::new())),
        "ru" => Ok(("ru", Vec::new())),
        "sh" => resolve_serbian(translation, word),
        _ => Err(Unmapped::Code),
    }
}

/// The Serbo-Croatian rows of the label table of feature 020.
fn resolve_serbian(
    translation: &WiktextractTranslation,
    word: &str,
) -> Result<(&'static str, Vec<&'static str>), Unmapped> {
    let has = |tag: &str| translation.tags.iter().any(|t| t == tag);
    let has_any = |tags: &[&str]| tags.iter().any(|&tag| has(tag));
    if has_any(SR_DIALECT_TAGS) || (has_any(SR_REGION_TAGS) && !has_any(SR_SERBIAN_TAGS)) {
        return Err(Unmapped::SerbianOutOfScope);
    }
    let known = [
        SR_SCRIPT_TAGS,
        SR_SERBIAN_TAGS,
        SR_REGION_TAGS,
        NEUTRAL_TAGS,
    ]
    .concat();
    if !translation.tags.iter().all(|t| known.contains(&t.as_str())) {
        return Err(Unmapped::Variant);
    }
    let (tag, scripts) = resolve_serbian_script(has, word)?;
    let labels = SR_SERBIAN_TAGS.iter().copied().filter(|&label| has(label));
    Ok((tag, scripts.iter().copied().chain(labels).collect()))
}

/// The Serbian catalogue tag and the script tags that selected it.
fn resolve_serbian_script(
    has: impl Fn(&str) -> bool,
    word: &str,
) -> Result<(&'static str, &'static [&'static str]), Unmapped> {
    let latin: &'static [&'static str] = match (has("Latin"), has("Roman")) {
        (true, true) => &["Latin", "Roman"],
        (true, false) => &["Latin"],
        (false, true) => &["Roman"],
        (false, false) => &[],
    };
    match (has("Cyrillic"), latin.is_empty()) {
        (true, true) => Ok(("sr-Cyrl", &["Cyrillic"])),
        (false, false) => Ok(("sr-Latn", latin)),
        (true, false) => Err(Unmapped::Variant),
        (false, true) => match detect_script(word) {
            Some(Script::Cyrillic) => Ok(("sr-Cyrl", &[])),
            Some(Script::Latin) => Ok(("sr-Latn", &[])),
            None => Err(Unmapped::Variant),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Cyrillic,
    Latin,
}

/// The single script of all letters of `word`, if there is exactly one.
fn detect_script(word: &str) -> Option<Script> {
    let mut found = None;
    for c in word.chars().filter(|c| c.is_alphabetic()) {
        let script = match c {
            '\u{0400}'..='\u{04FF}' => Script::Cyrillic,
            'a'..='z' | 'A'..='Z' | '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}' => {
                Script::Latin
            }
            _ => return None,
        };
        if found.is_some_and(|f| f != script) {
            return None;
        }
        found = Some(script);
    }
    found
}

/// `Concept` key: English normalized form, category and gloss joined by
/// [`KEY_SEPARATOR`]. The gloss is NFC, lower-cased, with controls removed
/// and white space collapsed.
fn concept_key(english_form: &str, category: LexicalCategory, gloss: &str) -> String {
    let gloss: String = gloss
        .nfc()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let gloss = gloss.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{english_form}{KEY_SEPARATOR}{}{KEY_SEPARATOR}{gloss}",
        category.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::{MappingCounts, map_line};
    use crate::infrastructure::wiktextract::model::parse_line;

    fn map(json: &str) -> (super::MappedLine, MappingCounts) {
        let mut counts = MappingCounts::default();
        let line = parse_line(json).expect("line decodes");
        (map_line(7, &line, &mut counts), counts)
    }

    #[test]
    fn maps_labelled_groups_and_variants() {
        let (mapped, counts) = map(r#"{"word":"Dog","lang_code":"en","pos":"noun",
                "senses":[{"glosses":["A domesticated canine."]},{"glosses":["A villain."]}],
                "translations":[
                  {"code":"ru","word":"пёс","sense":"a  domesticated canine.","tags":["masculine"]},
                  {"code":"fr","word":"chien","sense":"a domesticated canine."},
                  {"code":"sh","word":"пас","sense":"a domesticated canine.","tags":["Cyrillic"]},
                  {"code":"sh","word":"pas","sense":"a domesticated canine."},
                  {"code":"ru","word":"собака","sense":"pet animal"}]}"#);
        let rows: Vec<_> = mapped
            .translations
            .iter()
            .map(|t| (t.lang, t.display_form.as_str(), t.variant_tags.clone()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("ru", "пёс", vec![]),
                ("sr-Cyrl", "пас", vec!["Cyrillic"]),
                ("sr-Latn", "pas", vec![]),
                ("ru", "собака", vec![]),
            ]
        );
        assert_eq!(counts.unmapped_code, 1);
        let first = &mapped.entry_senses[0];
        assert_eq!(first.sense_key, "7:s0");
        assert_eq!(first.lookup_key, "dog");
        assert_eq!(
            first.concept_key,
            "dog\u{1F}noun\u{1F}a domesticated canine."
        );
        assert!(
            mapped.translations[..3]
                .iter()
                .all(|t| t.concept_key == first.concept_key)
        );
        // The unmatched "pet animal" label adds an English sense of its own.
        let group = &mapped.entry_senses[2];
        assert_eq!(group.sense_key, "7:t0");
        assert_eq!(group.gloss.as_str(), "pet animal");
        assert_eq!(group.concept_key, mapped.translations[3].concept_key);
        assert_eq!((counts.entry_senses, counts.translations), (3, 4));
    }

    #[test]
    fn inflected_sense_keeps_its_base_form() {
        let (mapped, _) = map(r#"{"word":"things","lang_code":"en","pos":"noun","senses":[
                {"glosses":["plural of thing"],"form_of":[{"word":"thing"}]},
                {"glosses":["One's clothes."]},
                {"glosses":["obsolete form of things"],"form_of":[{"word":"Things"}]}]}"#);
        let bases: Vec<_> = mapped
            .entry_senses
            .iter()
            .map(|row| row.base_form.as_deref())
            .collect();
        assert_eq!(bases, vec![Some("thing"), None, None]);
    }

    #[test]
    fn untagged_translation_attaches_only_to_a_single_sense() {
        let (mapped, counts) = map(
            r#"{"word":"cat","lang_code":"en","pos":"noun","senses":[{"glosses":["a feline"]}],
                "translations":[{"code":"ru","word":"кошка"}]}"#,
        );
        assert_eq!(
            mapped.translations[0].concept_key,
            mapped.entry_senses[0].concept_key
        );
        assert_eq!(counts.ambiguous_untagged, 0);

        let (mapped, counts) = map(r#"{"word":"bank","lang_code":"en","pos":"noun",
                "senses":[{"glosses":["river side"]},{"glosses":["institution"]}],
                "translations":[{"code":"ru","word":"банк"},{"code":"sh","word":"banka","sense":""}]}"#);
        assert!(mapped.translations.is_empty());
        assert_eq!(counts.ambiguous_untagged, 2);
    }

    #[test]
    fn unknown_codes_and_tag_pairs_are_counted_not_guessed() {
        let (mapped, counts) = map(
            r#"{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["canine"]}],
                "translations":[
                  {"code":"de","word":"Hund"},
                  {"word":"x"},
                  {"code":"fr","word":"chien"},
                  {"code":"it","word":"cane"},
                  {"code":"ar","word":"كلب"},
                  {"code":"he","word":"כלב"},
                  {"code":"pt","word":"cão","tags":["Brazil"]},
                  {"code":"cmn","word":"狗","tags":["Simplified-Chinese"]},
                  {"code":"zh","word":"狗"},
                  {"code":"sh","word":"pas","tags":["Cyrillic","Roman"]},
                  {"code":"sh","word":"pasс"}]}"#,
        );
        assert!(mapped.translations.is_empty());
        assert_eq!((counts.unmapped_code, counts.unmapped_variant), (9, 2));
    }

    #[test]
    fn unsupported_variant_labels_are_counted_not_treated_as_untagged() {
        let (mapped, counts) = map(
            r#"{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["canine"]}],
                "translations":[
                  {"code":"sh","word":"pas","tags":["Glagolitic"]},
                  {"code":"sh","word":"pas","tags":["Latin","Taiwan"]}]}"#,
        );
        assert!(mapped.translations.is_empty());
        assert_eq!(counts.unmapped_variant, 2);
    }

    #[test]
    fn grammatical_tags_keep_the_untagged_fallback() {
        let (mapped, counts) = map(
            r#"{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["canine"]}],
                "translations":[
                  {"code":"ru","word":"пёс","tags":["masculine"]},
                  {"code":"sh","word":"pas","tags":["masculine"]},
                  {"code":"sh","word":"пас","tags":["masculine","colloquial"]}]}"#,
        );
        let rows: Vec<_> = mapped
            .translations
            .iter()
            .map(|t| (t.lang, t.display_form.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![("ru", "пёс"), ("sr-Latn", "pas"), ("sr-Cyrl", "пас")]
        );
        assert_eq!(counts.unmapped_variant, 0);
    }

    #[test]
    fn non_english_lines_are_skipped() {
        let (mapped, counts) = map(r#"{"word":"chien","lang_code":"fr","pos":"noun"}"#);
        assert_eq!(mapped, super::MappedLine::default());
        let (_, redirect) = map(r#"{"title":"Dogs","redirect":"dog"}"#);
        assert_eq!((counts.skipped_lines, redirect.skipped_lines), (1, 1));
    }
}
