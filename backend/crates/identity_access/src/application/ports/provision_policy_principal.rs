//! Trusted policy-principal provisioning application boundary.
//!
//! The production **Policy Principal Provisioning Boundary producer is outside this
//! feature**. That future registration/account-policy capability must authenticate and
//! authorize its own producer and call only this provider-neutral application port. It
//! must never write `identity_access` tables directly.
//!
//! Synthetic fixtures are permitted only in tests and other explicitly non-production
//! environments. An ordinary Firebase token, or a verified Firebase identity by itself,
//! is not product-access, consent, lifecycle, or adult-policy evidence. Production guided
//! onboarding must remain closed until reliable access and required-consent evidence has
//! been explicitly provisioned through this boundary.

use std::fmt;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

use super::ExternalIdentity;

/// Persisted account lifecycle supplied by the trusted policy producer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLifecycle {
    Active,
    Disabled,
    DeletionPending,
    Deleted,
}

impl PolicyLifecycle {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::DeletionPending => "deletion_pending",
            Self::Deleted => "deleted",
        }
    }

    /// Resolve an explicitly allowed lifecycle transition.
    ///
    /// The feature documents no reactivation path. Access-denying states may
    /// only remain unchanged or advance toward deletion; absent transitions
    /// fail closed.
    #[must_use]
    pub const fn transition_to(self, next: Self) -> Option<PolicyLifecycleTransition> {
        match (self, next) {
            (current, proposed) if current as u8 == proposed as u8 => {
                Some(PolicyLifecycleTransition::SupersedingEvidence)
            }
            (Self::Active, Self::Disabled) => Some(PolicyLifecycleTransition::Disable),
            (Self::Active | Self::Disabled, Self::DeletionPending) => {
                Some(PolicyLifecycleTransition::BeginDeletion)
            }
            (Self::Active | Self::Disabled | Self::DeletionPending, Self::Deleted) => {
                Some(PolicyLifecycleTransition::CompleteDeletion)
            }
            _ => None,
        }
    }
}

/// Closed transition vocabulary for persisted account lifecycle evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLifecycleTransition {
    SupersedingEvidence,
    Disable,
    BeginDeletion,
    CompleteDeletion,
}

/// Independent product-access decision. Only `Allowed` is positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductAccessDecision {
    Allowed,
    Denied,
    Unknown,
    Unavailable,
}

impl ProductAccessDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn is_reliably_allowed(self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Independent required-consent decision. Only `Satisfied` is positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredConsentDecision {
    Satisfied,
    Unsatisfied,
    Unknown,
    Unavailable,
}

impl RequiredConsentDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Satisfied => "satisfied",
            Self::Unsatisfied => "unsatisfied",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn is_reliably_satisfied(self) -> bool {
        matches!(self, Self::Satisfied)
    }
}

/// Independent adult experiment-eligibility state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdultEligibilityDecision {
    Confirmed,
    Ineligible,
    Unknown,
    Unavailable,
}

impl AdultEligibilityDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Ineligible => "ineligible",
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
        }
    }

    #[must_use]
    pub const fn requires_evidence(self) -> bool {
        matches!(self, Self::Confirmed | Self::Ineligible)
    }
}

/// Bounded, provider-neutral adult evidence metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdultPolicyEvidence {
    pub kind: String,
    pub version: String,
}

/// Explicit command accepted only from the trusted provisioning boundary.
#[derive(Clone, PartialEq, Eq)]
pub struct ProvisionPolicyPrincipalCommand {
    pub external_identity: ExternalIdentity,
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

impl fmt::Debug for ProvisionPolicyPrincipalCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProvisionPolicyPrincipalCommand")
            .field("external_identity", &"VERIFIED_REDACTED")
            .field("source_version", &self.source_version)
            .field("lifecycle", &self.lifecycle)
            .field("product_access", &self.product_access)
            .field("required_consent", &self.required_consent)
            .field("adult_eligibility", &self.adult_eligibility)
            .field("adult_evidence", &self.adult_evidence)
            .field("policy_version", &self.policy_version)
            .field("decided_at", &self.decided_at)
            .field("valid_until", &self.valid_until)
            .finish()
    }
}

/// Validated record passed from the application service to its repository port.
#[derive(Clone, PartialEq, Eq)]
pub struct ValidatedPolicyProvision {
    command: ProvisionPolicyPrincipalCommand,
    recorded_at: ServerInstant,
}

impl ValidatedPolicyProvision {
    pub(crate) fn new(
        command: ProvisionPolicyPrincipalCommand,
        recorded_at: ServerInstant,
    ) -> Self {
        Self {
            command,
            recorded_at,
        }
    }

    #[must_use]
    pub fn command(&self) -> &ProvisionPolicyPrincipalCommand {
        &self.command
    }

    #[must_use]
    pub const fn recorded_at(&self) -> ServerInstant {
        self.recorded_at
    }
}

impl fmt::Debug for ValidatedPolicyProvision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValidatedPolicyProvision")
            .field("command", &self.command)
            .field("recorded_at", &self.recorded_at)
            .finish()
    }
}

/// Deterministic result of provisioning one exact policy principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisionPolicyPrincipalResult {
    Created,
    Updated,
    Unchanged,
}

/// Bounded fail-closed application failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProvisionPolicyPrincipalError {
    #[error("required policy provisioning data is missing")]
    MissingData,
    #[error("policy provisioning evidence is stale")]
    StaleEvidence,
    #[error("policy provisioning evidence is ambiguous")]
    AmbiguousEvidence,
    #[error("policy provisioning evidence conflicts")]
    ConflictingEvidence,
    #[error("policy principal repository is unavailable")]
    RepositoryUnavailable,
    #[error("policy principal persistence conflict")]
    PersistenceConflict,
    #[error("stored policy principal state is invalid")]
    StoredStateInvalid,
}

/// Provider-neutral provisioning boundary used by the external trusted producer.
#[async_trait]
pub trait ProvisionPolicyPrincipal: Send + Sync {
    async fn provision(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError>;
}
