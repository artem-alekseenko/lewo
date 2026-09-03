//! Persistence boundary for the single onboarding feature-enablement row.
//!
//! Feature flag `language-profile-onboarding-enabled` is a separate concept from
//! experiment assignment (FR-EXP-001, constitution IV, ADR-0005). This port MUST
//! NOT load, interpret, or return experiment configuration. It is not a generic
//! feature-flag platform.
//!
//! The port contains application/domain types only. SQLx, pools, transactions,
//! SQL text, credentials, and schema-qualified table names remain adapter
//! concerns (ADR-0001).

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Bounded configuration-version length accepted by the persistence contract.
const MAXIMUM_CONFIGURATION_VERSION_CHARS: usize = 128;

/// Exact feature key for this slice. No other key is in scope.
pub const LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY: &str = "language-profile-onboarding-enabled";

/// Typed identity of the one reviewed onboarding feature key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageProfileOnboardingFeatureKey;

impl LanguageProfileOnboardingFeatureKey {
    /// Canonical persisted key for this slice.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY
    }

    /// Accept only the reviewed key; any other stored value is corruption.
    pub fn try_from_stored(value: &str) -> Result<Self, FeatureConfigurationRepositoryError> {
        if value == LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY {
            Ok(Self)
        } else {
            Err(FeatureConfigurationRepositoryError::CorruptStoredState)
        }
    }
}

/// Default product behavior when the feature is enabled without an assignment.
///
/// Guided remains the ordinary default (FR-EXP-015, ADR-0005). Compact layout
/// is an experiment variant, not a feature-configuration default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureDefaultBehavior {
    Guided,
}

impl FeatureDefaultBehavior {
    /// Canonical persisted default-behavior token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guided => "guided",
        }
    }

    /// Accept only the reviewed default; any other stored value is corruption.
    pub fn try_from_stored(value: &str) -> Result<Self, FeatureConfigurationRepositoryError> {
        match value {
            "guided" => Ok(Self::Guided),
            _ => Err(FeatureConfigurationRepositoryError::CorruptStoredState),
        }
    }
}

/// Bounded reproducible configuration-rule version.
#[derive(Clone, PartialEq, Eq)]
pub struct FeatureConfigurationVersion(Box<str>);

impl FeatureConfigurationVersion {
    /// Accept a stored version of 1..=128 Unicode scalars.
    pub fn try_from_stored(value: &str) -> Result<Self, FeatureConfigurationRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_CONFIGURATION_VERSION_CHARS {
            return Err(FeatureConfigurationRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for FeatureConfigurationVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("FeatureConfigurationVersion(BOUNDED)")
    }
}

/// Loaded enablement state for `language-profile-onboarding-enabled`.
///
/// `enabled` controls onboarding delivery independently from experiment
/// activation. Missing configuration is represented by `Ok(None)` on the port,
/// not by inventing a default enabled row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureConfiguration {
    pub feature_key: LanguageProfileOnboardingFeatureKey,
    pub enabled: bool,
    pub default_behavior: FeatureDefaultBehavior,
    pub configuration_version: FeatureConfigurationVersion,
    pub updated_at: ServerInstant,
}

impl FeatureConfiguration {
    #[must_use]
    pub fn new(
        feature_key: LanguageProfileOnboardingFeatureKey,
        enabled: bool,
        default_behavior: FeatureDefaultBehavior,
        configuration_version: FeatureConfigurationVersion,
        updated_at: ServerInstant,
    ) -> Self {
        Self {
            feature_key,
            enabled,
            default_behavior,
            configuration_version,
            updated_at,
        }
    }
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FeatureConfigurationRepositoryError {
    /// Storage was unavailable or the bounded read could not be completed.
    #[error("feature configuration repository unavailable")]
    Unavailable,
    /// Stored values do not reconstruct one valid feature-configuration row.
    #[error("stored feature configuration is invalid")]
    CorruptStoredState,
}

/// Feature-enablement persistence owned by `onboarding`.
///
/// Implementations of [`Self::load_language_profile_onboarding_feature`] must:
///
/// 1. read only the `language-profile-onboarding-enabled` feature row;
/// 2. never join, load, or interpret experiment configuration;
/// 3. return `Ok(None)` when the row is absent;
/// 4. return `Err(CorruptStoredState)` when stored values are malformed; and
/// 5. return `Err(Unavailable)` when storage cannot complete the read.
///
/// Callers distinguish enabled, disabled, missing, and malformed outcomes
/// without treating experiment activation as a substitute for this flag.
#[async_trait]
pub trait FeatureConfigurationRepository: Send + Sync {
    /// Load the single-purpose onboarding feature-enablement configuration.
    async fn load_language_profile_onboarding_feature(
        &self,
    ) -> Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>;
}
