//! Fail-closed policy-principal provisioning service.

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{ServerClock, ServerInstant};

use super::ports::policy_repository::{
    PolicyRepository, PolicyRepositoryError, PolicyRepositoryWriteResult,
};
use super::ports::provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, ProvisionPolicyPrincipal,
    ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult,
    ValidatedPolicyProvision,
};

const MAX_SOURCE_VERSION_CHARS: usize = 128;
const MAX_POLICY_VERSION_CHARS: usize = 128;
const MAX_ADULT_EVIDENCE_KIND_CHARS: usize = 64;
const MAX_ADULT_EVIDENCE_VERSION_CHARS: usize = 128;

/// Application service invoked explicitly by the trusted external producer.
#[derive(Clone)]
pub struct PolicyPrincipalProvisioner {
    repository: Arc<dyn PolicyRepository>,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl PolicyPrincipalProvisioner {
    #[must_use]
    pub fn new(
        repository: Arc<dyn PolicyRepository>,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Self {
        Self { repository, clock }
    }

    pub async fn provision(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        <Self as ProvisionPolicyPrincipal>::provision(self, command).await
    }
}

#[async_trait]
impl ProvisionPolicyPrincipal for PolicyPrincipalProvisioner {
    async fn provision(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        let now = self.clock.now();
        validate_command(&command, now)?;
        let provision = ValidatedPolicyProvision::new(command, now);
        self.repository
            .provision(&provision)
            .await
            .map(map_write_result)
            .map_err(map_repository_error)
    }
}

fn validate_command(
    command: &ProvisionPolicyPrincipalCommand,
    now: ServerInstant,
) -> Result<(), ProvisionPolicyPrincipalError> {
    validate_required_text(&command.source_version, MAX_SOURCE_VERSION_CHARS)?;
    validate_required_text(&command.policy_version, MAX_POLICY_VERSION_CHARS)?;

    let decided = command.decided_at.as_unix_micros();
    let valid_until = command.valid_until.as_unix_micros();
    let current = now.as_unix_micros();
    if decided > current || valid_until <= decided {
        return Err(ProvisionPolicyPrincipalError::ConflictingEvidence);
    }
    if current >= valid_until {
        return Err(ProvisionPolicyPrincipalError::StaleEvidence);
    }

    match (command.adult_eligibility, command.adult_evidence.as_ref()) {
        (AdultEligibilityDecision::Confirmed | AdultEligibilityDecision::Ineligible, None) => {
            Err(ProvisionPolicyPrincipalError::MissingData)
        }
        (
            AdultEligibilityDecision::Confirmed | AdultEligibilityDecision::Ineligible,
            Some(evidence),
        ) => validate_adult_evidence(evidence),
        (AdultEligibilityDecision::Unknown | AdultEligibilityDecision::Unavailable, Some(_)) => {
            Err(ProvisionPolicyPrincipalError::AmbiguousEvidence)
        }
        (AdultEligibilityDecision::Unknown | AdultEligibilityDecision::Unavailable, None) => Ok(()),
    }
}

fn validate_adult_evidence(
    evidence: &AdultPolicyEvidence,
) -> Result<(), ProvisionPolicyPrincipalError> {
    validate_required_text(&evidence.kind, MAX_ADULT_EVIDENCE_KIND_CHARS)?;
    validate_required_text(&evidence.version, MAX_ADULT_EVIDENCE_VERSION_CHARS)
}

fn validate_required_text(
    value: &str,
    max_chars: usize,
) -> Result<(), ProvisionPolicyPrincipalError> {
    if value.is_empty() {
        return Err(ProvisionPolicyPrincipalError::MissingData);
    }
    if value.chars().count() > max_chars || value.chars().any(char::is_control) {
        return Err(ProvisionPolicyPrincipalError::AmbiguousEvidence);
    }
    Ok(())
}

fn map_write_result(result: PolicyRepositoryWriteResult) -> ProvisionPolicyPrincipalResult {
    match result {
        PolicyRepositoryWriteResult::Created => ProvisionPolicyPrincipalResult::Created,
        PolicyRepositoryWriteResult::Updated => ProvisionPolicyPrincipalResult::Updated,
        PolicyRepositoryWriteResult::Unchanged => ProvisionPolicyPrincipalResult::Unchanged,
    }
}

fn map_repository_error(error: PolicyRepositoryError) -> ProvisionPolicyPrincipalError {
    match error {
        PolicyRepositoryError::Unavailable => ProvisionPolicyPrincipalError::RepositoryUnavailable,
        PolicyRepositoryError::Conflict => ProvisionPolicyPrincipalError::PersistenceConflict,
        PolicyRepositoryError::CorruptStoredState => {
            ProvisionPolicyPrincipalError::StoredStateInvalid
        }
    }
}
