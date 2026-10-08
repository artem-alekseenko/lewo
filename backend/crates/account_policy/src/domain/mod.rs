//! Deterministic policy rules. All instants are PostgreSQL reference microseconds.

pub const MAX_VALIDITY_MICROS: i64 = 240_000_000;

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

#[derive(Clone, Copy, Debug)]
pub struct Entitlement {
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub revoked: bool,
}

impl Entitlement {
    pub fn valid(self) -> bool {
        self.ends_at.is_none_or(|end| end > self.starts_at)
    }
    pub fn active(self, now: i64) -> bool {
        self.valid()
            && !self.revoked
            && self.starts_at <= now
            && self.ends_at.is_none_or(|end| now < end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub access: Access,
    pub consent: Consent,
    pub valid_until: i64,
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
    let mut valid_until = now.saturating_add(MAX_VALIDITY_MICROS);
    for boundary in [
        beta_end,
        entitlement.map(|e| e.starts_at),
        entitlement.and_then(|e| e.ends_at),
        next_document_change,
    ]
    .into_iter()
    .flatten()
    {
        if boundary > now {
            valid_until = valid_until.min(boundary);
        }
    }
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
            let entitlement = Entitlement {
                starts_at: start,
                ends_at: end,
                revoked,
            };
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
            assert_eq!(
                decide(1, Some(10), true, email, evidence, None, None).consent,
                Consent::Unsatisfied
            );
        }
        let bad = Entitlement {
            starts_at: 10,
            ends_at: Some(9),
            revoked: false,
        };
        assert_eq!(
            decide(1, Some(10), true, true, true, Some(bad), None).access,
            Access::Unavailable
        );
    }
    #[test]
    fn validity_never_extends_a_boundary_or_five_minutes() {
        for now in 0..1000 {
            let d = decide(now, Some(2000), true, true, true, None, Some(1500));
            assert!(d.valid_until <= 1500 && d.valid_until - now <= 240_000_000);
        }
    }
}
