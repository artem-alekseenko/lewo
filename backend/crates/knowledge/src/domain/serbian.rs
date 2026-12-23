//! Serbian rules of feature 020 (data-model.md "Serbian rules", FR-007, FR-008).
//!
//! Two pure functions:
//!
//! - [`ekavian_counterparts`]: the ekavian counterparts of a rule 2 search key
//!   in Latin letters, where one or all occurrences of `ije` or `je` become `e`;
//! - [`derive_latin`]: the `sr-cyrl-latn/1` Latin display form of a Serbian
//!   Cyrillic display form.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Versioned identifier of the Cyrillic to Latin derivation, recorded with
/// derived rows and their sense provenance.
pub const SERBIAN_DERIVATION_RULE: &str = "sr-cyrl-latn/1";

/// Ekavian counterparts of a Serbian search key in Latin letters.
///
/// Occurrences of `ije` or `je` are found from left to right without overlap,
/// `ije` taking precedence where both start. Each counterpart replaces one
/// occurrence, or all of them, by `e`. The result is sorted, has no duplicates
/// and is empty when the key has no occurrence. A form is dropped when one of
/// its counterparts is listed for the same meaning; this function only lists
/// the candidates.
#[must_use]
pub fn ekavian_counterparts(search_key: &str) -> Vec<String> {
    let mut occurrences = Vec::new();
    let mut index = 0;
    while index < search_key.len() {
        let rest = &search_key[index..];
        let length = if rest.starts_with("ije") {
            3
        } else if rest.starts_with("je") {
            2
        } else {
            index += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        occurrences.push(index..index + length);
        index += length;
    }

    let replace = |ranges: &[std::ops::Range<usize>]| {
        let mut out = String::with_capacity(search_key.len());
        let mut start = 0;
        for range in ranges {
            out.push_str(&search_key[start..range.start]);
            out.push('e');
            start = range.end;
        }
        out.push_str(&search_key[start..]);
        out
    };

    let mut counterparts: Vec<String> = occurrences
        .iter()
        .map(|range| replace(std::slice::from_ref(range)))
        .collect();
    if occurrences.len() > 1 {
        counterparts.push(replace(&occurrences));
    }
    counterparts.sort();
    counterparts.dedup();
    counterparts
}

/// Latin display form of a Serbian Cyrillic display form (`sr-cyrl-latn/1`).
///
/// `Љ`, `Њ` and `Џ` become `LJ`, `NJ` and `DŽ` when the previous or next
/// letter is upper case, otherwise `Lj`, `Nj` and `Dž`. Stress and tone marks
/// stay on their vowel or `р`. Digits, spaces and punctuation pass unchanged.
/// Returns `None` when the form has a letter outside the Serbian Cyrillic
/// alphabet (Latin, foreign Cyrillic such as `й` or `ё`), a mark on any other
/// letter, or no Cyrillic letter at all.
#[must_use]
pub fn derive_latin(display_form: &str) -> Option<String> {
    let chars: Vec<char> = display_form.nfd().collect();
    let mut out = String::with_capacity(display_form.len() * 2);
    let mut base: Option<char> = None;
    let mut transliterated = false;

    for (index, &c) in chars.iter().enumerate() {
        if is_combining_mark(c) {
            let on_vowel_or_r = base.is_some_and(|b| {
                b.to_lowercase()
                    .all(|l| matches!(l, 'а' | 'е' | 'и' | 'о' | 'у' | 'р'))
            });
            if !(is_tone_mark(c) && on_vowel_or_r) {
                return None;
            }
            out.push(c);
            continue;
        }
        base = Some(c);
        if !c.is_alphabetic() {
            out.push(c);
            continue;
        }

        let lower = c.to_lowercase().next().unwrap_or(c);
        let latin = latin_letter(lower)?;
        transliterated = true;
        if !c.is_uppercase() {
            out.push_str(latin);
            continue;
        }
        let mut letters = latin.chars();
        let first = letters.next().unwrap_or_default();
        out.extend(first.to_uppercase());
        let rest = letters.as_str();
        if rest.is_empty() {
            continue;
        }
        if neighbor_is_upper(chars[..index].iter().rev())
            || neighbor_is_upper(chars[index + 1..].iter())
        {
            out.extend(rest.chars().flat_map(char::to_uppercase));
        } else {
            out.push_str(rest);
        }
    }

    transliterated.then(|| out.nfc().collect())
}

/// Whether the first base character of `chars`, marks skipped, is an upper
/// case letter.
fn neighbor_is_upper<'a>(mut chars: impl Iterator<Item = &'a char>) -> bool {
    chars
        .find(|c| !is_combining_mark(**c))
        .is_some_and(|c| c.is_alphabetic() && c.is_uppercase())
}

/// Grave, acute, macron, double grave and inverted breve.
fn is_tone_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}' | '\u{0301}' | '\u{0304}' | '\u{030F}' | '\u{0311}'
    )
}

/// Gaj's Latin spelling of a lower case letter of the Serbian Cyrillic
/// alphabet, or `None` for any other letter.
fn latin_letter(c: char) -> Option<&'static str> {
    Some(match c {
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
        'љ' => "lj",
        'м' => "m",
        'н' => "n",
        'њ' => "nj",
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
        'џ' => "d\u{017E}",
        'ш' => "\u{0161}",
        _ => return None,
    })
}
