//! Time-based onboarding retention persistence boundary (CL-001, ADR-0002).
//!
//! Cleanup *rules* (which horizon applies, when a batch is scheduled, FK-safe
//! call order) remain in the application service. This port only expires
//! already-selected rows by server time. Account deletion stays on the
//! owner-scoped deletion port; this port never looks up by `ProductUserId` and
//! never returns `AccountBindingId`.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use thiserror::Error;

/// Bounded, identifier-free result of one retention delete batch.
///
/// Callers may observe `deleted_count` only. Session, document, event, assignment,
/// product-user, binding, digest, and other identifiers are never part of this
/// surface.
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
pub enum OnboardingRetentionRepositoryError {
    #[error("onboarding retention repository is unavailable")]
    Unavailable,
    #[error("stored onboarding retention state is invalid")]
    CorruptStoredState,
    #[error("onboarding retention batch limit is invalid")]
    InvalidBatchLimit,
}

/// Time-based onboarding cleanup persistence.
///
/// Implementations MUST:
/// - expire 90-day analytics/dedup rows by caller-supplied server cutoffs;
/// - expire analysis snapshots by `expires_at`;
/// - expire onboarding audit facts by `occurred_at`;
/// - delete copied resolution `account_binding_id` only by deleting the resolution row;
/// - delete only a caller-supplied bounded batch;
/// - return counts, never identifiers, bindings, digests, or payloads;
/// - never use `ProductUserId` or binding as lookup authority;
/// - never delete feature or experiment configuration.
#[async_trait]
pub trait OnboardingRetentionRepository: Send + Sync {
    /// Delete counted exposures whose `received_at` is at or before `received_at_cutoff`.
    async fn delete_expired_counted_exposures(
        &self,
        received_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete product facts whose `received_at` is at or before `received_at_cutoff`.
    async fn delete_expired_product_facts(
        &self,
        received_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete event ingestions whose `created_at` is at or before `created_at_cutoff`.
    async fn delete_expired_event_ingestions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete completion projections whose `accepted_at` is at or before `accepted_at_cutoff`.
    async fn delete_expired_completion_projections(
        &self,
        accepted_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete screen-document metadata whose `created_at` is at or before `created_at_cutoff`.
    ///
    /// Issued 24-hour cache `expires_at` is not the retention predicate. Copied
    /// `account_binding_id` disappears with the row. Rows still referenced by event
    /// ingestions are not selected.
    async fn delete_expired_screen_document_resolutions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete assignments whose `assigned_at` is at or before `assigned_at_cutoff`.
    ///
    /// Rows still referenced by resolutions, events, or counted exposures are not selected.
    async fn delete_expired_assignments(
        &self,
        assigned_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete sessions whose `created_at` is at or before `created_at_cutoff`.
    ///
    /// Rows still referenced by resolutions, events, facts, exposures, or completions
    /// are not selected.
    async fn delete_expired_sessions(
        &self,
        created_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete analysis snapshots whose `expires_at` is at or before `now`.
    async fn delete_expired_analysis_snapshots(
        &self,
        now: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;

    /// Delete audit facts whose `occurred_at` is at or before `occurred_at_cutoff`.
    async fn delete_expired_audit_records(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, OnboardingRetentionRepositoryError>;
}
