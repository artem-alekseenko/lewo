//! Free-quota guard port (ADR 0003 section 2, research R7, FM-009).

use async_trait::async_trait;

use super::source::SourceDeclaration;

/// Result of a reservation attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaGrant<R> {
    /// The call is covered by the free quota.
    Reserved(R),
    /// The cap would be exceeded or the source is exhausted: skip it.
    Refused,
    /// The source declares no free quota and skips the ledger.
    Unmetered,
}

/// The quota ledger failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaGuardError;

/// Reserves free quota before a call and settles it afterwards.
#[async_trait]
pub trait QuotaGuard: Send + Sync {
    type Reservation: Send;

    async fn reserve(
        &self,
        declaration: &SourceDeclaration,
        cost: u64,
    ) -> Result<QuotaGrant<Self::Reservation>, QuotaGuardError>;

    /// Moves the reserved cost to used after the call was sent.
    async fn settle(&self, reservation: Self::Reservation) -> Result<(), QuotaGuardError>;

    /// Records a provider quota error: the source is exhausted until its period ends.
    async fn mark_exhausted(&self, reservation: Self::Reservation) -> Result<(), QuotaGuardError>;

    /// Used plus reserved share of the declared limit in the current period;
    /// `None` for a source without a quota.
    async fn used_ratio(
        &self,
        declaration: &SourceDeclaration,
    ) -> Result<Option<f64>, QuotaGuardError> {
        let _ = declaration;
        Ok(None)
    }
}
