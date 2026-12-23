//! Rule `wordnet-link/1` and the linked prefix of feature 020 (FR-014, research.md R5).
//!
//! - [`link_senses`]: links WordNet senses of one English word to its dictionary
//!   meanings. Only a clear mutual match links; everything else is unresolved.
//! - [`linked_prefix`]: the counted senses of the word, by count, from the top
//!   while each sense is linked and its count differs from the next one.
//!
//! Both are pure functions over the senses and meanings of one English word.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::domain::lexeme::LexicalCategory;

/// Version of the link rule, recorded with a build (FR-017).
pub const LINK_RULE: &str = "wordnet-link/1";

/// Stop words of the rule, compared after stemming.
const STOP_WORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "of",
    "to",
    "in",
    "or",
    "and",
    "for",
    "by",
    "with",
    "on",
    "at",
    "as",
    "is",
    "be",
    "that",
    "which",
    "from",
    "it",
    "its",
    "something",
    "someone",
    "somebody",
    "one",
    "used",
    "being",
    "having",
    "not",
    "any",
    "etc",
];

/// One WordNet sense of the English word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordnetSense<'a> {
    /// WordNet part of speech: `n`, `v`, `a`, `s` or `r`.
    pub pos: &'a str,
    /// The synset gloss; only the text before the first `; "` is compared.
    pub gloss: &'a str,
    /// SemCor count; `None` when not counted, which means unknown.
    pub tag_count: Option<u32>,
}

/// One dictionary meaning of the English word, translated or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DictionaryMeaning<'a> {
    pub category: LexicalCategory,
    pub gloss: &'a str,
}

/// For each sense, the index of the dictionary meaning it is linked to, or
/// `None` when unresolved.
///
/// A sense and a meaning of the same part of speech are linked when they share
/// at least two stems, their Jaccard index is at least 0.4, each is the single
/// best match of the other and the second-best meaning of the sense has at most
/// half the index. One meaning on each side is not a reason to link.
#[must_use]
pub fn link_senses(
    senses: &[WordnetSense<'_>],
    meanings: &[DictionaryMeaning<'_>],
) -> Vec<Option<usize>> {
    let sense_stems: Vec<BTreeSet<String>> = senses
        .iter()
        .map(|sense| stems(definition(sense.gloss)))
        .collect();
    let meaning_stems: Vec<BTreeSet<String>> = meanings
        .iter()
        .map(|meaning| stems(meaning.gloss))
        .collect();
    let category = |sense: &WordnetSense<'_>| wordnet_category(sense.pos);

    senses
        .iter()
        .enumerate()
        .map(|(sense_index, sense)| {
            let category = category(sense)?;
            let mut scored: Vec<(usize, Score)> = meanings
                .iter()
                .enumerate()
                .filter(|(_, meaning)| meaning.category == category)
                .map(|(index, _)| {
                    (
                        index,
                        Score::of(&sense_stems[sense_index], &meaning_stems[index]),
                    )
                })
                .collect();
            scored.sort_by(|left, right| right.1.compare(left.1));
            let (best_index, best) = *scored.first()?;
            if best.shared < 2 || !best.at_least_two_fifths() {
                return None;
            }
            if let Some((_, second)) = scored.get(1)
                && !second.at_most_half_of(best)
            {
                return None;
            }
            // The meaning's single best sense must be this one.
            let rival = senses.iter().enumerate().any(|(other_index, other)| {
                other_index != sense_index
                    && wordnet_category(other.pos) == Some(category)
                    && Score::of(&sense_stems[other_index], &meaning_stems[best_index])
                        .compare(best)
                        != Ordering::Less
            });
            (!rival).then_some(best_index)
        })
        .collect()
}

/// Indices of the senses in the linked prefix, rank 1 first.
///
/// `links` is the result of [`link_senses`] for the same senses. Counted senses
/// are sorted by count descending; ranks are given from the top while the sense
/// is linked and its count differs from the next count. Senses without a count
/// are never ranked.
#[must_use]
pub fn linked_prefix(senses: &[WordnetSense<'_>], links: &[Option<usize>]) -> Vec<usize> {
    let mut counted: Vec<(usize, u32)> = senses
        .iter()
        .enumerate()
        .filter_map(|(index, sense)| sense.tag_count.map(|count| (index, count)))
        .collect();
    counted.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));

    let mut prefix = Vec::new();
    for (position, &(index, count)) in counted.iter().enumerate() {
        let linked = links.get(index).copied().flatten().is_some();
        let tied = counted
            .get(position + 1)
            .is_some_and(|&(_, next)| next == count);
        if !linked || tied {
            break;
        }
        prefix.push(index);
    }
    prefix
}

/// Dictionary category of a WordNet part of speech.
fn wordnet_category(pos: &str) -> Option<LexicalCategory> {
    match pos {
        "n" => Some(LexicalCategory::Noun),
        "v" => Some(LexicalCategory::Verb),
        "a" | "s" => Some(LexicalCategory::Adjective),
        "r" => Some(LexicalCategory::Adverb),
        _ => None,
    }
}

/// The definition of a WordNet gloss: the text before the first `; "`.
fn definition(gloss: &str) -> &str {
    gloss
        .split_once("; \"")
        .map_or(gloss, |(definition, _)| definition)
}

/// Stems of a text without stop words.
fn stems(text: &str) -> BTreeSet<String> {
    let stop: BTreeSet<&str> = STOP_WORDS.iter().map(|word| stem(word)).collect();
    text.to_lowercase()
        .split(|character: char| !character.is_ascii_lowercase())
        .filter(|token| !token.is_empty())
        .map(stem)
        .filter(|stem| !stop.contains(stem))
        .map(str::to_owned)
        .collect()
}

/// Removes one final `ing`, `ed`, `es`, `s` or `e`, tried in that order.
fn stem(token: &str) -> &str {
    ["ing", "ed", "es", "s", "e"]
        .iter()
        .find_map(|suffix| token.strip_suffix(suffix))
        .unwrap_or(token)
}

/// Shared stems and size of the union of two stem sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Score {
    shared: usize,
    union: usize,
}

impl Score {
    fn of(left: &BTreeSet<String>, right: &BTreeSet<String>) -> Self {
        let shared = left.intersection(right).count();
        Self {
            shared,
            union: left.len() + right.len() - shared,
        }
    }

    /// Jaccard index of at least 0.4.
    fn at_least_two_fifths(self) -> bool {
        self.union > 0 && self.shared * 5 >= self.union * 2
    }

    /// Compares Jaccard indexes exactly; an empty union counts as zero.
    fn compare(self, other: Self) -> Ordering {
        (self.shared * other.union.max(1)).cmp(&(other.shared * self.union.max(1)))
    }

    /// Jaccard index of at most half of `best`'s.
    fn at_most_half_of(self, best: Self) -> bool {
        self.union == 0 || self.shared * 2 * best.union <= best.shared * self.union
    }
}
