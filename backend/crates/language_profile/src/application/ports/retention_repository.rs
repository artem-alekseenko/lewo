//! Time-based language-profile retention persistence boundary (CL-001, ADR-0002, ADR-0007).
//!
//! Cleanup *rules* (which horizon applies, when a batch is scheduled) remain in the
//! application service. This port only expires already-selected rows by server time.
//! Account deletion stays on the owner-scoped deletion port; this port never looks up
//! by `ProductUserId` and never returns `AccountBindingId`.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Bounded, identifier-free result of one retention batch.
///
/// Callers may observe `deleted_count` only. Operation IDs, product-user IDs, bindings,
/// digests, and other identifiers are never part of this surface.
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

/// Fail-closed retention persistence outcomes. Credential-safe: no binding, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LanguageProfileRetentionRepositoryError {
    #[error("language profile retention repository is unavailable")]
    Unavailable,
    #[error("stored language profile retention state is invalid")]
    CorruptStoredState,
    #[error("language profile retention batch limit is invalid")]
    InvalidBatchLimit,
}

/// Time-based language-profile cleanup persistence.
///
/// Implementations MUST:
/// - compact eligible full operations to binding-free non-reuse tombstones;
/// - refuse compaction while the immutable operation expiry has not passed;
/// - drop copied `account_binding_id` with the full row (tombstones have no binding);
/// - expire profile audit facts by `occurred_at`;
/// - delete only a caller-supplied bounded batch;
/// - return counts, never identifiers, bindings, digests, or payloads;
/// - never use `ProductUserId` or binding as lookup authority;
/// - never delete `operation_nonreuse_tombstones` (FR-OFF-011 while the account is active).
#[async_trait]
pub trait LanguageProfileRetentionRepository: Send + Sync {
    /// Compact expired full operations whose authorization is at or before `eligible_before`.
    ///
    /// Active operations (`expires_at` strictly after `now`) MUST NOT compact. Eligibility
    /// is `expires_at <= now` and `authorized_at <= eligible_before`.
    async fn compact_expired_full_operations(
        &self,
        now: ServerInstant,
        eligible_before: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>;

    /// Delete audit facts whose `occurred_at` is at or before `occurred_at_cutoff`.
    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, LanguageProfileRetentionRepositoryError>;
}
