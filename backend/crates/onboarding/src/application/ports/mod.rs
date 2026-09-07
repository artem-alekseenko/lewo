//! Application ports for `onboarding`.
//!
//! Feature-configuration persistence is the dependency-direction boundary for
//! enablement (FR-EXP-001, ADR-0001, ADR-0005). The append-only onboarding audit
//! writer is the dependency-direction boundary for screen/experiment safety
//! facts (FR-SEC-004, ADR-0001). Screen capability negotiation lives in
//! `negotiate_screen_document`. Resolution-state create/resume lives in
//! `create_or_resume_screen_resolution`. Issued finalization lives in
//! `finalize_screen_resolution`. Compatibility-failure recording lives in
//! `record_compatibility_failure`. Experiment assignment, event ingestion,
//! and exposure ports remain deferred until their feature tasks.

pub mod feature_configuration_repository;
pub mod onboarding_audit;

pub use feature_configuration_repository::{
    FeatureConfiguration, FeatureConfigurationRepository, FeatureConfigurationRepositoryError,
    FeatureConfigurationVersion, FeatureDefaultBehavior, LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
    LanguageProfileOnboardingFeatureKey,
};
pub use onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
    OnboardingAuditAssignmentId, OnboardingAuditCorrelationId, OnboardingAuditDetail,
    OnboardingAuditDetailValue, OnboardingAuditDocumentId, OnboardingAuditError,
    OnboardingAuditLabel, OnboardingAuditVersion,
};
