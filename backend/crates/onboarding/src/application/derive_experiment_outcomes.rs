//! Derived experiment outcomes (FR-EXP-017, DM-012, FM-EXP-005, RISK-018, CL-003).
//!
//! Canonical outcomes are derived from counted exposure, the T173 completion
//! projection, and exit product facts. They are not client events and not
//! mutable stored flags. Completion and abandonment are mutually exclusive.
//! `onboarding_exited` may supply one bounded reason and MUST NOT become an
//! independent experiment outcome.

use std::collections::HashSet;
use std::fmt;

use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

use super::deliver_profile_event::{FirstLanguageSetAcceptedV1, LanguageSetId};
use super::ingest_onboarding_event::IngestedOnboardingExitReason;
use crate::domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};

/// Versioned exit-completion-window rule persisted by later analysis snapshots.
pub const OUTCOME_RULE_VERSION: &str = "exit-completion-window-v1";

const OUTCOME_WINDOW_MICROS: i64 = 24 * 60 * 60 * 1_000_000;

/// Counted-exposure facts used as the only experiment-outcome denominator.
///
/// Completion association uses the owner/session/operation/document lineage.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CountedExposureFacts {
    product_user_id: ProductUserId,
    onboarding_session_id: OnboardingSessionId,
    operation_id: OperationId,
    document_id: ScreenDocumentId,
    canonical_exposure_at: ServerInstant,
}

impl CountedExposureFacts {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        operation_id: OperationId,
        document_id: ScreenDocumentId,
        canonical_exposure_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            onboarding_session_id,
            operation_id,
            document_id,
            canonical_exposure_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn operation_id(self) -> OperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn canonical_exposure_at(self) -> ServerInstant {
        self.canonical_exposure_at
    }
}

impl fmt::Debug for CountedExposureFacts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CountedExposureFacts")
            .field("identifiers", &"REDACTED")
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .finish()
    }
}

/// Accepted-first LanguageSet projection associated through owner/session/operation/document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CompletionProjectionFacts {
    language_set_id: LanguageSetId,
    product_user_id: ProductUserId,
    operation_id: OperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    accepted_at: ServerInstant,
}

impl CompletionProjectionFacts {
    #[must_use]
    pub const fn new(
        language_set_id: LanguageSetId,
        product_user_id: ProductUserId,
        operation_id: OperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        accepted_at: ServerInstant,
    ) -> Self {
        Self {
            language_set_id,
            product_user_id,
            operation_id,
            onboarding_session_id,
            document_id,
            accepted_at,
        }
    }

    /// Copy association fields from the versioned T173 delivery event.
    #[must_use]
    pub const fn from_accepted_event(event: &FirstLanguageSetAcceptedV1) -> Self {
        Self::new(
            event.language_set_id(),
            event.product_user_id(),
            event.operation_id(),
            event.onboarding_session_id(),
            event.document_id(),
            event.occurred_at(),
        )
    }

    #[must_use]
    pub const fn language_set_id(self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> OperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn accepted_at(self) -> ServerInstant {
        self.accepted_at
    }
}

impl fmt::Debug for CompletionProjectionFacts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompletionProjectionFacts")
            .field("identifiers", &"REDACTED")
            .field("accepted_at", &self.accepted_at)
            .finish()
    }
}

/// Explicit exit product fact. Unique by owner and session; never an outcome.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExitFact {
    product_user_id: ProductUserId,
    onboarding_session_id: OnboardingSessionId,
    reason: IngestedOnboardingExitReason,
}

impl ExitFact {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        reason: IngestedOnboardingExitReason,
    ) -> Self {
        Self {
            product_user_id,
            onboarding_session_id,
            reason,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn reason(self) -> IngestedOnboardingExitReason {
        self.reason
    }
}

impl fmt::Debug for ExitFact {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExitFact")
            .field("identifiers", &"REDACTED")
            .field("reason", &self.reason)
            .finish()
    }
}

/// Mutually exclusive counted-exposure outcome for the approved 24-hour window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountedExposureOutcomeKind {
    Completed,
    Abandoned {
        exit_reason: Option<IngestedOnboardingExitReason>,
    },
    WindowOpen,
}

impl CountedExposureOutcomeKind {
    #[must_use]
    pub const fn is_completion(self) -> bool {
        matches!(self, Self::Completed)
    }

    #[must_use]
    pub const fn is_abandonment(self) -> bool {
        matches!(self, Self::Abandoned { .. })
    }

    #[must_use]
    pub const fn is_terminal(self) -> bool {
        self.is_completion() || self.is_abandonment()
    }
}

/// One derived outcome keyed by a counted exposure (DM-010 / DM-012).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DerivedCountedExposureOutcome {
    product_user_id: ProductUserId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    kind: CountedExposureOutcomeKind,
}

impl DerivedCountedExposureOutcome {
    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn kind(self) -> CountedExposureOutcomeKind {
        self.kind
    }
}

impl fmt::Debug for DerivedCountedExposureOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DerivedCountedExposureOutcome")
            .field("identifiers", &"REDACTED")
            .field("kind", &self.kind)
            .finish()
    }
}

/// Batch derivation result. Completions without a counted exposure are excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedExperimentOutcomes {
    counted: Vec<DerivedCountedExposureOutcome>,
    unassociated_completion_count: usize,
    unassociated_exit_count: usize,
}

impl DerivedExperimentOutcomes {
    #[must_use]
    pub fn counted_outcomes(&self) -> &[DerivedCountedExposureOutcome] {
        &self.counted
    }

    #[must_use]
    pub fn completed_count(&self) -> usize {
        self.counted
            .iter()
            .filter(|outcome| outcome.kind.is_completion())
            .count()
    }

    #[must_use]
    pub fn abandoned_count(&self) -> usize {
        self.counted
            .iter()
            .filter(|outcome| outcome.kind.is_abandonment())
            .count()
    }

    #[must_use]
    pub fn window_open_count(&self) -> usize {
        self.counted
            .iter()
            .filter(|outcome| matches!(outcome.kind, CountedExposureOutcomeKind::WindowOpen))
            .count()
    }

    #[must_use]
    pub const fn unassociated_completion_count(&self) -> usize {
        self.unassociated_completion_count
    }

    #[must_use]
    pub const fn unassociated_exit_count(&self) -> usize {
        self.unassociated_exit_count
    }
}

/// Closed derivation failures. Variants never carry owner or event bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeriveExperimentOutcomesError {
    #[error("onboarding outcome-rule version is invalid")]
    InvalidOutcomeRuleVersion,
}

/// Derive one mutually exclusive outcome for a counted exposure (FR-EXP-017).
///
/// Non-matching associated facts are ignored. An exit never creates a second
/// outcome and does not mature the window early.
#[must_use]
pub fn derive_counted_exposure_outcome(
    analysis_cutoff: ServerInstant,
    exposure: &CountedExposureFacts,
    associated_completion: Option<&CompletionProjectionFacts>,
    associated_exit: Option<&ExitFact>,
) -> CountedExposureOutcomeKind {
    let completion = associated_completion
        .filter(|projection| completion_matches_exposure(projection, exposure))
        .filter(|projection| {
            accepted_inside_outcome_window(exposure.canonical_exposure_at, projection.accepted_at)
        });
    let exit = associated_exit.filter(|fact| exit_matches_exposure(fact, exposure));
    derive_kind(analysis_cutoff, exposure, completion, exit)
}

/// Derive outcomes for a cutoff using the versioned 24-hour window rule.
///
/// Duplicate counted exposures for the same owner collapse to one outcome.
/// Duplicate exits for the same owner/session collapse to one reason.
/// Completions and exits without a counted exposure are excluded.
pub fn derive_experiment_outcomes(
    outcome_rule_version: &str,
    analysis_cutoff: ServerInstant,
    exposures: &[CountedExposureFacts],
    completions: &[CompletionProjectionFacts],
    exits: &[ExitFact],
) -> Result<DerivedExperimentOutcomes, DeriveExperimentOutcomesError> {
    if outcome_rule_version != OUTCOME_RULE_VERSION {
        return Err(DeriveExperimentOutcomesError::InvalidOutcomeRuleVersion);
    }

    let unique_exposures = unique_exposures(exposures);
    let unique_completions = unique_completions(completions);
    let unique_exits = unique_exits(exits);

    let mut counted = Vec::with_capacity(unique_exposures.len());
    let mut associated_language_sets = HashSet::new();
    let mut associated_exit_keys = HashSet::new();

    for exposure in &unique_exposures {
        let matching_completions: Vec<&CompletionProjectionFacts> = unique_completions
            .iter()
            .filter(|projection| completion_matches_exposure(projection, exposure))
            .collect();
        for projection in &matching_completions {
            associated_language_sets.insert(projection.language_set_id.as_bytes());
        }
        let in_window = matching_completions
            .iter()
            .copied()
            .filter(|projection| {
                accepted_inside_outcome_window(
                    exposure.canonical_exposure_at,
                    projection.accepted_at,
                )
            })
            .min_by_key(|projection| projection.accepted_at.as_unix_micros());
        let matching_exit = unique_exits
            .iter()
            .find(|fact| exit_matches_exposure(fact, exposure));
        if let Some(exit) = matching_exit {
            associated_exit_keys.insert(exit_key(exit));
        }
        counted.push(DerivedCountedExposureOutcome {
            product_user_id: exposure.product_user_id,
            onboarding_session_id: exposure.onboarding_session_id,
            document_id: exposure.document_id,
            kind: derive_kind(analysis_cutoff, exposure, in_window, matching_exit),
        });
    }

    let unassociated_completion_count = unique_completions
        .iter()
        .filter(|projection| {
            !associated_language_sets.contains(&projection.language_set_id.as_bytes())
        })
        .count();
    let unassociated_exit_count = unique_exits
        .iter()
        .filter(|fact| !associated_exit_keys.contains(&exit_key(fact)))
        .count();

    Ok(DerivedExperimentOutcomes {
        counted,
        unassociated_completion_count,
        unassociated_exit_count,
    })
}

fn derive_kind(
    analysis_cutoff: ServerInstant,
    exposure: &CountedExposureFacts,
    in_window_completion: Option<&CompletionProjectionFacts>,
    associated_exit: Option<&ExitFact>,
) -> CountedExposureOutcomeKind {
    if in_window_completion.is_some() {
        return CountedExposureOutcomeKind::Completed;
    }
    if !outcome_window_mature(exposure.canonical_exposure_at, analysis_cutoff) {
        return CountedExposureOutcomeKind::WindowOpen;
    }
    CountedExposureOutcomeKind::Abandoned {
        exit_reason: associated_exit.map(|fact| fact.reason()),
    }
}

fn completion_matches_exposure(
    projection: &CompletionProjectionFacts,
    exposure: &CountedExposureFacts,
) -> bool {
    projection.product_user_id == exposure.product_user_id
        && projection.onboarding_session_id == exposure.onboarding_session_id
        && projection.operation_id == exposure.operation_id
        && projection.document_id == exposure.document_id
}

fn exit_matches_exposure(fact: &ExitFact, exposure: &CountedExposureFacts) -> bool {
    fact.product_user_id == exposure.product_user_id
        && fact.onboarding_session_id == exposure.onboarding_session_id
}

fn accepted_inside_outcome_window(
    canonical_exposure_at: ServerInstant,
    accepted_at: ServerInstant,
) -> bool {
    let start = canonical_exposure_at.as_unix_micros();
    let accepted = accepted_at.as_unix_micros();
    let Some(end) = start.checked_add(OUTCOME_WINDOW_MICROS) else {
        return false;
    };
    accepted >= start && accepted < end
}

fn outcome_window_mature(canonical_exposure_at: ServerInstant, cutoff: ServerInstant) -> bool {
    let Some(end) = canonical_exposure_at
        .as_unix_micros()
        .checked_add(OUTCOME_WINDOW_MICROS)
    else {
        return false;
    };
    cutoff.as_unix_micros() >= end
}

fn unique_exposures(exposures: &[CountedExposureFacts]) -> Vec<CountedExposureFacts> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for exposure in exposures {
        if seen.insert(*exposure.product_user_id.as_bytes()) {
            unique.push(*exposure);
        }
    }
    unique
}

fn unique_completions(completions: &[CompletionProjectionFacts]) -> Vec<CompletionProjectionFacts> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for projection in completions {
        if seen.insert(projection.language_set_id.as_bytes()) {
            unique.push(*projection);
        }
    }
    unique
}

fn unique_exits(exits: &[ExitFact]) -> Vec<ExitFact> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for fact in exits {
        if seen.insert(exit_key(fact)) {
            unique.push(*fact);
        }
    }
    unique
}

fn exit_key(fact: &ExitFact) -> ([u8; 16], [u8; 16]) {
    (
        *fact.product_user_id.as_bytes(),
        fact.onboarding_session_id.as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::deliver_profile_event::{
        FIRST_LANGUAGE_SET_ACCEPTED_V1, ProfileCompletionSourceEventId,
    };
    use crate::application::ports::OUTCOME_WINDOW;

    const NOW_MICROS: i64 = 1_800_000_000_000_000;
    const EVENT_VERSION: i32 = 1;
    const FIRST_LANGUAGE_SET_VERSION: u32 = 1;

    fn instant(delta_micros: i64) -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS + delta_micros)
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn user() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x21))
    }

    fn session() -> OnboardingSessionId {
        OnboardingSessionId::from_bytes(uuid_bytes(0x22))
    }

    fn document() -> ScreenDocumentId {
        ScreenDocumentId::from_bytes(uuid_bytes(0x23))
    }

    fn operation() -> OperationId {
        OperationId::from_bytes(uuid_bytes(0x24))
    }

    fn language_set() -> LanguageSetId {
        LanguageSetId::from_bytes(uuid_bytes(0x25))
    }

    fn other_operation() -> OperationId {
        OperationId::from_bytes(uuid_bytes(0x34))
    }

    fn exposure() -> CountedExposureFacts {
        CountedExposureFacts::new(user(), session(), operation(), document(), instant(0))
    }

    fn completion_at(accepted_at: ServerInstant) -> CompletionProjectionFacts {
        CompletionProjectionFacts::new(
            language_set(),
            user(),
            operation(),
            session(),
            document(),
            accepted_at,
        )
    }

    fn exit_fact() -> ExitFact {
        ExitFact::new(
            user(),
            session(),
            IngestedOnboardingExitReason::UserSelectedExit,
        )
    }

    fn derive(
        cutoff: ServerInstant,
        exposures: &[CountedExposureFacts],
        completions: &[CompletionProjectionFacts],
        exits: &[ExitFact],
    ) -> DerivedExperimentOutcomes {
        derive_experiment_outcomes(OUTCOME_RULE_VERSION, cutoff, exposures, completions, exits)
            .expect("reviewed outcome rule")
    }

    fn assert_exclusive(kind: CountedExposureOutcomeKind) {
        assert!(
            !(kind.is_completion() && kind.is_abandonment()),
            "completion and abandonment must be mutually exclusive: {kind:?}"
        );
    }

    #[test]
    fn reviewed_outcome_window_is_twenty_four_hours() {
        assert_eq!(OUTCOME_WINDOW.as_secs(), 24 * 60 * 60);
        assert_eq!(
            u128::try_from(OUTCOME_WINDOW_MICROS).expect("window micros"),
            OUTCOME_WINDOW.as_micros()
        );
    }

    #[test]
    fn unknown_outcome_rule_version_is_rejected() {
        assert_eq!(
            derive_experiment_outcomes("unknown-v1", instant(OUTCOME_WINDOW_MICROS), &[], &[], &[])
                .err(),
            Some(DeriveExperimentOutcomesError::InvalidOutcomeRuleVersion)
        );
    }

    #[test]
    fn in_window_completion_is_completion_not_abandonment() {
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure()],
            &[completion_at(instant(1))],
            &[],
        );
        assert_eq!(outcomes.completed_count(), 1);
        assert_eq!(outcomes.abandoned_count(), 0);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Completed
        );
        assert_exclusive(outcomes.counted_outcomes()[0].kind());
    }

    #[test]
    fn completion_at_canonical_exposure_at_is_in_window() {
        let kind = derive_counted_exposure_outcome(
            instant(OUTCOME_WINDOW_MICROS),
            &exposure(),
            Some(&completion_at(instant(0))),
            None,
        );
        assert_eq!(kind, CountedExposureOutcomeKind::Completed);
        assert_exclusive(kind);
    }

    #[test]
    fn completion_at_window_end_is_not_in_window() {
        let kind = derive_counted_exposure_outcome(
            instant(OUTCOME_WINDOW_MICROS),
            &exposure(),
            Some(&completion_at(instant(OUTCOME_WINDOW_MICROS))),
            None,
        );
        assert_eq!(
            kind,
            CountedExposureOutcomeKind::Abandoned { exit_reason: None }
        );
        assert_exclusive(kind);
    }

    #[test]
    fn exit_then_in_window_completion_counts_completion_only() {
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure()],
            &[completion_at(instant(60 * 1_000_000))],
            &[exit_fact()],
        );
        assert_eq!(outcomes.completed_count(), 1);
        assert_eq!(outcomes.abandoned_count(), 0);
        assert_eq!(outcomes.counted_outcomes().len(), 1);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Completed
        );
        assert_exclusive(outcomes.counted_outcomes()[0].kind());
    }

    #[test]
    fn first_exit_reason_wins_when_the_same_session_is_retried() {
        let later = ExitFact::new(
            user(),
            session(),
            IngestedOnboardingExitReason::UserNavigatedAway,
        );
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure()],
            &[],
            &[exit_fact(), later],
        );
        assert_eq!(outcomes.abandoned_count(), 1);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
        );
    }

    #[test]
    fn one_hundred_exit_retries_derive_one_abandonment_after_window() {
        let retries = vec![exit_fact(); 100];
        let outcomes = derive(instant(OUTCOME_WINDOW_MICROS), &[exposure()], &[], &retries);
        assert_eq!(outcomes.counted_outcomes().len(), 1);
        assert_eq!(outcomes.abandoned_count(), 1);
        assert_eq!(outcomes.completed_count(), 0);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
        );
        assert_exclusive(outcomes.counted_outcomes()[0].kind());
    }

    #[test]
    fn exit_only_before_window_matures_is_not_abandonment() {
        let kind = derive_counted_exposure_outcome(
            instant(OUTCOME_WINDOW_MICROS - 1),
            &exposure(),
            None,
            Some(&exit_fact()),
        );
        assert_eq!(kind, CountedExposureOutcomeKind::WindowOpen);
        assert!(!kind.is_completion());
        assert!(!kind.is_abandonment());
        assert!(!kind.is_terminal());
    }

    #[test]
    fn mature_window_without_completion_is_one_abandonment() {
        let outcomes = derive(instant(OUTCOME_WINDOW_MICROS), &[exposure()], &[], &[]);
        assert_eq!(outcomes.abandoned_count(), 1);
        assert_eq!(outcomes.completed_count(), 0);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Abandoned { exit_reason: None }
        );
    }

    #[test]
    fn out_of_window_completion_is_abandonment_not_completion() {
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure()],
            &[completion_at(instant(OUTCOME_WINDOW_MICROS + 1))],
            &[exit_fact()],
        );
        assert_eq!(outcomes.completed_count(), 0);
        assert_eq!(outcomes.abandoned_count(), 1);
        assert_eq!(outcomes.unassociated_completion_count(), 0);
        assert_eq!(
            outcomes.counted_outcomes()[0].kind(),
            CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
        );
        assert_exclusive(outcomes.counted_outcomes()[0].kind());
    }

    #[test]
    fn completion_without_counted_exposure_is_excluded() {
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[],
            &[completion_at(instant(1))],
            &[],
        );
        assert!(outcomes.counted_outcomes().is_empty());
        assert_eq!(outcomes.completed_count(), 0);
        assert_eq!(outcomes.abandoned_count(), 0);
        assert_eq!(outcomes.unassociated_completion_count(), 1);
    }

    #[test]
    fn exit_without_counted_exposure_is_not_an_outcome() {
        let outcomes = derive(instant(OUTCOME_WINDOW_MICROS), &[], &[], &[exit_fact()]);
        assert!(outcomes.counted_outcomes().is_empty());
        assert_eq!(outcomes.abandoned_count(), 0);
        assert_eq!(outcomes.unassociated_exit_count(), 1);
    }

    #[test]
    fn duplicate_counted_exposures_collapse_to_one_outcome() {
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure(), exposure()],
            &[],
            &[exit_fact(), exit_fact()],
        );
        assert_eq!(outcomes.counted_outcomes().len(), 1);
        assert_eq!(outcomes.abandoned_count(), 1);
    }

    #[test]
    fn mismatched_completion_does_not_count() {
        let other = CompletionProjectionFacts::new(
            language_set(),
            user(),
            operation(),
            OnboardingSessionId::from_bytes(uuid_bytes(0x99)),
            document(),
            instant(1),
        );
        let kind = derive_counted_exposure_outcome(
            instant(OUTCOME_WINDOW_MICROS),
            &exposure(),
            Some(&other),
            None,
        );
        assert_eq!(
            kind,
            CountedExposureOutcomeKind::Abandoned { exit_reason: None }
        );
    }

    #[test]
    fn mismatched_operation_id_completion_is_excluded() {
        let other = CompletionProjectionFacts::new(
            language_set(),
            user(),
            other_operation(),
            session(),
            document(),
            instant(1),
        );
        let kind = derive_counted_exposure_outcome(
            instant(OUTCOME_WINDOW_MICROS),
            &exposure(),
            Some(&other),
            None,
        );
        assert_eq!(
            kind,
            CountedExposureOutcomeKind::Abandoned { exit_reason: None }
        );
        assert!(!kind.is_completion());
        let outcomes = derive(instant(OUTCOME_WINDOW_MICROS), &[exposure()], &[other], &[]);
        assert_eq!(outcomes.completed_count(), 0);
        assert_eq!(outcomes.abandoned_count(), 1);
        assert_eq!(outcomes.unassociated_completion_count(), 1);
    }

    #[test]
    fn from_accepted_event_copies_t173_association_fields() {
        let event = FirstLanguageSetAcceptedV1::try_from_versioned(
            FIRST_LANGUAGE_SET_ACCEPTED_V1,
            EVENT_VERSION,
            FIRST_LANGUAGE_SET_VERSION,
            ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x31)),
            language_set(),
            user(),
            instant(5),
            operation(),
            session(),
            document(),
            crate::domain::screen_document::CorrelationId::from_bytes(uuid_bytes(0x32)),
        )
        .expect("versioned event");
        let projection = CompletionProjectionFacts::from_accepted_event(&event);
        assert_eq!(projection.language_set_id(), event.language_set_id());
        assert_eq!(projection.product_user_id(), event.product_user_id());
        assert_eq!(projection.operation_id(), event.operation_id());
        assert_eq!(
            projection.onboarding_session_id(),
            event.onboarding_session_id()
        );
        assert_eq!(projection.document_id(), event.document_id());
        assert_eq!(projection.accepted_at(), event.occurred_at());
        assert_eq!(exposure().operation_id(), projection.operation_id());
        let outcomes = derive(
            instant(OUTCOME_WINDOW_MICROS),
            &[exposure()],
            &[projection],
            &[],
        );
        assert_eq!(outcomes.completed_count(), 1);
    }

    #[test]
    fn debug_redacts_identifiers_and_errors_omit_bytes() {
        let rendered = format!("{:?} {:?}", exposure(), completion_at(instant(1)));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("21212121"));
        let error = DeriveExperimentOutcomesError::InvalidOutcomeRuleVersion;
        let error_text = format!("{error:?} {error}");
        let lower = error_text.to_ascii_lowercase();
        assert!(!lower.contains("postgres"));
        assert!(!lower.contains("21212121"));
    }

    #[test]
    fn fixture_matrix_never_emits_both_completion_and_abandonment() {
        let cutoffs = [
            instant(0),
            instant(OUTCOME_WINDOW_MICROS - 1),
            instant(OUTCOME_WINDOW_MICROS),
        ];
        let completions = [None, Some(instant(0)), Some(instant(OUTCOME_WINDOW_MICROS))];
        for cutoff in cutoffs {
            for accepted in completions {
                for with_exit in [false, true] {
                    let completion = accepted.map(completion_at);
                    let exit = exit_fact();
                    let kind = derive_counted_exposure_outcome(
                        cutoff,
                        &exposure(),
                        completion.as_ref(),
                        with_exit.then_some(&exit),
                    );
                    assert_exclusive(kind);
                    if kind.is_completion() {
                        assert_ne!(
                            kind,
                            CountedExposureOutcomeKind::Abandoned {
                                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
                            }
                        );
                    }
                }
            }
        }
    }
}
