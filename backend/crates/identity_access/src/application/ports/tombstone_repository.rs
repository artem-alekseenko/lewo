//! Deleted-identity non-rebinding persistence boundary.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

use super::ExternalIdentity;

/// Deterministic tombstone write result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TombstoneWriteResult {
    Created { blocked_until: ServerInstant },
    AlreadyProtected { blocked_until: ServerInstant },
}

/// Current non-rebinding result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TombstoneLookupResult {
    NotBlocked,
    BlockedUntil(ServerInstant),
}

/// Fail-closed repository outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TombstoneRepositoryError {
    #[error("deleted-identity tombstone repository unavailable")]
    Unavailable,
    #[error("deleted-identity digest configuration is invalid")]
    CryptoConfiguration,
    #[error("deleted-identity verification key coverage is incomplete")]
    VerificationCoverageGap,
    #[error("deleted-identity tombstone state conflicts")]
    Conflict,
    #[error("stored deleted-identity tombstone is invalid")]
    CorruptStoredState,
}

/// Non-rebinding tombstone persistence. Raw issuer/subject values are never stored.
#[async_trait]
pub trait TombstoneRepository: Send + Sync {
    /// Readiness/startup validation for complete active tombstone key coverage.
    ///
    /// Runtime `/ready` (T275) calls this through [`IdentityRuntime::validate_tombstone_coverage`].
    /// Implementations must fail request lookups closed until this bounded readiness
    /// primitive has succeeded.
    async fn validate_active_key_coverage(&self) -> Result<(), TombstoneRepositoryError>;

    async fn create(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneWriteResult, TombstoneRepositoryError>;

    async fn lookup(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneLookupResult, TombstoneRepositoryError>;
}
