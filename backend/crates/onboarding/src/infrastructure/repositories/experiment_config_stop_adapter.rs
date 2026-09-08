//! Transactional protection-regression stop + experiment-stop audit (T177).
//!
//! The lifecycle function and audit insert share one owning PostgreSQL
//! transaction. An audit-write failure rolls the Active → Stopped transition
//! back so new experimental delivery is not stopped without the required audit.
//! SQL remains in this module's adapters (ADR-0001).

use async_trait::async_trait;

use crate::application::ports::experiment_configuration_repository::ExperimentConfigurationRepositoryError;
use crate::application::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAuditError,
};
use crate::application::stop_experiment_delivery::{
    StopExperimentDeliveryError, StopExperimentDeliveryOutcome, StopExperimentDeliveryRepository,
};

use super::experiment_config_repository::{
    PersistProtectionRegressionStopOutcome, SqlxExperimentConfigurationRepository,
    persist_protection_regression_stop_on,
};
use super::onboarding_audit_repository::append_audit_in_connection;

#[async_trait]
impl StopExperimentDeliveryRepository for SqlxExperimentConfigurationRepository {
    async fn stop_language_profile_onboarding_experiment_delivery(
        &self,
        audit: AppendOnboardingAuditRecord,
    ) -> Result<StopExperimentDeliveryOutcome, StopExperimentDeliveryError> {
        let mut transaction = self
            .pool()
            .begin()
            .await
            .map_err(|_| StopExperimentDeliveryError::Unavailable)?;
        let persist_outcome = persist_protection_regression_stop_on(&mut transaction)
            .await
            .map_err(map_configuration_error)?;
        let outcome = match persist_outcome {
            PersistProtectionRegressionStopOutcome::Stopped => {
                if let Err(error) = append_audit_in_connection(&mut transaction, audit).await {
                    return Err(map_audit_error(error));
                }
                StopExperimentDeliveryOutcome::Stopped
            }
            PersistProtectionRegressionStopOutcome::AlreadyInactive => {
                StopExperimentDeliveryOutcome::AlreadyInactive
            }
        };
        transaction
            .commit()
            .await
            .map_err(|_| StopExperimentDeliveryError::Unavailable)?;
        Ok(outcome)
    }
}

const fn map_configuration_error(
    error: ExperimentConfigurationRepositoryError,
) -> StopExperimentDeliveryError {
    match error {
        ExperimentConfigurationRepositoryError::Unavailable
        | ExperimentConfigurationRepositoryError::CorruptStoredState => {
            StopExperimentDeliveryError::Unavailable
        }
    }
}

const fn map_audit_error(error: OnboardingAuditError) -> StopExperimentDeliveryError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            StopExperimentDeliveryError::Unavailable
        }
    }
}
