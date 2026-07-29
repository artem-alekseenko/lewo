//! Staged identity-resolution unit of work (data-model identity resolution).
//!
//! `ResolveProductUser` owns the authoritative call order inside one open
//! transaction:
//!
//! 1. begin + lock exact policy principal/state
//! 2. application policy gate (lifecycle → access → consent)
//! 3. tombstone lookup (only after policy allows)
//! 4. mapping load/create (only after tombstone permits)
//!
//! Infrastructure performs persistence only; eligibility, lifecycle, consent,
//! and public error classification remain in the application layer.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::ExternalIdentity;
use super::identity_audit::{
    AppendIdentityAuditRecord, IdentityAuditCorrelationId, IdentityAuditError,
};
use super::mapping_repository::{MappingCreateOutcome, MappingRuleVersion};
use super::policy_repository::PolicyPrincipalSnapshot;
use crate::domain::mapping_conflict::MappingConflictKind;

/// Policy principal/state locked for one resolution attempt.
///
/// Downstream tombstone and mapping state are intentionally absent: the
/// application must request those stages only after the policy gate allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPolicyView {
    pub snapshot: Option<PolicyPrincipalSnapshot>,
}

/// Tombstone evidence loaded only after the policy gate allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TombstoneDecisionInput {
    pub blocked: bool,
}

/// Mapping state loaded only after the tombstone stage permits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingResolutionState {
    pub existing_mapping: Option<ProductUserId>,
}

/// Result of creating or converging on an authoritative mapping winner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingWriteResult {
    pub product_user_id: ProductUserId,
    pub outcome: MappingCreateOutcome,
}

/// Application-layer resolution failures.
///
/// These values are produced by application decision logic or by mapping
/// infrastructure classification that the application surfaces unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityResolutionApplicationError {
    #[error("product access is denied")]
    ProductAccessDenied,
    #[error("required consent is unsatisfied")]
    RequiredConsentUnsatisfied,
    #[error("eligibility decision is unavailable")]
    EligibilityUnavailable(crate::domain::eligibility::EligibilityDecisionKind),
    #[error("account is disabled")]
    AccountDisabled,
    #[error("account is deleted")]
    AccountDeleted,
    #[error("identity mapping conflict")]
    MappingConflict,
    #[error("policy decision dependency is unavailable")]
    PolicyDecisionUnavailable,
    #[error("tombstone dependency is unavailable")]
    TombstoneDependencyUnavailable,
    #[error("mapping storage is unavailable")]
    MappingStorageUnavailable,
    #[error("audit persistence is unavailable")]
    AuditPersistenceUnavailable,
    /// Commit or explicit rollback could not complete. Distinct from audit write failures.
    #[error("identity resolution transaction finalization is unavailable")]
    TransactionFinalizationUnavailable,
    #[error("invalid internal identity state")]
    InvalidInternalState,
}

/// Application-owned builder for one transactional mapping-conflict audit record.
pub type MappingConflictRecordBuilder = Box<
    dyn Fn(MappingConflictKind) -> Result<AppendIdentityAuditRecord, IdentityAuditError>
        + Send
        + Sync,
>;

/// Request-scoped execution context for one identity-resolution transaction.
pub struct IdentityResolutionExecutionContext {
    pub correlation_id: Option<IdentityAuditCorrelationId>,
    pub build_conflict_record: MappingConflictRecordBuilder,
}

/// One open identity-resolution transaction owned by `identity_access`.
///
/// Callers must invoke stages in order. Tombstone and mapping methods must not
/// be called before the application policy gate allows.
#[async_trait]
pub trait IdentityResolutionTransaction: Send {
    /// Policy principal/state locked at [`IdentityResolutionUnitOfWork::begin_and_lock`].
    fn policy_snapshot(&self) -> &LockedPolicyView;

    /// Query the deleted-identity tombstone inside the open transaction.
    async fn lookup_tombstone(
        &mut self,
    ) -> Result<TombstoneDecisionInput, IdentityResolutionApplicationError>;

    /// Load the exact-principal mapping inside the open transaction.
    ///
    /// Mapping conflicts append the conflict audit in the open transaction and
    /// return [`IdentityResolutionApplicationError::MappingConflict`]. The
    /// caller must still [`commit`](Self::commit) or
    /// [`rollback`](Self::rollback).
    async fn load_mapping(
        &mut self,
    ) -> Result<MappingResolutionState, IdentityResolutionApplicationError>;

    /// Create or converge on the authoritative mapping inside the open transaction.
    ///
    /// Mapping conflicts append the conflict audit in the open transaction and
    /// return [`IdentityResolutionApplicationError::MappingConflict`].
    async fn create_or_resolve_mapping(
        &mut self,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingWriteResult, IdentityResolutionApplicationError>;

    /// Append audit records inside the open transaction.
    async fn append_audits(
        &mut self,
        audits: Vec<AppendIdentityAuditRecord>,
    ) -> Result<(), IdentityResolutionApplicationError>;

    /// Commit every write performed in this transaction.
    async fn commit(self: Box<Self>) -> Result<(), IdentityResolutionApplicationError>;

    /// Roll back every write performed in this transaction.
    async fn rollback(self: Box<Self>) -> Result<(), IdentityResolutionApplicationError>;
}

/// Factory for one atomic identity-resolution transaction.
#[async_trait]
pub trait IdentityResolutionUnitOfWork: Send + Sync {
    /// Begin `READ COMMITTED`, lock the exact policy principal/state, and return
    /// a staged transaction. Tombstone and mapping repositories are not queried.
    async fn begin_and_lock(
        &self,
        external_identity: &ExternalIdentity,
        context: IdentityResolutionExecutionContext,
    ) -> Result<Box<dyn IdentityResolutionTransaction>, IdentityResolutionApplicationError>;
}
