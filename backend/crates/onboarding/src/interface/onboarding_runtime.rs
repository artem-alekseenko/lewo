//! Module-owned construction boundary for guided onboarding application services.
//!
//! Cross-crate composition can supply a prepared `onboarding` capability pool
//! without importing this module's private infrastructure namespace. Feature
//! enablement stays on [`FeatureConfigurationRepository`] and is independent of
//! experiment configuration (FR-EXP-001).

use std::sync::Arc;

use sqlx::PgPool;
use thiserror::Error;

use crate::application::CreateOrResumeScreenResolution;
use crate::application::FinalizeScreenResolution;
use crate::application::OnboardingAuditPolicy;
use crate::application::RecordCompatibilityFailure;
use crate::application::create_or_resume_screen_resolution::ScreenResolutionRepository;
use crate::application::finalize_screen_resolution::FinalizeScreenResolutionRepository;
use crate::application::ports::FeatureConfigurationRepository;
use crate::application::ports::OnboardingAudit;
use crate::application::record_compatibility_failure::RecordCompatibilityFailureRepository;
use crate::infrastructure::repositories::feature_configuration_repository::SqlxFeatureConfigurationRepository;
use crate::infrastructure::repositories::onboarding_audit_repository::SqlxOnboardingAuditRepository;
use crate::infrastructure::repositories::session_document_repository::SqlxSessionDocumentRepository;

const ONBOARDING_AUDIT_RULE_VERSION: &str = "onboarding-audit-v1";

/// Bounded construction failure. Adapter and credential details are omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OnboardingRuntimeError {
    #[error("onboarding runtime configuration is invalid")]
    InvalidConfiguration,
}

/// Guided onboarding facade with private adapter construction.
#[derive(Clone)]
pub struct OnboardingRuntime {
    feature_configuration: Arc<dyn FeatureConfigurationRepository>,
    create_or_resume: CreateOrResumeScreenResolution,
    finalize: FinalizeScreenResolution,
    record_compatibility_failure: RecordCompatibilityFailure,
}

impl OnboardingRuntime {
    /// Construct the module facade from a prepared onboarding-capability pool.
    pub fn new(pool: PgPool) -> Result<Self, OnboardingRuntimeError> {
        let feature_configuration: Arc<dyn FeatureConfigurationRepository> =
            Arc::new(SqlxFeatureConfigurationRepository::new(pool.clone()));
        let sessions = Arc::new(SqlxSessionDocumentRepository::new(pool.clone()));
        let audit: Arc<dyn OnboardingAudit> = Arc::new(SqlxOnboardingAuditRepository::new(pool));
        let audit_policy = OnboardingAuditPolicy::new(audit, ONBOARDING_AUDIT_RULE_VERSION)
            .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
        let resolutions: Arc<dyn ScreenResolutionRepository> = Arc::clone(&sessions) as _;
        let finalize_repo: Arc<dyn FinalizeScreenResolutionRepository> = Arc::clone(&sessions) as _;
        let compatibility_repo: Arc<dyn RecordCompatibilityFailureRepository> = sessions as _;
        Ok(Self {
            feature_configuration,
            create_or_resume: CreateOrResumeScreenResolution::new(resolutions),
            finalize: FinalizeScreenResolution::new(finalize_repo),
            record_compatibility_failure: RecordCompatibilityFailure::new(
                compatibility_repo,
                audit_policy,
            ),
        })
    }

    /// Reviewed `language-profile-onboarding-enabled` feature-configuration port.
    #[must_use]
    pub fn feature_configuration(&self) -> Arc<dyn FeatureConfigurationRepository> {
        Arc::clone(&self.feature_configuration)
    }

    /// Create-or-resume screen-resolution use case.
    #[must_use]
    pub fn create_or_resume_screen_resolution(&self) -> CreateOrResumeScreenResolution {
        self.create_or_resume.clone()
    }

    /// Issued-document finalization use case.
    #[must_use]
    pub fn finalize_screen_resolution(&self) -> FinalizeScreenResolution {
        self.finalize.clone()
    }

    /// Compatibility-failure recording use case.
    #[must_use]
    pub fn record_compatibility_failure(&self) -> RecordCompatibilityFailure {
        self.record_compatibility_failure.clone()
    }
}
