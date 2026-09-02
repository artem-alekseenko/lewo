//! Application-port adapter for operation compaction.
//!
//! SQLx and the full-row digest stay below this boundary. The adapter copies only owner
//! and original expiry into the tombstone contribution and never restores binding.

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use crate::application::compact_operations::{
    CompactOperationCommand, OperationCompactionRepository, OperationCompactionRepositoryError,
    OperationTombstoneContribution, PersistedOperationCompaction,
};

use super::operation_repository::{
    OperationCompactionOutcome, OperationRepositoryError, SqlxOperationRepository,
};

#[async_trait]
impl OperationCompactionRepository for SqlxOperationRepository {
    async fn compact_to_tombstone(
        &self,
        command: CompactOperationCommand,
        eligible_before: ServerInstant,
    ) -> Result<PersistedOperationCompaction, OperationCompactionRepositoryError> {
        let operation_id = command.operation_id().as_bytes();
        self.compact_in_owned_transaction(command.product_user_id(), &operation_id, eligible_before)
            .await
            .map(|outcome| map_outcome(command, outcome))
            .map_err(map_repository_error)
    }
}

fn map_outcome(
    command: CompactOperationCommand,
    outcome: OperationCompactionOutcome,
) -> PersistedOperationCompaction {
    match outcome {
        OperationCompactionOutcome::Compacted { expired_at } => {
            PersistedOperationCompaction::Compacted(contribution(command, expired_at))
        }
        OperationCompactionOutcome::AlreadyCompacted { expired_at } => {
            PersistedOperationCompaction::AlreadyCompacted(contribution(command, expired_at))
        }
        OperationCompactionOutcome::NotYetEligible => PersistedOperationCompaction::NotYetEligible,
    }
}

fn contribution(
    command: CompactOperationCommand,
    expired_at: ServerInstant,
) -> OperationTombstoneContribution {
    OperationTombstoneContribution::new(
        command.product_user_id(),
        command.operation_id(),
        expired_at,
    )
}

fn map_repository_error(error: OperationRepositoryError) -> OperationCompactionRepositoryError {
    match error {
        OperationRepositoryError::Unavailable | OperationRepositoryError::DigestUnavailable => {
            OperationCompactionRepositoryError::Unavailable
        }
        OperationRepositoryError::NotFound => OperationCompactionRepositoryError::NotFound,
        OperationRepositoryError::Conflict | OperationRepositoryError::InvalidInput => {
            OperationCompactionRepositoryError::Conflict
        }
        OperationRepositoryError::CorruptStoredState => {
            OperationCompactionRepositoryError::CorruptStoredState
        }
    }
}
