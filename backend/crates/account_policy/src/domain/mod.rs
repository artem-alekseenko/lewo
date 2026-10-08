//! Deterministic policy rules. All instants are PostgreSQL reference microseconds.

/// Bounded decision TTL: 240 seconds, so idle-client refresh stays inside the 300s grant window.
pub const MAX_VALIDITY_MICROS: i64 = 240_000_000;

/// FR-005 named initial open-beta end instant `2026-12-30T21:00:00Z` as unix microseconds.
/// Live evaluation uses the supplied `beta_end`; this constant is the audited initial cutoff.
pub const INITIAL_BETA_END_UNIX_MICROS: i64 = 1_798_664_400_000_000;

pub const PURPOSE_TERMS: &str = "terms";
pub const PURPOSE_PRIVACY: &str = "privacy";
pub const PURPOSE_ADULT: &str = "adult";
pub const PURPOSE_ANALYTICS: &str = "analytics";
pub const PURPOSE_MARKETING: &str = "marketing";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    Denied,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Satisfied,
    Unsatisfied,
    Unavailable,
}

/// Public access/consent pairing. Eligible is only Allowed + Satisfied (DM-001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundedAccessState {
    Eligible,
    ConsentRequired,
    SubscriptionRequired,
    PolicyUnavailable,
}

impl BoundedAccessState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::ConsentRequired => "consent_required",
            Self::SubscriptionRequired => "subscription_required",
            Self::PolicyUnavailable => "policy_unavailable",
        }
    }
}

/// Adult experiment eligibility. Registration 18+ representation is not experiment evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdultExperimentEligibility {
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Entitlement {
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub revoked: bool,
}

impl Entitlement {
    /// Finite intervals must be non-empty (`ends_at > starts_at`). Indefinite grants omit `ends_at`.
    #[must_use]
    pub fn valid(self) -> bool {
        self.ends_at.is_none_or(|end| end > self.starts_at)
    }

    /// Half-open `[starts_at, ends_at)`: active at `starts_at`, inactive at `ends_at` (DM-002).
    #[must_use]
    pub fn active(self, now: i64) -> bool {
        self.valid()
            && !self.revoked
            && self.starts_at <= now
            && self.ends_at.is_none_or(|end| now < end)
    }
}

/// Exact required evidence identity: purpose, version, and digest (DM-003).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactEvidence {
    pub purpose: String,
    pub version: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceEvent {
    Accept {
        documents: Vec<ExactEvidence>,
        adult_confirmed: bool,
    },
    Choices {
        analytics: bool,
        marketing: bool,
    },
    Withdraw {
        purpose: String,
    },
}

/// Derived current evidence from an append-only event history (FR-004, DM-004).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CurrentEvidence {
    pub documents: Vec<ExactEvidence>,
    pub adult_confirmed: bool,
    pub analytics: bool,
    pub marketing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub access: Access,
    pub consent: Consent,
    pub valid_until: i64,
}

impl Decision {
    /// DM-001 pairing only. Application still requires an applied revision before reporting eligible.
    #[must_use]
    pub const fn access_and_consent_eligible(self) -> bool {
        matches!(
            (self.access, self.consent),
            (Access::Allowed, Consent::Satisfied)
        )
    }
}

/// Fold immutable acceptance, optional-choice, and withdrawal events into current evidence.
#[must_use]
pub fn derive_evidence(events: impl IntoIterator<Item = EvidenceEvent>) -> CurrentEvidence {
    let mut result = CurrentEvidence::default();
    for event in events {
        match event {
            EvidenceEvent::Accept {
                documents,
                adult_confirmed,
            } => {
                result.documents = documents;
                result.adult_confirmed = adult_confirmed;
            }
            EvidenceEvent::Choices {
                analytics,
                marketing,
            } => {
                result.analytics = analytics;
                result.marketing = marketing;
            }
            EvidenceEvent::Withdraw { purpose } => match purpose.as_str() {
                PURPOSE_ADULT => result.adult_confirmed = false,
                PURPOSE_ANALYTICS => result.analytics = false,
                PURPOSE_MARKETING => result.marketing = false,
                _ => result.documents.retain(|doc| doc.purpose != purpose),
            },
        }
    }
    result
}

/// Required Terms and Privacy must match exact version and digest, plus explicit adult representation.
#[must_use]
pub fn required_evidence_satisfied(
    required: &[ExactEvidence],
    accepted: &[ExactEvidence],
    adult_confirmed: bool,
) -> bool {
    adult_confirmed
        && required.len() == 2
        && required.iter().any(|doc| doc.purpose == PURPOSE_TERMS)
        && required.iter().any(|doc| doc.purpose == PURPOSE_PRIVACY)
        && required.iter().all(|doc| {
            (doc.purpose == PURPOSE_TERMS || doc.purpose == PURPOSE_PRIVACY)
                && accepted.iter().filter(|got| *got == doc).count() == 1
        })
}

/// 18+ representation never supplies adult experiment evidence (DM-005).
#[must_use]
pub const fn adult_experiment_eligibility(
    _adult_representation: bool,
) -> AdultExperimentEligibility {
    AdultExperimentEligibility::Unknown
}

/// Independent access then consent, matching identity-access fail-closed order.
#[must_use]
pub const fn bounded_access_state(access: Access, consent: Consent) -> BoundedAccessState {
    match (access, consent) {
        (Access::Unavailable, _) | (_, Consent::Unavailable) => {
            BoundedAccessState::PolicyUnavailable
        }
        (Access::Denied, _) => BoundedAccessState::SubscriptionRequired,
        (_, Consent::Unsatisfied) => BoundedAccessState::ConsentRequired,
        (Access::Allowed, Consent::Satisfied) => BoundedAccessState::Eligible,
    }
}

fn clamp_valid_until(now: i64, boundaries: impl IntoIterator<Item = Option<i64>>) -> i64 {
    let mut valid_until = now.saturating_add(MAX_VALIDITY_MICROS);
    for boundary in boundaries.into_iter().flatten() {
        if boundary > now {
            valid_until = valid_until.min(boundary);
        }
    }
    valid_until
}

pub fn decide(
    now: i64,
    beta_end: Option<i64>,
    registry_valid: bool,
    email_verified: bool,
    required_satisfied: bool,
    entitlement: Option<Entitlement>,
    next_document_change: Option<i64>,
) -> Decision {
    let valid_until = clamp_valid_until(
        now,
        [
            beta_end,
            entitlement.map(|e| e.starts_at),
            entitlement.and_then(|e| e.ends_at),
            next_document_change,
        ],
    );
    let valid = beta_end.is_some() && registry_valid && entitlement.is_none_or(Entitlement::valid);
    let access = if !valid {
        Access::Unavailable
    } else if beta_end.is_some_and(|end| now < end) || entitlement.is_some_and(|e| e.active(now)) {
        Access::Allowed
    } else {
        Access::Denied
    };
    let consent = if !registry_valid {
        Consent::Unavailable
    } else if email_verified && required_satisfied {
        Consent::Satisfied
    } else {
        Consent::Unsatisfied
    };
    Decision {
        access,
        consent,
        valid_until,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMS: &str = "terms-v1";
    const PRIVACY: &str = "privacy-v1";
    const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn doc(purpose: &str, version: &str, digest: &str) -> ExactEvidence {
        ExactEvidence {
            purpose: purpose.to_owned(),
            version: version.to_owned(),
            digest: digest.to_owned(),
        }
    }

    fn required_current() -> [ExactEvidence; 2] {
        [
            doc(PURPOSE_TERMS, TERMS, DIGEST_A),
            doc(PURPOSE_PRIVACY, PRIVACY, DIGEST_A),
        ]
    }

    fn grant(starts_at: i64, ends_at: Option<i64>, revoked: bool) -> Entitlement {
        Entitlement {
            starts_at,
            ends_at,
            revoked,
        }
    }

    #[test]
    fn beta_is_end_exclusive_and_entitlements_are_half_open() {
        for now in [99, 100, 101] {
            assert_eq!(
                decide(now, Some(100), true, true, true, None, None).access,
                if now < 100 {
                    Access::Allowed
                } else {
                    Access::Denied
                }
            );
        }
        for (start, end, revoked, allowed) in [
            (99, Some(101), false, true),
            (101, None, false, false),
            (99, Some(100), false, false),
            (99, None, true, false),
            (99, None, false, true),
        ] {
            let entitlement = grant(start, end, revoked);
            assert_eq!(
                decide(100, Some(100), true, true, true, Some(entitlement), None).access,
                if allowed {
                    Access::Allowed
                } else {
                    Access::Denied
                }
            );
        }
    }

    #[test]
    fn missing_invalid_unverified_or_missing_evidence_never_eligible() {
        assert_eq!(
            decide(1, None, true, true, true, None, None).access,
            Access::Unavailable
        );
        assert_eq!(
            decide(1, Some(10), false, true, true, None, None).access,
            Access::Unavailable
        );
        for (email, evidence) in [(false, true), (true, false), (false, false)] {
            let decision = decide(1, Some(10), true, email, evidence, None, None);
            assert_eq!(decision.consent, Consent::Unsatisfied);
            assert!(!decision.access_and_consent_eligible());
        }
        let bad = grant(10, Some(9), false);
        assert_eq!(
            decide(1, Some(10), true, true, true, Some(bad), None).access,
            Access::Unavailable
        );
    }

    #[test]
    fn validity_never_extends_a_boundary_or_five_minutes() {
        for now in 0..1000 {
            let d = decide(now, Some(2000), true, true, true, None, Some(1500));
            assert!(d.valid_until <= 1500 && d.valid_until - now <= MAX_VALIDITY_MICROS);
            assert!(d.valid_until > now);
        }
    }

    #[test]
    fn initial_cutoff_plus_minus_one_microsecond_is_end_exclusive() {
        let cutoff = INITIAL_BETA_END_UNIX_MICROS;
        for (now, expected) in [
            (cutoff - 1, Access::Allowed),
            (cutoff, Access::Denied),
            (cutoff + 1, Access::Denied),
        ] {
            let decision = decide(now, Some(cutoff), true, true, true, None, None);
            assert_eq!(decision.access, expected, "now={now}");
            if now < cutoff {
                assert_eq!(decision.valid_until, cutoff);
            } else {
                assert_eq!(decision.valid_until, now + MAX_VALIDITY_MICROS);
            }
        }
    }

    #[test]
    fn entitlement_boundary_matrix_at_and_after_cutoff() {
        let cutoff = INITIAL_BETA_END_UNIX_MICROS;
        let cases = [
            (cutoff, None, Access::Denied),
            (
                cutoff,
                Some(grant(cutoff, Some(cutoff + 100), false)),
                Access::Allowed,
            ),
            (cutoff, Some(grant(cutoff + 1, None, false)), Access::Denied),
            (
                cutoff,
                Some(grant(cutoff - 50, Some(cutoff), false)),
                Access::Denied,
            ),
            (
                cutoff + 1,
                Some(grant(cutoff, Some(cutoff + 1), false)),
                Access::Denied,
            ),
            (
                cutoff + 1,
                Some(grant(cutoff, Some(cutoff + 2), false)),
                Access::Allowed,
            ),
            (
                cutoff + 1,
                Some(grant(cutoff, None, false)),
                Access::Allowed,
            ),
            (cutoff + 1, Some(grant(cutoff, None, true)), Access::Denied),
            (cutoff - 1, Some(grant(cutoff, None, true)), Access::Allowed),
            (
                cutoff + 1,
                Some(grant(cutoff + 5, Some(cutoff + 9), false)),
                Access::Denied,
            ),
        ];
        for (now, entitlement, expected) in cases {
            assert_eq!(
                decide(now, Some(cutoff), true, true, true, entitlement, None).access,
                expected,
                "now={} entitlement={entitlement:?}",
                now
            );
        }
    }

    #[test]
    fn exact_evidence_requires_version_digest_and_adult_representation() {
        let required = required_current();
        let current = required_current();
        assert!(required_evidence_satisfied(&required, &current, true));
        assert!(!required_evidence_satisfied(&required, &current, false));
        assert!(!required_evidence_satisfied(&required, &[], true));

        let outdated = [
            doc(PURPOSE_TERMS, "terms-v0", DIGEST_A),
            doc(PURPOSE_PRIVACY, PRIVACY, DIGEST_A),
        ];
        assert!(!required_evidence_satisfied(&required, &outdated, true));

        let wrong_digest = [
            doc(PURPOSE_TERMS, TERMS, DIGEST_B),
            doc(PURPOSE_PRIVACY, PRIVACY, DIGEST_A),
        ];
        assert!(!required_evidence_satisfied(&required, &wrong_digest, true));

        let missing_privacy = [doc(PURPOSE_TERMS, TERMS, DIGEST_A)];
        assert!(!required_evidence_satisfied(
            &required,
            &missing_privacy,
            true
        ));
    }

    #[test]
    fn withdrawal_and_optional_choices_derive_current_evidence() {
        let required = required_current();
        let events = [
            EvidenceEvent::Accept {
                documents: required.to_vec(),
                adult_confirmed: true,
            },
            EvidenceEvent::Choices {
                analytics: true,
                marketing: true,
            },
            EvidenceEvent::Withdraw {
                purpose: PURPOSE_TERMS.to_owned(),
            },
            EvidenceEvent::Withdraw {
                purpose: PURPOSE_ANALYTICS.to_owned(),
            },
        ];
        let evidence = derive_evidence(events);
        assert!(!required_evidence_satisfied(
            &required,
            &evidence.documents,
            evidence.adult_confirmed
        ));
        assert!(evidence.adult_confirmed);
        assert!(!evidence.analytics);
        assert!(evidence.marketing);
        assert_eq!(
            evidence.documents,
            vec![doc(PURPOSE_PRIVACY, PRIVACY, DIGEST_A)]
        );

        let withdrawn_adult = derive_evidence([
            EvidenceEvent::Accept {
                documents: required.to_vec(),
                adult_confirmed: true,
            },
            EvidenceEvent::Withdraw {
                purpose: PURPOSE_ADULT.to_owned(),
            },
        ]);
        assert!(!withdrawn_adult.adult_confirmed);
        assert!(required_evidence_satisfied(
            &required,
            &withdrawn_adult.documents,
            true
        ));
        assert!(!required_evidence_satisfied(
            &required,
            &withdrawn_adult.documents,
            withdrawn_adult.adult_confirmed
        ));
    }

    #[test]
    fn optional_choices_never_change_access_or_required_consent() {
        let cutoff = INITIAL_BETA_END_UNIX_MICROS;
        let required = required_current();
        let baseline = decide(cutoff - 1, Some(cutoff), true, true, true, None, None);
        for analytics in [false, true] {
            for marketing in [false, true] {
                let evidence = derive_evidence([
                    EvidenceEvent::Accept {
                        documents: required.to_vec(),
                        adult_confirmed: true,
                    },
                    EvidenceEvent::Choices {
                        analytics,
                        marketing,
                    },
                ]);
                let satisfied = required_evidence_satisfied(
                    &required,
                    &evidence.documents,
                    evidence.adult_confirmed,
                );
                let decision = decide(cutoff - 1, Some(cutoff), true, true, satisfied, None, None);
                assert_eq!(decision.access, baseline.access);
                assert_eq!(decision.consent, baseline.consent);
                assert_eq!(decision.valid_until, baseline.valid_until);
                assert_eq!(evidence.analytics, analytics);
                assert_eq!(evidence.marketing, marketing);
            }
        }
    }

    #[test]
    fn access_consent_time_matrix_and_zero_bare_token_admissions() {
        let cutoff = INITIAL_BETA_END_UNIX_MICROS;
        let required = required_current();
        let current = required.to_vec();
        let outdated = vec![
            doc(PURPOSE_TERMS, "terms-v0", DIGEST_A),
            doc(PURPOSE_PRIVACY, PRIVACY, DIGEST_A),
        ];
        struct Cell {
            now: i64,
            beta_end: Option<i64>,
            registry_valid: bool,
            email_verified: bool,
            accepted: Vec<ExactEvidence>,
            adult: bool,
            entitlement: Option<Entitlement>,
            access: Access,
            consent: Consent,
            eligible_pair: bool,
        }
        let cells = [
            Cell {
                now: cutoff - 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: true,
                accepted: current.clone(),
                adult: true,
                entitlement: None,
                access: Access::Allowed,
                consent: Consent::Satisfied,
                eligible_pair: true,
            },
            Cell {
                now: cutoff - 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: false,
                accepted: current.clone(),
                adult: true,
                entitlement: None,
                access: Access::Allowed,
                consent: Consent::Unsatisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff - 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: true,
                accepted: Vec::new(),
                adult: true,
                entitlement: None,
                access: Access::Allowed,
                consent: Consent::Unsatisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff - 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: true,
                accepted: outdated,
                adult: true,
                entitlement: None,
                access: Access::Allowed,
                consent: Consent::Unsatisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: true,
                accepted: current.clone(),
                adult: true,
                entitlement: None,
                access: Access::Denied,
                consent: Consent::Satisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff + 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: true,
                accepted: current.clone(),
                adult: true,
                entitlement: Some(grant(cutoff, None, false)),
                access: Access::Allowed,
                consent: Consent::Satisfied,
                eligible_pair: true,
            },
            Cell {
                now: cutoff + 1,
                beta_end: Some(cutoff),
                registry_valid: true,
                email_verified: false,
                accepted: current.clone(),
                adult: true,
                entitlement: Some(grant(cutoff, None, false)),
                access: Access::Allowed,
                consent: Consent::Unsatisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff,
                beta_end: None,
                registry_valid: true,
                email_verified: true,
                accepted: current.clone(),
                adult: true,
                entitlement: Some(grant(cutoff, None, false)),
                access: Access::Unavailable,
                consent: Consent::Satisfied,
                eligible_pair: false,
            },
            Cell {
                now: cutoff - 1,
                beta_end: Some(cutoff),
                registry_valid: false,
                email_verified: true,
                accepted: current,
                adult: true,
                entitlement: None,
                access: Access::Unavailable,
                consent: Consent::Unavailable,
                eligible_pair: false,
            },
        ];
        for (index, cell) in cells.iter().enumerate() {
            let satisfied = required_evidence_satisfied(&required, &cell.accepted, cell.adult);
            let decision = decide(
                cell.now,
                cell.beta_end,
                cell.registry_valid,
                cell.email_verified,
                satisfied,
                cell.entitlement,
                None,
            );
            assert_eq!(decision.access, cell.access, "cell {index} access");
            assert_eq!(decision.consent, cell.consent, "cell {index} consent");
            assert_eq!(
                decision.access_and_consent_eligible(),
                cell.eligible_pair,
                "cell {index} eligible pair"
            );
            assert_eq!(
                bounded_access_state(decision.access, decision.consent)
                    == BoundedAccessState::Eligible,
                cell.eligible_pair,
                "cell {index} bounded state"
            );
            if !cell.email_verified {
                assert_ne!(
                    decision.consent,
                    Consent::Satisfied,
                    "cell {index} bare token"
                );
                assert!(!decision.access_and_consent_eligible());
                assert_ne!(
                    bounded_access_state(decision.access, decision.consent),
                    BoundedAccessState::Eligible
                );
            }
            assert_eq!(
                adult_experiment_eligibility(cell.adult),
                AdultExperimentEligibility::Unknown
            );
        }
    }

    #[test]
    fn only_allowed_and_satisfied_is_eligible_and_adult_experiment_stays_unknown() {
        for access in [Access::Allowed, Access::Denied, Access::Unavailable] {
            for consent in [
                Consent::Satisfied,
                Consent::Unsatisfied,
                Consent::Unavailable,
            ] {
                let eligible = access == Access::Allowed && consent == Consent::Satisfied;
                assert_eq!(
                    Decision {
                        access,
                        consent,
                        valid_until: 1,
                    }
                    .access_and_consent_eligible(),
                    eligible
                );
                assert_eq!(
                    bounded_access_state(access, consent) == BoundedAccessState::Eligible,
                    eligible
                );
            }
        }
        assert_eq!(
            adult_experiment_eligibility(true),
            AdultExperimentEligibility::Unknown
        );
        assert_eq!(
            adult_experiment_eligibility(false),
            AdultExperimentEligibility::Unknown
        );
    }

    #[test]
    fn valid_until_clamps_to_the_earliest_future_policy_boundary() {
        let now = INITIAL_BETA_END_UNIX_MICROS - 10;
        let entitlement = grant(now + 3, Some(now + 8), false);
        let decision = decide(
            now,
            Some(now + 5),
            true,
            true,
            true,
            Some(entitlement),
            Some(now + 4),
        );
        assert_eq!(decision.valid_until, now + 3);
        assert!(decision.valid_until - now <= MAX_VALIDITY_MICROS);
    }
}
