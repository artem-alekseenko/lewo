//! Use case `delete_entry`: remove a unit of its owner
//! (FR-006, FR-008, FR-009, FR-025; DM-009).
//!
//! One owner-scoped transaction:
//! 1. an operation record of the same identifier replays its success, or rejects a
//!    different payload as `operation_conflict` (FR-006);
//! 2. the owner's unit is removed and `LearningUnitDeletedV1` is appended to the outbox
//!    (research R8, FR-021);
//! 3. a unit the owner has already deleted succeeds without a second event; any other
//!    identifier, including another owner's unit, is `not_found`;
//! 4. the operation result and an audit record are written with the deletion.
//!
//! Only `learning` is changed, never a knowledge record. A rejection stores nothing.

use sha2::{Digest, Sha256};
use shared_kernel::ProductUserId;

use super::outbox::LearningUnitDeletedV1;
use super::ports::{PortUnavailable, UnitStore};
use crate::domain::learning_unit::{DeletedUnit, LearningUnitId};
use crate::domain::operation::{
    OperationId, OperationKind, PayloadDigest, Retry, VocabularyOperation,
};

/// A delete request of an authenticated owner (contract `deleteVocabularyEntry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteEntryCommand {
    pub owner: ProductUserId,
    pub operation_id: OperationId,
    pub unit_id: LearningUnitId,
}

/// Why a deletion is rejected; each maps to one contract error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteEntryError {
    /// `not_found`: this owner never had such a unit (FR-009).
    NotFound,
    /// `operation_conflict` (FM-004).
    OperationConflict,
    /// `temporarily_unavailable`.
    Unavailable,
}

impl DeleteEntryError {
    /// Contract error code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::OperationConflict => "operation_conflict",
            Self::Unavailable => "temporarily_unavailable",
        }
    }
}

impl std::fmt::Display for DeleteEntryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for DeleteEntryError {}

impl From<PortUnavailable> for DeleteEntryError {
    fn from(_: PortUnavailable) -> Self {
        Self::Unavailable
    }
}

/// Deletes the unit, or succeeds again for a repeat or an already deleted unit.
pub async fn delete_entry(
    store: &dyn UnitStore,
    command: &DeleteEntryCommand,
) -> Result<(), DeleteEntryError> {
    let digest = payload_digest(command);
    let mut session = store.begin(command.owner).await?;
    if let Some(operation) = session.operation(command.operation_id).await? {
        match operation.retry(OperationKind::Delete, &digest, session.now()) {
            Retry::Replay(_) => return Ok(()),
            Retry::Conflict => return Err(DeleteEntryError::OperationConflict),
            Retry::Expired => session.delete_operation(command.operation_id).await?,
        }
    }
    if let Some(entry) = session.unit(command.unit_id).await? {
        session.delete_unit(command.unit_id).await?;
        // Built from the stored record: a deletion needs no `LanguageSet` version.
        let deleted = DeletedUnit {
            unit_id: entry.unit_id,
            owner: command.owner,
            sense_ids: entry.selections.into_values().collect(),
            at: session.now(),
        };
        session
            .insert_deleted_event(&LearningUnitDeletedV1::of(&deleted))
            .await?;
    } else if !session.was_deleted(command.unit_id).await? {
        return Err(DeleteEntryError::NotFound);
    }
    let operation = VocabularyOperation::record(
        command.owner,
        command.operation_id,
        OperationKind::Delete,
        digest,
        None,
        session.now(),
    );
    session.insert_operation(&operation).await?;
    session
        .insert_audit(OperationKind::Delete, command.operation_id, command.unit_id)
        .await?;
    session.commit().await?;
    Ok(())
}

/// SHA-256 over the canonical delete payload.
fn payload_digest(command: &DeleteEntryCommand) -> PayloadDigest {
    let mut hasher = Sha256::new();
    hasher.update(b"learning-delete-payload/1\n");
    hasher.update(command.unit_id.as_bytes());
    PayloadDigest(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::ports::EntryRecord;
    use crate::application::save_entry::tests::{FakeStore, tag, version};
    use crate::domain::learning_unit::{ConceptId, LanguageSetId, SenseId};

    /// A store with units `[5]` and `[6]`, each selecting senses `[1]` and `[2]`.
    fn store() -> FakeStore {
        let store = FakeStore::default();
        let units = [5, 6].map(|id| EntryRecord {
            unit_id: LearningUnitId::from_bytes([id; 16]),
            concept_id: ConceptId::from_bytes([id; 16]),
            language_set_id: LanguageSetId::from_bytes([9; 16]),
            language_set_version: version(2),
            typed_language: tag("en"),
            selections: BTreeMap::from([
                (tag("en"), SenseId::from_bytes([1; 16])),
                (tag("ru"), SenseId::from_bytes([2; 16])),
            ]),
            created_at: ServerInstant::from_unix_micros(10),
        });
        store.0.lock().expect("lock").units.extend(units);
        store
    }

    fn command(operation: u8, unit: u8) -> DeleteEntryCommand {
        DeleteEntryCommand {
            owner: ProductUserId::from_bytes([7; 16]),
            operation_id: OperationId::from_bytes([operation; 16]),
            unit_id: LearningUnitId::from_bytes([unit; 16]),
        }
    }

    /// Units, operation records, audit records and deleted events.
    fn stored(store: &FakeStore) -> (usize, usize, usize, usize) {
        let state = store.0.lock().expect("lock");
        (
            state.units.len(),
            state.operations.len(),
            state.audits,
            state.deleted_events.len(),
        )
    }

    #[tokio::test]
    async fn delete_removes_the_unit_once_and_repeats_succeed() {
        let store = store();
        assert_eq!(delete_entry(&store, &command(1, 5)).await, Ok(()));
        assert_eq!(stored(&store), (1, 1, 1, 1));
        assert_eq!(
            store.0.lock().expect("lock").deleted_events,
            [LearningUnitDeletedV1 {
                unit_id: LearningUnitId::from_bytes([5; 16]),
                sense_ids: vec![SenseId::from_bytes([1; 16]), SenseId::from_bytes([2; 16])],
                occurred_at: ServerInstant::from_unix_micros(1_000),
            }]
        );
        // A retry changes nothing; a new operation on the deleted unit emits no event.
        assert_eq!(delete_entry(&store, &command(1, 5)).await, Ok(()));
        assert_eq!(stored(&store), (1, 1, 1, 1));
        assert_eq!(delete_entry(&store, &command(2, 5)).await, Ok(()));
        assert_eq!(stored(&store), (1, 2, 2, 1));
    }

    #[tokio::test]
    async fn rejections_store_nothing() {
        let store = store();
        assert_eq!(
            delete_entry(&store, &command(1, 8)).await,
            Err(DeleteEntryError::NotFound)
        );
        assert_eq!(stored(&store), (2, 0, 0, 0));
        assert_eq!(delete_entry(&store, &command(1, 5)).await, Ok(()));
        assert_eq!(
            delete_entry(&store, &command(1, 6)).await,
            Err(DeleteEntryError::OperationConflict)
        );
        assert_eq!(stored(&store), (1, 1, 1, 1));
    }
}
