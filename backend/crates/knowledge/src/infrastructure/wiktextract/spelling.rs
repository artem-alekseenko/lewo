//! Spelling links of feature 027 (data-model.md "Structured links", "Tags",
//! "Import counters"; FR-002, FR-004).
//!
//! [`spelling_link`] decides for one English sense without a 025 link whether
//! its definition names a regional spelling of another word. The caller applies
//! the 025 rule first; a sense with a 025 link never reaches this module.
//!
//! A sense whose definition does not start with a complete head of
//! [`crate::domain::spelling_template`] is no candidate. Every candidate gets
//! either a target with its rule or exactly one refusal: the first check that
//! fails, in the order of the counter table, up to `spelling_same_word`. The
//! checks against other lines of the file run later in the import.
//!
//! A refused structured link never falls back to the target of the definition.

use super::model::WiktextractAltOf;
use crate::domain::normalization::{NormalizedForm, normalize};
use crate::domain::spelling_template::{
    SpellingHead, SpellingTemplate, oxford_form_condition, read_definition,
};

/// Rule of a link whose `alt_of` names the target of the definition.
pub const SPELLING_ALT_OF_RULE: &str = "spelling-alt-of/1";

/// Rule of a link read from the definition of a sense without `alt_of`.
pub const SPELLING_GLOSS_RULE: &str = "spelling-gloss/1";

/// Language of headwords and targets.
const ENTRY_LANGUAGE: &str = "en";

/// Tag that names a link; without the field `alt_of` the link is malformed.
const ALT_OF_TAG: &str = "alt-of";

/// Tag group "Link and region".
const LINK_AND_REGION_TAGS: [&str; 16] = [
    ALT_OF_TAG,
    "standard",
    "Standard",
    "US",
    "UK",
    "British",
    "English",
    "Non-Oxford",
    "Oxford",
    "Canada",
    "Commonwealth",
    "Ireland",
    "Australia",
    "New-Zealand",
    "South-Africa",
    "India",
];

/// Tag group "Grammar".
const GRAMMAR_TAGS: [&str; 13] = [
    "countable",
    "uncountable",
    "usually",
    "comparable",
    "not-comparable",
    "singular",
    "plural",
    "plural-only",
    "plural-normally",
    "no-plural",
    "transitive",
    "intransitive",
    "ambitransitive",
];

/// Tag that passes only when a label names `Non-Oxford`: the extractor reads
/// "Non-Oxford … standard" as this tag.
const NONSTANDARD_TAG: &str = "nonstandard";

/// Why a candidate gets no link, in the order of the counter table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpellingRefusal {
    /// `spelling_malformed_link`.
    MalformedLink,
    /// `spelling_ambiguous_link`.
    AmbiguousLink,
    /// `spelling_unsupported_ending`.
    UnsupportedEnding,
    /// `spelling_target_mismatch`.
    TargetMismatch,
    /// `spelling_oxford_form`.
    OxfordForm,
    /// `spelling_refused_tag`.
    RefusedTag,
    /// `spelling_same_word`.
    SameWord,
}

/// A target that passed every check of the mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingTarget {
    /// Display form of the target as the definition writes it.
    pub display_form: String,
    /// Match key of the target (`lexeme-normalization/2`).
    pub match_key: String,
    /// [`SPELLING_ALT_OF_RULE`] or [`SPELLING_GLOSS_RULE`].
    pub rule: &'static str,
}

/// Result of [`spelling_link`] for one sense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellingLink {
    /// The definition does not start with a complete head; nothing is counted.
    NoCandidate,
    /// A candidate whose first failed check is this one.
    Refused(SpellingRefusal),
    /// A candidate that passed checks 1 to 7.
    Target(SpellingTarget),
}

/// Applies checks 1 to 7 of the counter table to one sense of `headword`
/// without a 025 link: its `definition` (the last gloss), its `alt_of` field
/// (`None` when absent) and its tags.
#[must_use]
pub fn spelling_link(
    definition: &str,
    headword: &NormalizedForm,
    alt_of: Option<&[WiktextractAltOf]>,
    tags: &[String],
) -> SpellingLink {
    let template = read_definition(definition);
    if template == SpellingTemplate::NoCandidate {
        return SpellingLink::NoCandidate;
    }
    match checked_target(template, definition, headword, alt_of, tags) {
        Ok(target) => SpellingLink::Target(target),
        Err(refusal) => SpellingLink::Refused(refusal),
    }
}

fn checked_target(
    template: SpellingTemplate<'_>,
    definition: &str,
    headword: &NormalizedForm,
    alt_of: Option<&[WiktextractAltOf]>,
    tags: &[String],
) -> Result<SpellingTarget, SpellingRefusal> {
    // Checks 1 and 2: the structured link.
    let linked = structured_name(alt_of, tags)?;
    // Check 3: the ending. A target that normalization rejects is no word.
    let SpellingTemplate::Target { head, target } = template else {
        return Err(SpellingRefusal::UnsupportedEnding);
    };
    let target =
        normalize(ENTRY_LANGUAGE, target).map_err(|_| SpellingRefusal::UnsupportedEnding)?;
    // Check 4: the structured link names the target of the definition.
    if linked
        .as_ref()
        .is_some_and(|name| name.match_key() != target.match_key())
    {
        return Err(SpellingRefusal::TargetMismatch);
    }
    // Check 5: the condition for "Oxford … form of".
    if head == SpellingHead::OxfordForm
        && !oxford_form_condition(headword.display(), target.display())
    {
        return Err(SpellingRefusal::OxfordForm);
    }
    // Check 6: the closed tag list.
    if !tags_pass(tags, labels_name_non_oxford(definition)) {
        return Err(SpellingRefusal::RefusedTag);
    }
    // Check 7: another word than the headword.
    if target.match_key() == headword.match_key() {
        return Err(SpellingRefusal::SameWord);
    }
    Ok(SpellingTarget {
        display_form: target.display().to_owned(),
        match_key: target.match_key().to_owned(),
        rule: if linked.is_some() {
            SPELLING_ALT_OF_RULE
        } else {
            SPELLING_GLOSS_RULE
        },
    })
}

/// The one name of `alt_of`, `None` when the field is absent and the sense
/// names no link by its tags, or the refusal of the structured link table.
fn structured_name(
    alt_of: Option<&[WiktextractAltOf]>,
    tags: &[String],
) -> Result<Option<NormalizedForm>, SpellingRefusal> {
    let Some(items) = alt_of else {
        return if tags.iter().any(|tag| tag == ALT_OF_TAG) {
            Err(SpellingRefusal::MalformedLink)
        } else {
            Ok(None)
        };
    };
    let mut names = items.iter().map(|item| {
        let word = item.word.as_deref().ok_or(SpellingRefusal::MalformedLink)?;
        normalize(ENTRY_LANGUAGE, word).map_err(|_| SpellingRefusal::MalformedLink)
    });
    let first = names.next().ok_or(SpellingRefusal::MalformedLink)??;
    let mut ambiguous = false;
    for name in names {
        ambiguous |= name?.match_key() != first.match_key();
    }
    if ambiguous {
        return Err(SpellingRefusal::AmbiguousLink);
    }
    Ok(Some(first))
}

/// Whether a label of the head names `Non-Oxford`. No region contains " of ",
/// so the head labels end before the first " of " of the definition.
fn labels_name_non_oxford(definition: &str) -> bool {
    definition
        .trim()
        .split_once(" of ")
        .is_some_and(|(labels, _)| labels.contains("Non-Oxford"))
}

/// Whether every tag is in a group of data-model.md "Tags".
fn tags_pass(tags: &[String], non_oxford: bool) -> bool {
    tags.iter().all(|tag| {
        let tag = tag.as_str();
        LINK_AND_REGION_TAGS.contains(&tag)
            || GRAMMAR_TAGS.contains(&tag)
            || (non_oxford && tag == NONSTANDARD_TAG)
    })
}
