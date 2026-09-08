//! Exposure timing classification after timing-anchor verification (FR-EXP-016).
//!
//! Online receipt may use `receivedAt` as `canonicalExposureAt`. Offline counted
//! exposures use `candidate = anchoredAt + elapsed`. Unverifiable or out-of-range
//! evidence stays diagnostic-only and never substitutes `occurredAt` or delayed
//! receipt (FM-EXP-004, RISK-016). Assignment without a render event is not
//! exposure (FR-EXP-007/008, FM-EXP-001).

use shared_kernel::ServerInstant;

use super::audit_policy::OnboardingTimingRejection;
use super::ingest_onboarding_event::CountedExposureTimingMode;
use super::ports::{TimingAnchorDiagnostic, TimingAnchorVerifyOutcome};

const MICROS_PER_MILLISECOND: i64 = 1_000;
const MICROS_PER_SECOND: i64 = 1_000_000;
const TWO_SECONDS_MICROS: i64 = 2 * MICROS_PER_SECOND;
const THIRTY_SECONDS_MICROS: i64 = 30 * MICROS_PER_SECOND;
const SEVEN_DAYS_MICROS: i64 = 7 * 86_400 * MICROS_PER_SECOND;

/// Signed timing facts from a successful timing-anchor verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedExposureAnchor {
    anchored_at: ServerInstant,
    document_expires_at: ServerInstant,
    evidence_deadline: ServerInstant,
}

impl VerifiedExposureAnchor {
    #[must_use]
    pub const fn new(
        anchored_at: ServerInstant,
        document_expires_at: ServerInstant,
        evidence_deadline: ServerInstant,
    ) -> Self {
        Self {
            anchored_at,
            document_expires_at,
            evidence_deadline,
        }
    }

    #[must_use]
    pub const fn anchored_at(self) -> ServerInstant {
        self.anchored_at
    }

    #[must_use]
    pub const fn document_expires_at(self) -> ServerInstant {
        self.document_expires_at
    }

    #[must_use]
    pub const fn evidence_deadline(self) -> ServerInstant {
        self.evidence_deadline
    }
}

/// Client monotonic evidence after the server has verified the opaque anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExposureTimingEvidence {
    /// Elapsed milliseconds from document acceptance to first operable render.
    Elapsed { milliseconds: u32 },
    /// Original monotonic baseline was lost (reload, restart, or sleep).
    ClockDiscontinuity,
}

/// Counted online/offline timing or a bounded diagnostic-only reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassifiedExposure {
    Counted {
        canonical_exposure_at: ServerInstant,
        timing_mode: CountedExposureTimingMode,
    },
    DiagnosticOnly {
        reason: OnboardingTimingRejection,
    },
}

/// Classify a verified first-use exposure from cryptographic verify plus elapsed.
///
/// Crypto failures (`anchor_invalid`, `anchor_expired`, binding mismatch) stay
/// diagnostic-only. Anchor-id mismatch against the event is binding mismatch.
/// `occurredAt` is not an input and is never canonical.
#[must_use]
pub fn classify_exposure_from_verification(
    outcome: TimingAnchorVerifyOutcome,
    expected_anchor_id: [u8; 16],
    evidence: ExposureTimingEvidence,
    received_at: ServerInstant,
) -> ClassifiedExposure {
    match outcome {
        TimingAnchorVerifyOutcome::Verified {
            anchor_id,
            anchored_at,
            document_expires_at,
            evidence_deadline,
        } if anchor_id == expected_anchor_id => classify_exposure(
            VerifiedExposureAnchor::new(anchored_at, document_expires_at, evidence_deadline),
            evidence,
            received_at,
        ),
        TimingAnchorVerifyOutcome::Verified { .. } => ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::AnchorBindingMismatch,
        },
        TimingAnchorVerifyOutcome::Diagnostic { reason } => ClassifiedExposure::DiagnosticOnly {
            reason: map_timing_diagnostic(reason),
        },
    }
}

/// Classify verified server-anchored timing against receipt (ADR-0005).
#[must_use]
pub fn classify_exposure(
    verified: VerifiedExposureAnchor,
    evidence: ExposureTimingEvidence,
    received_at: ServerInstant,
) -> ClassifiedExposure {
    match evidence {
        ExposureTimingEvidence::ClockDiscontinuity => ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::ClockDiscontinuity,
        },
        ExposureTimingEvidence::Elapsed { milliseconds } => {
            classify_elapsed(verified, milliseconds, received_at)
        }
    }
}

fn classify_elapsed(
    verified: VerifiedExposureAnchor,
    elapsed_milliseconds: u32,
    received_at: ServerInstant,
) -> ClassifiedExposure {
    if received_at.as_unix_micros() >= verified.evidence_deadline.as_unix_micros() {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::AnchorExpired,
        };
    }
    let Some(elapsed_micros) = i64::from(elapsed_milliseconds).checked_mul(MICROS_PER_MILLISECOND)
    else {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::ElapsedOutOfRange,
        };
    };
    let Some(candidate_micros) = verified
        .anchored_at
        .as_unix_micros()
        .checked_add(elapsed_micros)
    else {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::ElapsedOutOfRange,
        };
    };
    if candidate_micros >= verified.evidence_deadline.as_unix_micros() {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::AnchorExpired,
        };
    }
    let received = received_at.as_unix_micros();
    let Some(delta) = received.checked_sub(candidate_micros) else {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::ElapsedOutOfRange,
        };
    };
    let before_document_expiry = received < verified.document_expires_at.as_unix_micros();
    if before_document_expiry && (-TWO_SECONDS_MICROS..=THIRTY_SECONDS_MICROS).contains(&delta) {
        return ClassifiedExposure::Counted {
            canonical_exposure_at: received_at,
            timing_mode: CountedExposureTimingMode::OnlineReceived,
        };
    }
    if candidate_micros > received.saturating_add(TWO_SECONDS_MICROS) {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::DerivedTimeInFuture,
        };
    }
    if candidate_micros < received.saturating_sub(SEVEN_DAYS_MICROS) {
        return ClassifiedExposure::DiagnosticOnly {
            reason: OnboardingTimingRejection::RetryWindowExceeded,
        };
    }
    ClassifiedExposure::Counted {
        canonical_exposure_at: ServerInstant::from_unix_micros(candidate_micros),
        timing_mode: CountedExposureTimingMode::OfflineAnchored,
    }
}

fn map_timing_diagnostic(reason: TimingAnchorDiagnostic) -> OnboardingTimingRejection {
    match reason {
        TimingAnchorDiagnostic::AnchorInvalid => OnboardingTimingRejection::AnchorInvalid,
        TimingAnchorDiagnostic::AnchorExpired => OnboardingTimingRejection::AnchorExpired,
        TimingAnchorDiagnostic::AnchorBindingMismatch => {
            OnboardingTimingRejection::AnchorBindingMismatch
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MICROS: i64 = 1_700_000_000_000_000;
    const DAY_MICROS: i64 = 86_400 * MICROS_PER_SECOND;

    fn instant(delta_micros: i64) -> ServerInstant {
        ServerInstant::from_unix_micros(NOW_MICROS + delta_micros)
    }

    fn verified(document_lifetime_micros: i64) -> VerifiedExposureAnchor {
        VerifiedExposureAnchor::new(
            instant(0),
            instant(document_lifetime_micros),
            instant(document_lifetime_micros + SEVEN_DAYS_MICROS),
        )
    }

    fn elapsed(milliseconds: u32) -> ExposureTimingEvidence {
        ExposureTimingEvidence::Elapsed { milliseconds }
    }

    fn anchor_id(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn verified_outcome(seed: u8) -> TimingAnchorVerifyOutcome {
        let facts = verified(DAY_MICROS);
        TimingAnchorVerifyOutcome::Verified {
            anchor_id: anchor_id(seed),
            anchored_at: facts.anchored_at(),
            document_expires_at: facts.document_expires_at(),
            evidence_deadline: facts.evidence_deadline(),
        }
    }

    #[test]
    fn online_received_uses_received_at_not_candidate() {
        let received = instant(1_500_000);
        let classified = classify_exposure(verified(DAY_MICROS), elapsed(0), received);
        assert_eq!(
            classified,
            ClassifiedExposure::Counted {
                canonical_exposure_at: received,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
    }

    #[test]
    fn online_window_includes_negative_two_seconds_and_positive_thirty() {
        let online_upper = instant(THIRTY_SECONDS_MICROS);
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(0), online_upper),
            ClassifiedExposure::Counted {
                canonical_exposure_at: online_upper,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
        let received = instant(0);
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(2_000), received),
            ClassifiedExposure::Counted {
                canonical_exposure_at: received,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
    }

    #[test]
    fn offline_anchored_uses_candidate_not_receipt() {
        let elapsed_ms = 60_000_u32;
        let received = instant(DAY_MICROS + MICROS_PER_SECOND);
        let candidate = instant(60_000 * MICROS_PER_MILLISECOND);
        let classified = classify_exposure(verified(DAY_MICROS), elapsed(elapsed_ms), received);
        assert_eq!(
            classified,
            ClassifiedExposure::Counted {
                canonical_exposure_at: candidate,
                timing_mode: CountedExposureTimingMode::OfflineAnchored,
            }
        );
        assert_ne!(candidate, received);
    }

    #[test]
    fn just_outside_online_window_is_offline_anchored() {
        let received = instant(THIRTY_SECONDS_MICROS + 1);
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(0), received),
            ClassifiedExposure::Counted {
                canonical_exposure_at: instant(0),
                timing_mode: CountedExposureTimingMode::OfflineAnchored,
            }
        );
    }

    #[test]
    fn future_candidate_is_diagnostic_only() {
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(5_000), instant(0)),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::DerivedTimeInFuture,
            }
        );
    }

    #[test]
    fn retry_window_exceeded_is_diagnostic_only() {
        let received = instant(8 * DAY_MICROS - 1);
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(0), received),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::RetryWindowExceeded,
            }
        );
    }

    #[test]
    fn expired_evidence_maps_to_anchor_expired() {
        let received = instant(8 * DAY_MICROS);
        assert_eq!(
            classify_exposure(verified(DAY_MICROS), elapsed(0), received),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::AnchorExpired,
            }
        );
    }

    #[test]
    fn elapsed_overflow_is_out_of_range() {
        let verified = VerifiedExposureAnchor::new(
            ServerInstant::from_unix_micros(i64::MAX - 500),
            instant(DAY_MICROS),
            instant(DAY_MICROS + SEVEN_DAYS_MICROS),
        );
        assert_eq!(
            classify_exposure(verified, elapsed(1), instant(0)),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::ElapsedOutOfRange,
            }
        );
    }

    #[test]
    fn clock_discontinuity_never_uses_elapsed_or_receipt() {
        assert_eq!(
            classify_exposure(
                verified(DAY_MICROS),
                ExposureTimingEvidence::ClockDiscontinuity,
                instant(1_500_000),
            ),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::ClockDiscontinuity,
            }
        );
    }

    #[test]
    fn occurred_at_is_not_an_input_and_does_not_replace_receipt() {
        let occurred_at = instant(-3 * DAY_MICROS);
        let received = instant(1_500_000);
        let classified = classify_exposure(verified(DAY_MICROS), elapsed(0), received);
        assert_ne!(
            classified,
            ClassifiedExposure::Counted {
                canonical_exposure_at: occurred_at,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
        assert_eq!(
            classified,
            ClassifiedExposure::Counted {
                canonical_exposure_at: received,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
    }

    #[test]
    fn verification_failure_is_diagnostic_only() {
        let expected = anchor_id(0x71);
        assert_eq!(
            classify_exposure_from_verification(
                TimingAnchorVerifyOutcome::Diagnostic {
                    reason: TimingAnchorDiagnostic::AnchorInvalid,
                },
                expected,
                elapsed(120),
                instant(0),
            ),
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::AnchorInvalid,
            }
        );
    }

    #[test]
    fn verified_anchor_id_mismatch_is_binding_mismatch() {
        let classified = classify_exposure_from_verification(
            verified_outcome(0x72),
            anchor_id(0x71),
            elapsed(120),
            instant(0),
        );
        assert_eq!(
            classified,
            ClassifiedExposure::DiagnosticOnly {
                reason: OnboardingTimingRejection::AnchorBindingMismatch,
            }
        );
    }

    #[test]
    fn matching_verified_anchor_classifies_online() {
        let expected = anchor_id(0x71);
        let received = instant(1_500_000);
        let classified = classify_exposure_from_verification(
            verified_outcome(0x71),
            expected,
            elapsed(0),
            received,
        );
        assert_eq!(
            classified,
            ClassifiedExposure::Counted {
                canonical_exposure_at: received,
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
    }
}
