//! Spelling template of feature 027 (data-model.md "Spelling template",
//! FR-001, FR-002).
//!
//! Two pure functions:
//!
//! - [`read_definition`]: reads the head and the target of a whole
//!   definition by one case-sensitive grammar;
//! - [`oxford_form_condition`]: the condition that an "Oxford … form of"
//!   definition must also meet on headword and target.
//!
//! ```text
//! definition  = head target [explanation] ["."]
//! head        = labels [" standard"] " spelling of "
//!             | "Standard spelling of "
//!             | oxford [" standard"] " form of "
//! labels      = region { (", " | " and " | ", and ") region }
//! oxford      = labels where at least one region names Oxford
//! target      = one or more characters, none of “ ” " ( ) [ ] : ; ,
//!               no space at either end, last character not "."
//! explanation = " (“" one or more characters except “ ” "”)"
//! ```

use super::normalization::normalize;

/// Regions a label may name, as listed in data-model.md.
const REGIONS: [&str; 22] = [
    "Non-Oxford British English",
    "Non-Oxford British",
    "Oxford British English",
    "Oxford British",
    "British English",
    "British",
    "UK",
    "American",
    "US",
    "Canadian",
    "Canada",
    "Commonwealth",
    "Ireland",
    "Australian",
    "Australia",
    "New Zealand",
    "South Africa",
    "India",
    "Malaysia",
    "Singapore",
    "Hong Kong",
    "Philippines",
];

/// Separators between two regions of `labels`.
const SEPARATORS: [&str; 3] = [", and ", ", ", " and "];

/// Characters a target must not contain.
const TARGET_FORBIDDEN: [char; 10] = ['“', '”', '"', '(', ')', '[', ']', ':', ';', ','];

/// Which `head` of the grammar a definition starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellingHead {
    /// `labels [" standard"] " spelling of "` or `"Standard spelling of "`.
    Spelling,
    /// `oxford [" standard"] " form of "`: the target must also pass
    /// [`oxford_form_condition`].
    OxfordForm,
}

/// What the template reads from a definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellingTemplate<'a> {
    /// The whole definition matches; `target` is the word it names.
    Target {
        /// Which head the definition starts with.
        head: SpellingHead,
        /// The target, as written in the definition.
        target: &'a str,
    },
    /// The definition does not start with a complete head.
    NoCandidate,
    /// The definition starts with a head, but the rest is not
    /// `target [explanation] ["."]`.
    UnsupportedEnding,
}

/// Reads the head and the target of `definition`, trimmed, by the grammar of
/// this module.
#[must_use]
pub fn read_definition(definition: &str) -> SpellingTemplate<'_> {
    let definition = definition.trim();
    let Some((head, rest)) = read_head(definition) else {
        return SpellingTemplate::NoCandidate;
    };
    match read_ending(rest) {
        Some(target) => SpellingTemplate::Target { head, target },
        None => SpellingTemplate::UnsupportedEnding,
    }
}

/// Whether an "Oxford … form of" definition of `headword` may name `target`:
/// their match keys differ and become equal when each `z` directly after `i`
/// or `y` is replaced by `s` in both. A word that `lexeme-normalization/2`
/// rejects fails the condition.
#[must_use]
pub fn oxford_form_condition(headword: &str, target: &str) -> bool {
    let (Ok(headword), Ok(target)) = (normalize("en", headword), normalize("en", target)) else {
        return false;
    };
    let (headword, target) = (headword.match_key(), target.match_key());
    headword != target && replace_iz_yz(headword) == replace_iz_yz(target)
}

fn replace_iz_yz(key: &str) -> String {
    let mut previous = None;
    key.chars()
        .map(|c| {
            let mapped = if c == 'z' && matches!(previous, Some('i' | 'y')) {
                's'
            } else {
                c
            };
            previous = Some(c);
            mapped
        })
        .collect()
}

/// The head and the text after it, or `None` when no complete head starts
/// `definition`.
fn read_head(definition: &str) -> Option<(SpellingHead, &str)> {
    if let Some(rest) = definition.strip_prefix("Standard spelling of ") {
        return Some((SpellingHead::Spelling, rest));
    }
    let mut ends = Vec::new();
    read_labels(definition, 0, false, &mut ends);
    ends.into_iter().find_map(|(end, oxford)| {
        let rest = &definition[end..];
        let rest = rest.strip_prefix(" standard").unwrap_or(rest);
        if let Some(rest) = rest.strip_prefix(" spelling of ") {
            Some((SpellingHead::Spelling, rest))
        } else if oxford {
            rest.strip_prefix(" form of ")
                .map(|rest| (SpellingHead::OxfordForm, rest))
        } else {
            None
        }
    })
}

/// Collects every byte offset where `labels`, started at `start`, may end,
/// with whether one of its regions names Oxford.
fn read_labels(text: &str, start: usize, oxford: bool, ends: &mut Vec<(usize, bool)>) {
    for region in REGIONS {
        if !text[start..].starts_with(region) {
            continue;
        }
        let end = start + region.len();
        let oxford = oxford || region.contains("Oxford");
        ends.push((end, oxford));
        for separator in SEPARATORS {
            if text[end..].starts_with(separator) {
                read_labels(text, end + separator.len(), oxford, ends);
            }
        }
    }
}

/// The target of `target [explanation] ["."]`, or `None` when `rest` is not
/// of this form.
fn read_ending(rest: &str) -> Option<&str> {
    let body = rest.strip_suffix('.').unwrap_or(rest);
    let target = match body.find(" (“") {
        Some(start) => {
            let explanation = body[start + " (“".len()..].strip_suffix("”)")?;
            if explanation.is_empty() || explanation.contains(['“', '”']) {
                return None;
            }
            &body[..start]
        }
        None => body,
    };
    let valid = !target.is_empty()
        && !target.contains(TARGET_FORBIDDEN)
        && !target.starts_with(char::is_whitespace)
        && !target.ends_with(char::is_whitespace)
        && !target.ends_with('.');
    valid.then_some(target)
}
