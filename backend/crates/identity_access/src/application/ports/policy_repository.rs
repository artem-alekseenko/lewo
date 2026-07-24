//! Persistence boundary for exact policy principals and their complete policy state.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

use super::ExternalIdentity;
use super::provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, PolicyLifecycle, ProductAccessDecision,
    RequiredConsentDecision, ValidatedPolicyProvision,
};

/// Opaque internal policy-principal row identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PolicyPrincipalId([u8; 16]);

impl PolicyPrincipalId {
    #[must_use]
    pub(crate) const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub(crate) const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for PolicyPrincipalId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PolicyPrincipalId(OPAQUE)")
    }
}

/// Complete state loaded for one exact external identity binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyPrincipalSnapshot {
    pub policy_principal_id: PolicyPrincipalId,
    pub source_version: String,
    pub lifecycle: PolicyLifecycle,
    pub product_access: ProductAccessDecision,
    pub required_consent: RequiredConsentDecision,
    pub adult_eligibility: AdultEligibilityDecision,
    pub adult_evidence: Option<AdultPolicyEvidence>,
    pub policy_version: String,
    pub decided_at: ServerInstant,
    pub valid_until: ServerInstant,
}

/// Atomic repository write outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyRepositoryWriteResult {
    Created,
    Updated,
    Unchanged,
}

/// Credential-safe persistence failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PolicyRepositoryError {
    #[error("policy repository unavailable")]
    Unavailable,
    #[error("policy evidence conflicts with stored state")]
    Conflict,
    #[error("stored policy state is invalid")]
    CorruptStoredState,
}

/// Atomic policy-principal persistence owned by `identity_access`.
#[async_trait]
pub trait PolicyRepository: Send + Sync {
    /// Read the unique principal and its required state as one consistent result.
    async fn find_by_external_identity(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<Option<PolicyPrincipalSnapshot>, PolicyRepositoryError>;

    /// Insert or explicitly supersede principal and policy state in one transaction.
    async fn provision(
        &self,
        provision: &ValidatedPolicyProvision,
    ) -> Result<PolicyRepositoryWriteResult, PolicyRepositoryError>;
}
