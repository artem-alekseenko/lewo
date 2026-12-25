//! Joined result of a fallback (028 FR-004, FR-005, FR-006, FR-009, data-model.md,
//! Joined result).
//!
//! The groups are, in this order: the result of the word that answered, the own
//! meanings of the base word that led to it, the own meanings of the earlier result
//! and the own meanings of the typed form. The caller leaves structural notes out of
//! the last three. A `Concept` stays in the first group that holds it; meanings are
//! never merged or changed. The list is ordered by FR-004, limited by FR-006, and its
//! outcome is computed from the joined list (FR-009). Joining reads and writes nothing.

use super::lookup::{LookupRequest, LookupResult, Meaning, outcome, targets};
use super::ports::store::LookupOutcome;
use crate::domain::concept::ConceptId;

/// Maximum number of meanings in a joined result (FR-006, D1).
pub const MAX_JOINED_MEANINGS: usize = 60;

/// The groups of one joined result, in group order.
#[derive(Debug, Clone, Copy)]
pub struct JoinGroups<'a> {
    /// Result of the word that answered, as served for that word.
    pub answered: &'a LookupResult,
    /// Own meanings of the base word that led to the answered word.
    pub led: Option<&'a LookupResult>,
    /// Own meanings of the earlier result.
    pub earlier: Option<&'a LookupResult>,
    /// Own meanings of the typed form.
    pub own: &'a LookupResult,
}

/// Joins `groups` for `request`. Order: translated resolved meanings, translated own
/// meanings, other resolved meanings, other own meanings; resolved words in group
/// order, each word in the order of its own result. Beyond [`MAX_JOINED_MEANINGS`]
/// untranslated resolved meanings are left out from the end, then translated ones;
/// own meanings of the typed form always stay.
#[must_use]
pub fn join_result(request: &LookupRequest, groups: &JoinGroups<'_>) -> LookupResult {
    let resolved = [Some(groups.answered), groups.led, groups.earlier];
    let mut seen: Vec<ConceptId> = Vec::new();
    let mut first_place = |meanings: &[Meaning]| -> Vec<Meaning> {
        meanings
            .iter()
            .filter(|meaning| {
                let new = !seen.contains(&meaning.concept_id);
                if new {
                    seen.push(meaning.concept_id);
                }
                new
            })
            .cloned()
            .collect()
    };
    let resolved_meanings: Vec<Meaning> = resolved
        .iter()
        .flatten()
        .flat_map(|result| first_place(&result.meanings))
        .collect();
    let own = first_place(&groups.own.meanings);

    let (mut resolved_translated, mut resolved_other) = split_translated(resolved_meanings);
    let (own_translated, own_other) = split_translated(own);
    let budget = MAX_JOINED_MEANINGS.saturating_sub(own_translated.len() + own_other.len());
    resolved_translated.truncate(budget);
    resolved_other.truncate(budget - resolved_translated.len());

    let meanings: Vec<Meaning> = resolved_translated
        .into_iter()
        .chain(own_translated)
        .chain(resolved_other)
        .chain(own_other)
        .collect();
    let failed = resolved
        .iter()
        .flatten()
        .chain([&groups.own])
        .any(|result| result.outcome == LookupOutcome::SourceUnavailable);
    LookupResult {
        outcome: outcome(&meanings, &targets(request), failed),
        meanings,
    }
}

/// Meanings with a translation into any requested language, then the others, each in
/// their given order.
fn split_translated(meanings: Vec<Meaning>) -> (Vec<Meaning>, Vec<Meaning>) {
    meanings
        .into_iter()
        .partition(|meaning| !meaning.translations.is_empty())
}
