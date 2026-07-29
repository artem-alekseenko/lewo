//! Independent product-access, required-consent, and adult experiment-eligibility
//! decisions plus their fail-closed evaluation (FR-AUTH-006, FR-AUTH-007).
//!
//! The three decisions are never collapsed into a single allow bit. Only the positive
//! state of each is safe; every other state (denied, unknown, unavailable) fails closed.
//! Evaluation order mirrors FR-AUTH-006: product access is decided first, and required
//! consent is decided only after product access is allowed.

/// Independent product-access decision. Only `Allowed` is positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductAccessDecision {
    Allowed,
    Denied,
    Unknown,
    Unavailable,
}

impl ProductAccessDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn is_reliably_allowed(self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Independent required-consent decision. Only `Satisfied` is positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredConsentDecision {
    Satisfied,
    Unsatisfied,
    Unknown,
    Unavailable,
}

impl RequiredConsentDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Satisfied => "satisfied",
            Self::Unsatisfied => "unsatisfied",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn is_reliably_satisfied(self) -> bool {
        matches!(self, Self::Satisfied)
    }
}

/// Independent adult experiment-eligibility state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdultEligibilityDecision {
    Confirmed,
    Ineligible,
    Unknown,
    Unavailable,
}

impl AdultEligibilityDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Ineligible => "ineligible",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn requires_evidence(self) -> bool {
        matches!(self, Self::Confirmed | Self::Ineligible)
    }
}

/// Which independent decision produced an `eligibility_unavailable` fail-closed outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EligibilityDecisionKind {
    ProductAccess,
    RequiredConsent,
}

impl EligibilityDecisionKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProductAccess => "product_access",
            Self::RequiredConsent => "required_consent",
        }
    }
}

/// Resolved public outcome of the ordered product-access/required-consent gate.
///
/// The distinct states are preserved so later application decisions and audit
/// categorisation can tell a denial apart from an unavailable dependency decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EligibilityOutcome {
    /// Allowed product access and satisfied required consent.
    Eligible,
    /// Product access is explicitly denied.
    ProductAccessDenied,
    /// Product access is allowed but required consent is not satisfied.
    RequiredConsentUnsatisfied,
    /// A required decision is unknown or unavailable; fail closed.
    Unavailable(EligibilityDecisionKind),
}

/// Evaluate the ordered fail-closed access/consent gate (FR-AUTH-006).
///
/// Product access is decided first. Required consent is examined only after product
/// access is `Allowed`. Any unknown or unavailable required decision fails closed with the
/// exact decision kind that could not be reliably decided.
#[must_use]
pub fn evaluate_access_and_consent(
    product_access: ProductAccessDecision,
    required_consent: RequiredConsentDecision,
) -> EligibilityOutcome {
    match product_access {
        ProductAccessDecision::Allowed => match required_consent {
            RequiredConsentDecision::Satisfied => EligibilityOutcome::Eligible,
            RequiredConsentDecision::Unsatisfied => EligibilityOutcome::RequiredConsentUnsatisfied,
            RequiredConsentDecision::Unknown | RequiredConsentDecision::Unavailable => {
                EligibilityOutcome::Unavailable(EligibilityDecisionKind::RequiredConsent)
            }
        },
        ProductAccessDecision::Denied => EligibilityOutcome::ProductAccessDenied,
        ProductAccessDecision::Unknown | ProductAccessDecision::Unavailable => {
            EligibilityOutcome::Unavailable(EligibilityDecisionKind::ProductAccess)
        }
    }
}

/// Experiment routing consequence of an adult experiment-eligibility decision.
///
/// Only a confirmed adult decision is assignable. Every other state (ineligible,
/// unknown, unavailable) returns guided onboarding without an assignment and never blocks
/// ordinary onboarding (FR-AUTH-007, FM-EXP-006, RISK-020).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentEligibility {
    Assignable,
    GuidedWithoutAssignment,
}

/// Evaluate the experiment-routing consequence of the adult eligibility decision.
#[must_use]
pub fn evaluate_experiment_eligibility(
    adult_eligibility: AdultEligibilityDecision,
) -> ExperimentEligibility {
    match adult_eligibility {
        AdultEligibilityDecision::Confirmed => ExperimentEligibility::Assignable,
        AdultEligibilityDecision::Ineligible
        | AdultEligibilityDecision::Unknown
        | AdultEligibilityDecision::Unavailable => ExperimentEligibility::GuidedWithoutAssignment,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_and_satisfied_is_the_only_eligible_outcome() {
        assert_eq!(
            evaluate_access_and_consent(
                ProductAccessDecision::Allowed,
                RequiredConsentDecision::Satisfied,
            ),
            EligibilityOutcome::Eligible
        );
    }

    #[test]
    fn denied_access_precedes_consent_evaluation() {
        for consent in [
            RequiredConsentDecision::Satisfied,
            RequiredConsentDecision::Unsatisfied,
            RequiredConsentDecision::Unknown,
            RequiredConsentDecision::Unavailable,
        ] {
            assert_eq!(
                evaluate_access_and_consent(ProductAccessDecision::Denied, consent),
                EligibilityOutcome::ProductAccessDenied
            );
        }
    }

    #[test]
    fn unknown_or_unavailable_access_fails_closed_on_product_access() {
        for access in [
            ProductAccessDecision::Unknown,
            ProductAccessDecision::Unavailable,
        ] {
            assert_eq!(
                evaluate_access_and_consent(access, RequiredConsentDecision::Satisfied),
                EligibilityOutcome::Unavailable(EligibilityDecisionKind::ProductAccess)
            );
        }
    }

    #[test]
    fn allowed_access_then_unknown_consent_fails_closed_on_consent() {
        for consent in [
            RequiredConsentDecision::Unknown,
            RequiredConsentDecision::Unavailable,
        ] {
            assert_eq!(
                evaluate_access_and_consent(ProductAccessDecision::Allowed, consent),
                EligibilityOutcome::Unavailable(EligibilityDecisionKind::RequiredConsent)
            );
        }
    }

    #[test]
    fn only_confirmed_adult_is_assignable() {
        assert_eq!(
            evaluate_experiment_eligibility(AdultEligibilityDecision::Confirmed),
            ExperimentEligibility::Assignable
        );
        for adult in [
            AdultEligibilityDecision::Ineligible,
            AdultEligibilityDecision::Unknown,
            AdultEligibilityDecision::Unavailable,
        ] {
            assert_eq!(
                evaluate_experiment_eligibility(adult),
                ExperimentEligibility::GuidedWithoutAssignment
            );
        }
    }
}
