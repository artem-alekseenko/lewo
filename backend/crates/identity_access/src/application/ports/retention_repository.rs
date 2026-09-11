//! Time-based identity retention persistence boundary (CL-001, ADR-0002).
//!
//! Cleanup *rules* (which horizon applies, when a batch is scheduled) remain in the
//! application service. This port only expires already-selected rows by server time.
//! Account deletion stays on the owner-scoped deletion port; this port never looks up
//! by `ProductUserId`.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Bounded, identifier-free result of one retention delete batch.
///
/// Callers may observe `deleted_count` only. Digests, subjects, product-user IDs,
/// and other identifiers are never part of this surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionBatchOutcome {
    deleted_count: u64,
}

impl RetentionBatchOutcome {
    #[must_use]
    pub const fn new(deleted_count: u64) -> Self {
        Self { deleted_count }
    }

    #[must_use]
    pub const fn deleted_count(self) -> u64 {
        self.deleted_count
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.deleted_count == 0
    }
}

/// Fail-closed retention persistence outcomes. Credential-safe: no subject, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityRetentionRepositoryError {
    #[error("identity retention repository is unavailable")]
    Unavailable,
    #[error("stored identity retention state is invalid")]
    CorruptStoredState,
    #[error("identity retention batch limit is invalid")]
    InvalidBatchLimit,
}

/// Time-based identity cleanup persistence.
///
/// Implementations MUST:
/// - expire deleted-identity tombstones by `blocked_until` (never `created_at` alone);
/// - expire identity audit facts by `occurred_at`;
/// - delete only a caller-supplied bounded batch;
/// - return counts, never identifiers, digests, subjects, or bindings;
/// - never use `ProductUserId`, issuer, subject, or binding as lookup authority.
#[async_trait]
pub trait IdentityRetentionRepository: Send + Sync {
    /// Delete tombstones whose non-rebinding window has expired at `now`.
    ///
    /// Eligibility is `blocked_until <= now` (active strictly before the boundary).
    async fn delete_expired_tombstones(
        &self,
        now: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>;

    /// Delete audit facts whose `occurred_at` is at or before `occurred_at_cutoff`.
    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, IdentityRetentionRepositoryError>;
}
