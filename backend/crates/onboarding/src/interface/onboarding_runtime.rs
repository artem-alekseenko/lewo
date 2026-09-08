//! Module-owned construction boundary for guided onboarding application services.
//!
//! Cross-crate composition can supply a prepared `onboarding` capability pool
//! without importing this module's private infrastructure namespace. Feature
//! enablement stays on [`FeatureConfigurationRepository`] and is independent of
//! experiment configuration (FR-EXP-001).

use std::sync::Arc;

use sqlx::PgPool;
use thiserror::Error;

use crate::application::AssignExperiment;
use crate::application::CreateOrResumeScreenResolution;
use crate::application::DeliverProfileEvent;
use crate::application::FinalizeScreenResolution;
use crate::application::OnboardingAuditPolicy;
use crate::application::RecordCompatibilityFailure;
use crate::application::StopExperimentDelivery;
use crate::application::StopExperimentDeliveryRepository;
use crate::application::create_or_resume_screen_resolution::ScreenResolutionRepository;
use crate::application::finalize_screen_resolution::FinalizeScreenResolutionRepository;
use crate::application::ports::CompletionProjectionRepository;
use crate::application::ports::ExperimentAssignmentRepository;
use crate::application::ports::ExperimentConfigurationRepository;
use crate::application::ports::FeatureConfigurationRepository;
use crate::application::ports::OnboardingAudit;
use crate::application::record_compatibility_failure::RecordCompatibilityFailureRepository;
use crate::infrastructure::repositories::assignment_repository::SqlxExperimentAssignmentRepository;
use crate::infrastructure::repositories::completion_repository::SqlxCompletionProjectionRepository;
use crate::infrastructure::repositories::experiment_config_repository::SqlxExperimentConfigurationRepository;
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
    experiment_configuration: Arc<dyn ExperimentConfigurationRepository>,
    create_or_resume: CreateOrResumeScreenResolution,
    finalize: FinalizeScreenResolution,
    record_compatibility_failure: RecordCompatibilityFailure,
    assign_experiment: AssignExperiment,
    deliver_profile_event: DeliverProfileEvent,
    stop_experiment_delivery: StopExperimentDelivery,
    audit_policy: OnboardingAuditPolicy,
}

impl OnboardingRuntime {
    /// Construct the module facade from a prepared onboarding-capability pool.
    pub fn new(pool: PgPool) -> Result<Self, OnboardingRuntimeError> {
        let feature_configuration: Arc<dyn FeatureConfigurationRepository> =
            Arc::new(SqlxFeatureConfigurationRepository::new(pool.clone()));
        let experiment_sqlx = Arc::new(SqlxExperimentConfigurationRepository::new(pool.clone()));
        let experiment_configuration: Arc<dyn ExperimentConfigurationRepository> =
            Arc::clone(&experiment_sqlx) as _;
        let stop_experiment_repository: Arc<dyn StopExperimentDeliveryRepository> =
            Arc::clone(&experiment_sqlx) as _;
        let assignments: Arc<dyn ExperimentAssignmentRepository> =
            Arc::new(SqlxExperimentAssignmentRepository::new(pool.clone()));
        let sessions = Arc::new(SqlxSessionDocumentRepository::new(pool.clone()));
        let completions: Arc<dyn CompletionProjectionRepository> =
            Arc::new(SqlxCompletionProjectionRepository::new(pool.clone()));
        let audit: Arc<dyn OnboardingAudit> = Arc::new(SqlxOnboardingAuditRepository::new(pool));
        let audit_policy = OnboardingAuditPolicy::new(audit, ONBOARDING_AUDIT_RULE_VERSION)
            .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
        let resolutions: Arc<dyn ScreenResolutionRepository> = Arc::clone(&sessions) as _;
        let finalize_repo: Arc<dyn FinalizeScreenResolutionRepository> = Arc::clone(&sessions) as _;
        let compatibility_repo: Arc<dyn RecordCompatibilityFailureRepository> = sessions as _;
        Ok(Self {
            feature_configuration,
            experiment_configuration: Arc::clone(&experiment_configuration),
            create_or_resume: CreateOrResumeScreenResolution::new(resolutions),
            finalize: FinalizeScreenResolution::new(finalize_repo),
            record_compatibility_failure: RecordCompatibilityFailure::new(
                compatibility_repo,
                audit_policy.clone(),
            ),
            assign_experiment: AssignExperiment::new(
                assignments,
                experiment_configuration,
                audit_policy.clone(),
            ),
            deliver_profile_event: DeliverProfileEvent::new(completions),
            stop_experiment_delivery: StopExperimentDelivery::new(
                stop_experiment_repository,
                audit_policy.clone(),
            ),
            audit_policy,
        })
    }

    /// Reviewed `language-profile-onboarding-enabled` feature-configuration port.
    #[must_use]
    pub fn feature_configuration(&self) -> Arc<dyn FeatureConfigurationRepository> {
        Arc::clone(&self.feature_configuration)
    }

    /// Reviewed `language-profile-onboarding-layout` experiment-configuration port.
    #[must_use]
    pub fn experiment_configuration(&self) -> Arc<dyn ExperimentConfigurationRepository> {
        Arc::clone(&self.experiment_configuration)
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

    /// Sticky layout-experiment assignment use case.
    #[must_use]
    pub fn assign_experiment(&self) -> AssignExperiment {
        self.assign_experiment.clone()
    }

    /// Idempotent `FirstLanguageSetAcceptedV1` completion-projection delivery.
    #[must_use]
    pub fn deliver_profile_event(&self) -> DeliverProfileEvent {
        self.deliver_profile_event.clone()
    }

    /// Protection-regression stop of new experimental delivery (FR-EXP-014/015).
    #[must_use]
    pub fn stop_experiment_delivery(&self) -> StopExperimentDelivery {
        self.stop_experiment_delivery.clone()
    }

    /// Shared onboarding audit policy for composition fail-safe guided delivery.
    #[must_use]
    pub fn audit_policy(&self) -> OnboardingAuditPolicy {
        self.audit_policy.clone()
    }
}
