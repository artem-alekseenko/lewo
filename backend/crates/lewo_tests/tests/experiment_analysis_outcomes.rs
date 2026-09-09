//! T182 experiment-analysis outcome exclusivity (`experiment_analysis_*`).
//!
//! Fixture family `outcome/exit-completion-window` (AC-US3-007, RISK-018,
//! DM-012, FR-EXP-017, FM-EXP-005, quickstart §8): counted exposure is the only
//! denominator; in-window first LanguageSet is one completion; mature no-completion
//! is one abandonment; exit retries, exit-then-in-window completion, and
//! out-of-window completion stay mutually exclusive; `onboarding_exited` is never
//! an independent outcome. Event-ID retries remain T165. Analysis *decisions*
//! (winner, guardrails, backlog watermark) remain T183.

use anyhow::{Result, ensure};
use onboarding::application::ports::OUTCOME_WINDOW;
use onboarding::application::{
    CompletionProjectionFacts, CountedExposureFacts, CountedExposureOutcomeKind, ExitFact,
    IngestedOnboardingExitReason, LanguageSetId, OUTCOME_RULE_VERSION,
    derive_counted_exposure_outcome, derive_experiment_outcomes,
};
use onboarding::domain::screen_document::{OnboardingSessionId, OperationId, ScreenDocumentId};
use shared_kernel::{ProductUserId, ServerInstant};

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const EXIT_RETRY_COUNT: usize = 100;

fn outcome_window_micros() -> i64 {
    i64::try_from(OUTCOME_WINDOW.as_micros()).expect("reviewed 24h window fits i64")
}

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

fn mature_cutoff() -> ServerInstant {
    instant(outcome_window_micros())
}

fn derive(
    cutoff: ServerInstant,
    exposures: &[CountedExposureFacts],
    completions: &[CompletionProjectionFacts],
    exits: &[ExitFact],
) -> Result<onboarding::application::DerivedExperimentOutcomes> {
    derive_experiment_outcomes(OUTCOME_RULE_VERSION, cutoff, exposures, completions, exits)
        .map_err(|error| anyhow::anyhow!("reviewed outcome rule: {error}"))
}

fn assert_exclusive(kind: CountedExposureOutcomeKind) -> Result<()> {
    ensure!(
        !(kind.is_completion() && kind.is_abandonment()),
        "completion and abandonment must be mutually exclusive: {kind:?}"
    );
    Ok(())
}

#[test]
fn experiment_analysis_only_counted_exposure_enters_the_denominator() -> Result<()> {
    let outcomes = derive(
        mature_cutoff(),
        &[],
        &[completion_at(instant(1))],
        &[exit_fact()],
    )?;
    ensure!(
        outcomes.counted_outcomes().is_empty(),
        "no counted exposure must contribute zero outcomes"
    );
    ensure!(outcomes.completed_count() == 0);
    ensure!(outcomes.abandoned_count() == 0);
    ensure!(outcomes.unassociated_completion_count() == 1);
    ensure!(outcomes.unassociated_exit_count() == 1);
    Ok(())
}

#[test]
fn experiment_analysis_in_window_first_language_set_is_one_completion() -> Result<()> {
    let outcomes = derive(
        mature_cutoff(),
        &[exposure()],
        &[completion_at(instant(1))],
        &[],
    )?;
    ensure!(outcomes.completed_count() == 1);
    ensure!(outcomes.abandoned_count() == 0);
    ensure!(outcomes.counted_outcomes().len() == 1);
    ensure!(outcomes.counted_outcomes()[0].kind() == CountedExposureOutcomeKind::Completed);
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_exit_then_in_window_completion_is_completion_zero_abandonments() -> Result<()>
{
    let outcomes = derive(
        mature_cutoff(),
        &[exposure()],
        &[completion_at(instant(60 * 1_000_000))],
        &[exit_fact()],
    )?;
    ensure!(
        outcomes.completed_count() == 1,
        "in-window LanguageSet must win after an earlier exit"
    );
    ensure!(
        outcomes.abandoned_count() == 0,
        "exit must not add a second abandonment beside completion"
    );
    ensure!(outcomes.counted_outcomes().len() == 1);
    ensure!(outcomes.counted_outcomes()[0].kind() == CountedExposureOutcomeKind::Completed);
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_one_hundred_exit_retries_derive_one_abandonment() -> Result<()> {
    let retries = vec![exit_fact(); EXIT_RETRY_COUNT];
    let outcomes = derive(mature_cutoff(), &[exposure()], &[], &retries)?;
    ensure!(
        outcomes.counted_outcomes().len() == 1,
        "100 exact onboarding_exited retries must collapse to one counted outcome"
    );
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(outcomes.completed_count() == 0);
    ensure!(
        outcomes.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
    );
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_first_exit_reason_wins_on_session_retry() -> Result<()> {
    let later = ExitFact::new(
        user(),
        session(),
        IngestedOnboardingExitReason::UserNavigatedAway,
    );
    let outcomes = derive(mature_cutoff(), &[exposure()], &[], &[exit_fact(), later])?;
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(
        outcomes.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
    );
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_exit_only_mature_window_is_one_abandonment_not_independent_outcome()
-> Result<()> {
    let outcomes = derive(mature_cutoff(), &[exposure()], &[], &[exit_fact()])?;
    ensure!(outcomes.counted_outcomes().len() == 1);
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(outcomes.completed_count() == 0);
    ensure!(
        outcomes.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
    );
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_exit_without_counted_exposure_is_not_an_outcome() -> Result<()> {
    let outcomes = derive(mature_cutoff(), &[], &[], &[exit_fact()])?;
    ensure!(
        outcomes.counted_outcomes().is_empty(),
        "onboarding_exited must not be an independent experiment outcome"
    );
    ensure!(outcomes.abandoned_count() == 0);
    ensure!(outcomes.unassociated_exit_count() == 1);
    Ok(())
}

#[test]
fn experiment_analysis_exit_does_not_mature_the_window_early() -> Result<()> {
    let kind = derive_counted_exposure_outcome(
        instant(outcome_window_micros() - 1),
        &exposure(),
        None,
        Some(&exit_fact()),
    );
    ensure!(kind == CountedExposureOutcomeKind::WindowOpen);
    ensure!(!kind.is_completion());
    ensure!(!kind.is_abandonment());
    ensure!(!kind.is_terminal());
    assert_exclusive(kind)?;
    Ok(())
}

#[test]
fn experiment_analysis_mature_window_without_completion_is_one_abandonment() -> Result<()> {
    let outcomes = derive(mature_cutoff(), &[exposure()], &[], &[])?;
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(outcomes.completed_count() == 0);
    ensure!(
        outcomes.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned { exit_reason: None }
    );
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_out_of_window_completion_is_abandonment_not_completion() -> Result<()> {
    let outcomes = derive(
        mature_cutoff(),
        &[exposure()],
        &[completion_at(instant(outcome_window_micros() + 1))],
        &[exit_fact()],
    )?;
    ensure!(outcomes.completed_count() == 0);
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(outcomes.unassociated_completion_count() == 0);
    ensure!(
        outcomes.counted_outcomes()[0].kind()
            == CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }
    );
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_completion_at_window_end_is_out_of_window() -> Result<()> {
    let kind = derive_counted_exposure_outcome(
        mature_cutoff(),
        &exposure(),
        Some(&completion_at(instant(outcome_window_micros()))),
        None,
    );
    ensure!(kind == CountedExposureOutcomeKind::Abandoned { exit_reason: None });
    assert_exclusive(kind)?;
    Ok(())
}

#[test]
fn experiment_analysis_duplicate_counted_exposures_collapse_to_one_outcome() -> Result<()> {
    let outcomes = derive(
        mature_cutoff(),
        &[exposure(), exposure()],
        &[],
        &[exit_fact(), exit_fact()],
    )?;
    ensure!(outcomes.counted_outcomes().len() == 1);
    ensure!(outcomes.abandoned_count() == 1);
    ensure!(outcomes.completed_count() == 0);
    assert_exclusive(outcomes.counted_outcomes()[0].kind())?;
    Ok(())
}

#[test]
fn experiment_analysis_completion_and_abandonment_are_mutually_exclusive() -> Result<()> {
    let cutoffs = [
        instant(0),
        instant(outcome_window_micros() - 1),
        mature_cutoff(),
    ];
    let accepted_at = [
        None,
        Some(instant(0)),
        Some(instant(outcome_window_micros())),
    ];
    for cutoff in cutoffs {
        for accepted in accepted_at {
            for with_exit in [false, true] {
                let completion = accepted.map(completion_at);
                let exit = exit_fact();
                let kind = derive_counted_exposure_outcome(
                    cutoff,
                    &exposure(),
                    completion.as_ref(),
                    with_exit.then_some(&exit),
                );
                assert_exclusive(kind)?;
                if kind.is_completion() {
                    ensure!(!kind.is_abandonment());
                    ensure!(
                        kind != CountedExposureOutcomeKind::Abandoned {
                            exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
                        }
                    );
                }
            }
        }
    }
    Ok(())
}
