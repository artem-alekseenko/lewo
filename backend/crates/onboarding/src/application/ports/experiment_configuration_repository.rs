//! Persistence boundary for the single onboarding layout-experiment row.
//!
//! Experiment `language-profile-onboarding-layout` version `1` is a separate
//! concept from feature enablement (FR-EXP-001/002, constitution IV, ADR-0005).
//! This port MUST NOT load, interpret, or return feature-flag configuration. It is
//! not a generic experimentation platform.
//!
//! The port contains application/domain types only. SQLx, pools, transactions,
//! SQL text, credentials, and schema-qualified table names remain adapter
//! concerns (ADR-0001).

use std::time::Duration;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Bounded assignment-rule version length accepted by the persistence contract.
const MAXIMUM_ASSIGNMENT_RULE_VERSION_CHARS: usize = 128;

/// Bounded stop-reason length accepted by the persistence contract.
const MAXIMUM_STOP_REASON_CHARS: usize = 64;

/// Persisted stop reason when a confirmed protection regression ends delivery
/// (FR-EXP-014, FM-EXP-003).
pub const PROTECTION_REGRESSION_STOP_REASON: &str = "protection_regression";

/// Exact experiment ID for this slice. No other ID is in scope.
pub const LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID: &str = "language-profile-onboarding-layout";

/// Reviewed experiment version for this slice.
pub const LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION: i32 = 1;

/// Reviewed guided assignment weight in basis points (FR-EXP-002: 50 percent).
pub const GUIDED_WEIGHT_BPS: i32 = 5000;

/// Reviewed compact assignment weight in basis points (FR-EXP-002: 50 percent).
pub const COMPACT_WEIGHT_BPS: i32 = 5000;

/// Reviewed total assignment weight in basis points.
pub const TOTAL_WEIGHT_BPS: i32 = 10_000;

/// Reviewed outcome window for counted-exposure maturity (ADR-0005).
pub const OUTCOME_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// Reviewed analysis review window (ADR-0005).
pub const REVIEW_WINDOW: Duration = Duration::from_secs(90 * 24 * 60 * 60);

/// Typed identity of the one reviewed onboarding layout experiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageProfileOnboardingExperimentId;

impl LanguageProfileOnboardingExperimentId {
    /// Canonical persisted experiment ID for this slice.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
    }

    /// Accept only the reviewed ID; any other stored value is corruption.
    pub fn try_from_stored(value: &str) -> Result<Self, ExperimentConfigurationRepositoryError> {
        if value == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID {
            Ok(Self)
        } else {
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        }
    }
}

/// Typed identity of the reviewed experiment version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageProfileOnboardingExperimentVersion;

impl LanguageProfileOnboardingExperimentVersion {
    /// Canonical persisted version for this slice.
    #[must_use]
    pub const fn as_i32(self) -> i32 {
        LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
    }

    /// Accept only reviewed version `1`; any other stored value is corruption.
    pub fn try_from_stored(value: i32) -> Result<Self, ExperimentConfigurationRepositoryError> {
        if value == LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION {
            Ok(Self)
        } else {
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        }
    }
}

/// Persisted guided/compact weights for version `1`.
///
/// FR-EXP-002 requires 50 percent each. Other splits are corruption for this slice,
/// even when they would sum to [`TOTAL_WEIGHT_BPS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentVariantWeights {
    guided_weight_bps: i32,
    compact_weight_bps: i32,
}

impl ExperimentVariantWeights {
    /// Reviewed 50/50 weights for this experiment version.
    pub const REVIEWED_FIFTY_FIFTY: Self = Self {
        guided_weight_bps: GUIDED_WEIGHT_BPS,
        compact_weight_bps: COMPACT_WEIGHT_BPS,
    };

    /// Accept only the reviewed 50/50 split.
    pub fn try_from_stored(
        guided_weight_bps: i32,
        compact_weight_bps: i32,
    ) -> Result<Self, ExperimentConfigurationRepositoryError> {
        if guided_weight_bps == GUIDED_WEIGHT_BPS && compact_weight_bps == COMPACT_WEIGHT_BPS {
            Ok(Self::REVIEWED_FIFTY_FIFTY)
        } else {
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        }
    }

    #[must_use]
    pub const fn guided_weight_bps(self) -> i32 {
        self.guided_weight_bps
    }

    #[must_use]
    pub const fn compact_weight_bps(self) -> i32 {
        self.compact_weight_bps
    }
}

/// Bounded versioned length-prefix/hash/bucket assignment rule.
#[derive(Clone, PartialEq, Eq)]
pub struct AssignmentRuleVersion(Box<str>);

impl AssignmentRuleVersion {
    /// Accept a stored version of 1..=128 Unicode scalars.
    pub fn try_from_stored(value: &str) -> Result<Self, ExperimentConfigurationRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_ASSIGNMENT_RULE_VERSION_CHARS {
            return Err(ExperimentConfigurationRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for AssignmentRuleVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("AssignmentRuleVersion(BOUNDED)")
    }
}

/// Reviewed 24-hour outcome window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentOutcomeWindow;

impl ExperimentOutcomeWindow {
    /// Canonical persisted outcome window.
    #[must_use]
    pub const fn as_duration(self) -> Duration {
        OUTCOME_WINDOW
    }

    /// Accept only the reviewed 24-hour window.
    pub fn try_from_stored(
        value: Duration,
    ) -> Result<Self, ExperimentConfigurationRepositoryError> {
        if value == OUTCOME_WINDOW {
            Ok(Self)
        } else {
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        }
    }
}

/// Reviewed 90-day review window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentReviewWindow;

impl ExperimentReviewWindow {
    /// Canonical persisted review window.
    #[must_use]
    pub const fn as_duration(self) -> Duration {
        REVIEW_WINDOW
    }

    /// Accept only the reviewed 90-day window.
    pub fn try_from_stored(
        value: Duration,
    ) -> Result<Self, ExperimentConfigurationRepositoryError> {
        if value == REVIEW_WINDOW {
            Ok(Self)
        } else {
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        }
    }
}

/// Bounded safety-stop reason; required only for `stopped` lifecycle.
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentStopReason(Box<str>);

impl ExperimentStopReason {
    /// Accept a stored reason of 1..=64 Unicode scalars.
    pub fn try_from_stored(value: &str) -> Result<Self, ExperimentConfigurationRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_STOP_REASON_CHARS {
            return Err(ExperimentConfigurationRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for ExperimentStopReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ExperimentStopReason(BOUNDED)")
    }
}

/// Lifecycle of the one modeled experiment, with timestamps required by status.
///
/// Activation (`Active`) is independent of feature enablement (FR-EXP-001, ADR-0005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExperimentLifecycle {
    Draft,
    Active {
        started_at: ServerInstant,
    },
    Stopped {
        started_at: ServerInstant,
        stopped_at: ServerInstant,
        stop_reason: ExperimentStopReason,
    },
    Ended {
        started_at: ServerInstant,
        stopped_at: ServerInstant,
    },
}

impl ExperimentLifecycle {
    /// Canonical persisted status token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active { .. } => "active",
            Self::Stopped { .. } => "stopped",
            Self::Ended { .. } => "ended",
        }
    }

    /// Reconstruct lifecycle from stored status and optional evidence fields.
    pub fn try_from_stored(
        status: &str,
        started_at: Option<ServerInstant>,
        stopped_at: Option<ServerInstant>,
        stop_reason: Option<&str>,
    ) -> Result<Self, ExperimentConfigurationRepositoryError> {
        match (status, started_at, stopped_at, stop_reason) {
            ("draft", None, None, None) => Ok(Self::Draft),
            ("active", Some(started_at), None, None) => Ok(Self::Active { started_at }),
            ("stopped", Some(started_at), Some(stopped_at), Some(reason_text)) => {
                if stopped_at < started_at {
                    return Err(ExperimentConfigurationRepositoryError::CorruptStoredState);
                }
                Ok(Self::Stopped {
                    started_at,
                    stopped_at,
                    stop_reason: ExperimentStopReason::try_from_stored(reason_text)?,
                })
            }
            ("ended", Some(started_at), Some(stopped_at), None) => {
                if stopped_at < started_at {
                    return Err(ExperimentConfigurationRepositoryError::CorruptStoredState);
                }
                Ok(Self::Ended {
                    started_at,
                    stopped_at,
                })
            }
            _ => Err(ExperimentConfigurationRepositoryError::CorruptStoredState),
        }
    }

    /// True only for currently active experimental delivery.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

/// Loaded configuration for `language-profile-onboarding-layout` version `1`.
///
/// Missing configuration is represented by `Ok(None)` on the port, not by
/// inventing an active experiment or substituting feature enablement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentConfiguration {
    pub experiment_id: LanguageProfileOnboardingExperimentId,
    pub experiment_version: LanguageProfileOnboardingExperimentVersion,
    pub lifecycle: ExperimentLifecycle,
    pub weights: ExperimentVariantWeights,
    pub assignment_rule_version: AssignmentRuleVersion,
    pub outcome_window: ExperimentOutcomeWindow,
    pub review_window: ExperimentReviewWindow,
    pub updated_at: ServerInstant,
}

impl ExperimentConfiguration {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        lifecycle: ExperimentLifecycle,
        weights: ExperimentVariantWeights,
        assignment_rule_version: AssignmentRuleVersion,
        outcome_window: ExperimentOutcomeWindow,
        review_window: ExperimentReviewWindow,
        updated_at: ServerInstant,
    ) -> Self {
        Self {
            experiment_id,
            experiment_version,
            lifecycle,
            weights,
            assignment_rule_version,
            outcome_window,
            review_window,
            updated_at,
        }
    }
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExperimentConfigurationRepositoryError {
    /// Storage was unavailable or the bounded read could not be completed.
    #[error("experiment configuration repository unavailable")]
    Unavailable,
    /// Stored values do not reconstruct one valid experiment-configuration row.
    #[error("stored experiment configuration is invalid")]
    CorruptStoredState,
}

/// Experiment-configuration persistence owned by `onboarding`.
///
/// Implementations of [`Self::load_language_profile_onboarding_experiment`] must:
///
/// 1. read only the `language-profile-onboarding-layout` version `1` experiment;
/// 2. never join, load, or interpret feature-flag configuration;
/// 3. return `Ok(None)` when the row is absent;
/// 4. return `Err(CorruptStoredState)` when stored values are malformed; and
/// 5. return `Err(Unavailable)` when storage cannot complete the read.
///
/// Callers distinguish draft, active, stopped, ended, missing, and malformed
/// outcomes without treating feature enablement as a substitute for this row.
#[async_trait]
pub trait ExperimentConfigurationRepository: Send + Sync {
    /// Load the single-purpose onboarding layout-experiment configuration.
    async fn load_language_profile_onboarding_experiment(
        &self,
    ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(micros: i64) -> ServerInstant {
        ServerInstant::from_unix_micros(micros)
    }

    fn rule_version() -> AssignmentRuleVersion {
        AssignmentRuleVersion::try_from_stored("layout-v1").expect("reviewed rule version")
    }

    #[test]
    fn experiment_id_rejects_feature_key_and_other_ids() {
        assert_eq!(
            LanguageProfileOnboardingExperimentId::try_from_stored(
                "language-profile-onboarding-enabled"
            ),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            LanguageProfileOnboardingExperimentId::try_from_stored("other-experiment"),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        );
        assert!(
            LanguageProfileOnboardingExperimentId::try_from_stored(
                LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
            )
            .is_ok()
        );
    }

    #[test]
    fn reviewed_weights_are_fifty_fifty_and_sum_to_total() {
        let weights = ExperimentVariantWeights::try_from_stored(5_000, 5_000)
            .expect("reviewed 50/50 weights");
        assert_eq!(weights.guided_weight_bps(), GUIDED_WEIGHT_BPS);
        assert_eq!(weights.compact_weight_bps(), COMPACT_WEIGHT_BPS);
        assert_eq!(
            weights.guided_weight_bps() + weights.compact_weight_bps(),
            TOTAL_WEIGHT_BPS
        );
        assert_eq!(
            ExperimentVariantWeights::try_from_stored(6_000, 4_000),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn lifecycle_reconstructs_reviewed_states_and_rejects_incoherent_rows() {
        let started = instant(1);
        let stopped = instant(2);
        assert_eq!(
            ExperimentLifecycle::try_from_stored("draft", None, None, None).unwrap(),
            ExperimentLifecycle::Draft
        );
        assert!(
            ExperimentLifecycle::try_from_stored("active", Some(started), None, None)
                .unwrap()
                .is_active()
        );
        assert!(!ExperimentLifecycle::Draft.is_active());
        assert!(
            ExperimentLifecycle::try_from_stored(
                "stopped",
                Some(started),
                Some(stopped),
                Some("protection_regression")
            )
            .is_ok()
        );
        assert_eq!(
            ExperimentLifecycle::try_from_stored("active", None, None, None),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            ExperimentLifecycle::try_from_stored(
                "stopped",
                Some(stopped),
                Some(started),
                Some("protection_regression")
            ),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn configuration_assembles_without_feature_enablement_fields() {
        let configuration = ExperimentConfiguration::new(
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            ExperimentLifecycle::Draft,
            ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY,
            rule_version(),
            ExperimentOutcomeWindow::try_from_stored(OUTCOME_WINDOW).unwrap(),
            ExperimentReviewWindow::try_from_stored(REVIEW_WINDOW).unwrap(),
            instant(3),
        );
        assert_eq!(
            configuration.experiment_id.as_str(),
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID
        );
        assert_eq!(
            configuration.experiment_version.as_i32(),
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION
        );
        assert_eq!(configuration.lifecycle.as_str(), "draft");
        assert!(!configuration.lifecycle.is_active());
    }
}
