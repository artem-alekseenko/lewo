//! Application ports for `onboarding`.
//!
//! Feature-configuration persistence is the dependency-direction boundary for
//! enablement (FR-EXP-001, ADR-0001, ADR-0005). Concrete screen negotiation,
//! experiment assignment, event ingestion, and exposure ports remain deferred
//! until their feature tasks.

pub mod feature_configuration_repository;

pub use feature_configuration_repository::{
    FeatureConfiguration, FeatureConfigurationRepository, FeatureConfigurationRepositoryError,
    FeatureConfigurationVersion, FeatureDefaultBehavior, LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
    LanguageProfileOnboardingFeatureKey,
};
