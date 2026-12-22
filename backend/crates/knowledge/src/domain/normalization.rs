//! Normalization rule `lexeme-normalization/2` (feature 018 research R4 and
//! DM-005; feature 020 FR-001).
//!
//! A looked-up form is NFC-normalized and trimmed, then validated: 1 to 100
//! Unicode scalar values and no control characters. Four strings result:
//!
//! - the display form: NFC and trimmed, marks and script unchanged;
//! - the normalized form (`Lexeme` identity): the display form with Unicode
//!   default case folding for the languages with case (`en`, `fr`, `it`,
//!   `pt`, `ru`, `sr`); `ar`, `he` and `zh` are not folded;
//! - the match key, the lookup key of `lexeme-normalization/1`: the normalized
//!   form with Arabic tashkeel and Hebrew niqqud removed and Serbian Cyrillic
//!   transliterated to Latin;
//! - the search key: the match key decomposed (NFD), without U+0300 and U+0301
//!   in Russian and without U+0300, U+0301, U+0304, U+030F and U+0311 on a
//!   vowel or `r` in Serbian, composed again (NFC). For every other language it
//!   equals the match key.

use std::fmt;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Versioned identifier of this rule, recorded with stored keys.
pub const LEXEME_NORMALIZATION_RULE: &str = "lexeme-normalization/2";

/// Maximum number of Unicode scalar values in a form (FR-001).
pub const MAX_FORM_SCALARS: usize = 100;

/// Why a form or language cannot be normalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalizationError {
    /// The language tag is not covered by this rule.
    UnsupportedLanguage,
    /// The trimmed form, or its match or search key, has no scalar values.
    Empty,
    /// The trimmed form has more than [`MAX_FORM_SCALARS`] scalar values.
    TooLong,
    /// The trimmed form contains a control character.
    ControlCharacter,
}

impl fmt::Display for NormalizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedLanguage => "language is not covered by lexeme-normalization/2",
            Self::Empty => "form is empty",
            Self::TooLong => "form has more than 100 scalar values",
            Self::ControlCharacter => "form contains a control character",
        })
    }
}

impl std::error::Error for NormalizationError {}

/// Per-language behavior selected from the primary language subtag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Profile {
    /// `en`, `fr`, `it`, `pt`: case folding only.
    Cased,
    /// `ru`: case folding, stress marks removed from the search key.
    Russian,
    /// `sr`: case folding, Latin transliteration in the key.
    Serbian,
    /// `ar`: tashkeel removed from the key.
    Arabic,
    /// `he`: niqqud removed from the key.
    Hebrew,
    /// `zh`: no further changes.
    Uncased,
}

impl Profile {
    fn for_tag(language_tag: &str) -> Result<Self, NormalizationError> {
        let primary = language_tag.split('-').next().unwrap_or_default();
        let profile = match primary.to_ascii_lowercase().as_str() {
            "en" | "fr" | "it" | "pt" => Self::Cased,
            "ru" => Self::Russian,
            "sr" => Self::Serbian,
            "ar" => Self::Arabic,
            "he" => Self::Hebrew,
            "zh" => Self::Uncased,
            _ => return Err(NormalizationError::UnsupportedLanguage),
        };
        Ok(profile)
    }

    const fn folds_case(self) -> bool {
        matches!(self, Self::Cased | Self::Russian | Self::Serbian)
    }
}

/// Result of applying `lexeme-normalization/2` to one form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedForm {
    display: String,
    normalized: String,
    match_key: String,
    key: String,
}

impl NormalizedForm {
    /// NFC, trimmed form as the user wrote it.
    pub fn display(&self) -> &str {
        &self.display
    }

    /// Case-folded form used in `Lexeme` identity (DM-005).
    pub fn normalized(&self) -> &str {
        &self.normalized
    }

    /// Match key, equal to the lookup key of `lexeme-normalization/1`: Arabic
    /// and Hebrew marks removed, Serbian transliterated. Deduplication and
    /// combining compare it (feature 020 FR-003).
    pub fn match_key(&self) -> &str {
        &self.match_key
    }

    /// Search key: the match key without Russian and Serbian stress and tone
    /// marks (feature 020 FR-001). Lookups compare it.
    pub fn key(&self) -> &str {
        &self.key
    }
}

/// Whether the search key of every form in `language_tag` equals its normalized
/// form. It is false for `ar`, `he`, `ru` and `sr`, where distinct normalized
/// forms can share one key.
pub fn key_is_normalized_form(language_tag: &str) -> Result<bool, NormalizationError> {
    Ok(matches!(
        Profile::for_tag(language_tag)?,
        Profile::Cased | Profile::Uncased
    ))
}

/// Applies `lexeme-normalization/2` to `form` in the language `language_tag`.
pub fn normalize(language_tag: &str, form: &str) -> Result<NormalizedForm, NormalizationError> {
    let profile = Profile::for_tag(language_tag)?;

    let nfc: String = form.nfc().collect();
    let display = nfc.trim();
    let scalars = display.chars().count();
    if scalars == 0 {
        return Err(NormalizationError::Empty);
    }
    if scalars > MAX_FORM_SCALARS {
        return Err(NormalizationError::TooLong);
    }
    if display.chars().any(char::is_control) {
        return Err(NormalizationError::ControlCharacter);
    }

    let normalized = if profile.folds_case() {
        fold_case(display)
    } else {
        display.to_owned()
    };

    let match_key = derive_match_key(profile, &normalized);
    let key = derive_search_key(profile, &match_key);
    if key.is_empty() {
        return Err(NormalizationError::Empty);
    }

    Ok(NormalizedForm {
        display: display.to_owned(),
        normalized,
        match_key,
        key,
    })
}

/// Derives the search key of a stored normalized form in `language_tag`.
///
/// The input length limit applies to the form as written, not to its normalized
/// form, which case folding can lengthen (`ß` → `ss`). So this function checks
/// neither length nor control characters; it only applies the key step of
/// [`normalize`]. For a valid form `f`, `lookup_key(tag, normalize(tag, f)?.normalized())`
/// equals `normalize(tag, f)?.key()`.
pub fn lookup_key(language_tag: &str, normalized_form: &str) -> Result<String, NormalizationError> {
    let profile = Profile::for_tag(language_tag)?;
    Ok(derive_search_key(
        profile,
        &derive_match_key(profile, normalized_form),
    ))
}

/// The key step of `lexeme-normalization/1`, applied to a normalized form.
fn derive_match_key(profile: Profile, normalized: &str) -> String {
    match profile {
        Profile::Arabic => normalized
            .chars()
            .filter(|c| !is_tashkeel(*c))
            .nfc()
            .collect(),
        Profile::Hebrew => normalized
            .chars()
            .filter(|c| !is_niqqud(*c))
            .nfc()
            .collect(),
        Profile::Serbian => transliterate_serbian(normalized).nfc().collect(),
        Profile::Cased | Profile::Russian | Profile::Uncased => normalized.to_owned(),
    }
}

/// The step `lexeme-normalization/2` adds, applied to a match key (FR-001).
///
/// Serbian keys are transliterated again because removing a mark from a
/// precomposed Cyrillic letter outside the Serbian alphabet, such as `ѝ`,
/// leaves a Serbian Cyrillic letter. The kept marks are recomposed first, so a
/// foreign letter with a kept mark, such as `ё`, is not transliterated.
fn derive_search_key(profile: Profile, match_key: &str) -> String {
    match profile {
        Profile::Russian => match_key
            .nfd()
            .filter(|c| !matches!(c, '\u{0300}' | '\u{0301}'))
            .nfc()
            .collect(),
        Profile::Serbian => {
            let mut base = None;
            let unmarked: String = match_key
                .nfd()
                .filter(|&c| {
                    if !is_combining_mark(c) {
                        base = Some(c);
                        return true;
                    }
                    !(is_serbian_tone_mark(c) && base.is_some_and(is_serbian_vowel_or_r))
                })
                .nfc()
                .collect();
            transliterate_serbian(&unmarked).nfc().collect()
        }
        Profile::Cased | Profile::Arabic | Profile::Hebrew | Profile::Uncased => {
            match_key.to_owned()
        }
    }
}

/// Grave, acute, macron, double grave and inverted breve: the Serbian stress
/// and tone marks.
fn is_serbian_tone_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}' | '\u{0301}' | '\u{0304}' | '\u{030F}' | '\u{0311}'
    )
}

/// Vowels and syllabic `r` of a case-folded Serbian key, in both scripts.
fn is_serbian_vowel_or_r(c: char) -> bool {
    matches!(
        c,
        'a' | 'e' | 'i' | 'o' | 'u' | 'r' | 'а' | 'е' | 'и' | 'о' | 'у' | 'р'
    )
}

/// Unicode default full case folding (`CaseFolding.txt` statuses C and F),
/// recomposed to NFC.
fn fold_case(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        fold_scalar(c, &mut out);
    }
    out.nfc().collect()
}

/// Appends the default full case folding of `c` to `out`.
///
/// For every scalar value except those handled explicitly below, default full
/// case folding equals lower-casing the full upper-case mapping: `ß`→`ss`,
/// `ſ`→`s`, `ς`→`σ`, `µ`→`μ`, `ﬁ`→`fi`. The exceptions are exactly:
/// - `ẞ` folds to `ss`, while its lower-case mapping is `ß`;
/// - dotless `ı` has no folding and stays distinct from `i`;
/// - Cherokee folds to the upper-case letters.
fn fold_scalar(c: char, out: &mut String) {
    match c {
        '\u{1E9E}' => out.push_str("ss"),
        '\u{0131}' => out.push(c),
        '\u{13A0}'..='\u{13F5}' | '\u{13F8}'..='\u{13FD}' | '\u{AB70}'..='\u{ABBF}' => {
            out.extend(c.to_uppercase());
        }
        _ => out.extend(c.to_uppercase().flat_map(char::to_lowercase)),
    }
}

/// Arabic harakat, tanwin, shadda, sukun, superscript alef and Quranic
/// annotation marks. Hamza and madda stay when NFC has composed them into
/// a letter such as `أ` or `آ`.
fn is_tashkeel(c: char) -> bool {
    matches!(
        c,
        '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
    )
}

/// Hebrew points and cantillation marks. Maqaf, paseq, sof pasuq and nun
/// hafukha are punctuation and stay.
fn is_niqqud(c: char) -> bool {
    matches!(
        c,
        '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}'..='\u{05C2}' | '\u{05C4}'..='\u{05C5}' | '\u{05C7}'
    )
}

/// Serbian Cyrillic to Gaj's Latin alphabet for case-folded text. The Latin
/// digraph ligatures `ǆ`, `ǉ` and `ǌ` are spelled out so that both scripts
/// produce the same key.
fn transliterate_serbian(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        let latin = match c {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'ђ' => "\u{0111}",
            'е' => "e",
            'ж' => "\u{017E}",
            'з' => "z",
            'и' => "i",
            'ј' => "j",
            'к' => "k",
            'л' => "l",
            'љ' | 'ǉ' => "lj",
            'м' => "m",
            'н' => "n",
            'њ' | 'ǌ' => "nj",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'ћ' => "\u{0107}",
            'у' => "u",
            'ф' => "f",
            'х' => "h",
            'ц' => "c",
            'ч' => "\u{010D}",
            'џ' | 'ǆ' => "d\u{017E}",
            'ш' => "\u{0161}",
            other => {
                out.push(other);
                continue;
            }
        };
        out.push_str(latin);
    }
    out
}
