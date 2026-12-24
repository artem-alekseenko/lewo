//! Structural notes of a form (028 FR-002, FM-002, data-model.md, Structural note).
//!
//! A meaning is a structural note only when it has no translation, its gloss equals
//! the gloss of a form link of the same form, and the whole gloss is the fixed
//! wording `<relation> of <word><tail>` for the kind of that link and its word.
//! Every other meaning is an own meaning. The gloss never decides the relation:
//! the link states it, and the wording only confirms that nothing else is said.

use super::ports::{FormLink, FormLinkKind};
use crate::domain::sense::Gloss;

/// Relations allowed for a link to a base word.
const INFLECTION_RELATIONS: &[&str] = &[
    "plural",
    "singular",
    "past",
    "simple past",
    "past participle",
    "simple past and past participle",
    "present participle",
    "gerund",
    "present participle and gerund",
    "third-person singular simple present indicative",
    "second-person singular simple present indicative",
    "second-person singular simple past indicative",
    "comparative form",
    "superlative form",
];

/// Relations allowed for a link to a full word.
const ALTERNATIVE_RELATIONS: &[&str] = &[
    "alternative form",
    "alternative spelling",
    "abbreviation",
    "initialism",
    "acronym",
    "clipping",
    "ellipsis",
];

/// Whether a meaning with this English `gloss` is a structural note of a form with
/// these `links`. `translated` tells whether the meaning has any translation in the
/// result; a translated meaning is never a note.
#[must_use]
pub fn is_structural_note(gloss: &Gloss, translated: bool, links: &[FormLink]) -> bool {
    !translated
        && links
            .iter()
            .any(|link| link.gloss == *gloss && states_only_the_link(gloss.as_str(), link))
}

fn states_only_the_link(text: &str, link: &FormLink) -> bool {
    let relations = match link.kind {
        FormLinkKind::Inflection => INFLECTION_RELATIONS,
        FormLinkKind::Alternative => ALTERNATIVE_RELATIONS,
    };
    relations.iter().any(|relation| {
        strip_relation(text, relation)
            .and_then(|rest| rest.strip_prefix(" of "))
            .and_then(|rest| rest.strip_prefix(link.word.as_str()))
            .is_some_and(|tail| is_allowed_tail(tail, &link.word))
    })
}

/// Strips `relation` from the start of `text`; its first letter may be upper case.
fn strip_relation<'a>(text: &'a str, relation: &str) -> Option<&'a str> {
    let mut chars = relation.chars();
    let first = chars.next()?;
    text.strip_prefix(first)
        .or_else(|| text.strip_prefix(first.to_ascii_uppercase()))?
        .strip_prefix(chars.as_str())
}

/// Nothing, ` (“…”)`, `: more <word>` or `: most <word>`, each with or without a
/// final full stop.
fn is_allowed_tail(tail: &str, word: &str) -> bool {
    let tail = tail.strip_suffix('.').unwrap_or(tail);
    if tail.is_empty() {
        return true;
    }
    if let Some(quoted) = tail
        .strip_prefix(" (\u{201c}")
        .and_then(|rest| rest.strip_suffix("\u{201d})"))
    {
        return !quoted.is_empty() && !quoted.contains(['\u{201c}', '\u{201d}']);
    }
    tail.strip_prefix(": more ")
        .or_else(|| tail.strip_prefix(": most "))
        == Some(word)
}
