//! Persistence boundary for product users and exact-principal mappings.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::policy_repository::PolicyPrincipalId;
use crate::domain::mapping_conflict::MappingConflictKind;

/// Bounded mapping-rule version accepted by the repository.
#[derive(Clone, PartialEq, Eq)]
pub struct MappingRuleVersion(Box<str>);

impl MappingRuleVersion {
    pub fn new(value: String) -> Result<Self, MappingRepositoryError> {
        if value.is_empty() || value.chars().count() > 128 {
            return Err(MappingRepositoryError::InvalidInput);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for MappingRuleVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("MappingRuleVersion(BOUNDED)")
    }
}

/// Whether this call committed the mapping or converged to an authoritative winner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingCreateOutcome {
    Created,
    AuthoritativeWinner,
}

/// Deterministic mapping result without external-identity details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingResolution {
    pub product_user_id: ProductUserId,
    pub outcome: MappingCreateOutcome,
}

/// Authoritative mapping-repository failure classification for resolution flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingRepositoryFailure {
    Conflict(MappingConflictKind),
    StorageUnavailable,
    InvalidInternalState,
}

/// Classify a mapping lookup failure for identity resolution.
#[must_use]
pub const fn classify_find_error(error: MappingRepositoryError) -> MappingRepositoryFailure {
    match error {
        MappingRepositoryError::CorruptStoredState => {
            MappingRepositoryFailure::Conflict(MappingConflictKind::AmbiguousMapping)
        }
        MappingRepositoryError::Conflict => {
            MappingRepositoryFailure::Conflict(MappingConflictKind::UnresolvableWinner)
        }
        MappingRepositoryError::Unavailable => MappingRepositoryFailure::StorageUnavailable,
        MappingRepositoryError::InvalidInput => MappingRepositoryFailure::InvalidInternalState,
    }
}

/// Classify a mapping create/converge failure for identity resolution.
#[must_use]
pub const fn classify_create_error(error: MappingRepositoryError) -> MappingRepositoryFailure {
    match error {
        MappingRepositoryError::CorruptStoredState => {
            MappingRepositoryFailure::Conflict(MappingConflictKind::CorruptState)
        }
        MappingRepositoryError::Conflict => {
            MappingRepositoryFailure::Conflict(MappingConflictKind::UnresolvableWinner)
        }
        MappingRepositoryError::Unavailable => MappingRepositoryFailure::StorageUnavailable,
        MappingRepositoryError::InvalidInput => MappingRepositoryFailure::InvalidInternalState,
    }
}

/// Bounded conflict and availability outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MappingRepositoryError {
    #[error("mapping repository input is invalid")]
    InvalidInput,
    #[error("mapping repository unavailable")]
    Unavailable,
    #[error("mapping state conflict")]
    Conflict,
    #[error("stored mapping state is invalid")]
    CorruptStoredState,
}

/// Atomic ProductUser and mapping persistence.
#[async_trait]
pub trait MappingRepository: Send + Sync {
    async fn find_by_policy_principal(
        &self,
        policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError>;

    /// Create one candidate ProductUser/mapping or return the committed unique winner.
    ///
    /// A uniqueness loser must roll back its candidate ProductUser before returning.
    async fn create_or_resolve(
        &self,
        policy_principal_id: PolicyPrincipalId,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError>;
}
