//! Events of the `learning` outbox consumed by `knowledge` for sense reference counts
//! (research R8, FR-021).
//!
//! An event is appended to `learning.learning_outbox` in the transaction that changes
//! the unit, so the event exists exactly when the change commits. The payload is
//! `{unit_id, sense_ids}` and carries no user id.

use shared_kernel::ServerInstant;

use crate::domain::learning_unit::{DeletedUnit, LearningUnit, LearningUnitId, SenseId};

/// Event type of a created unit.
pub const LEARNING_UNIT_CREATED_V1: &str = "LearningUnitCreatedV1";

/// Version of [`LearningUnitCreatedV1`].
pub const LEARNING_UNIT_CREATED_VERSION: i32 = 1;

/// A unit was created with these selected senses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningUnitCreatedV1 {
    pub unit_id: LearningUnitId,
    /// Selected senses in language tag order.
    pub sense_ids: Vec<SenseId>,
    /// Server commit time of the creation.
    pub occurred_at: ServerInstant,
}

impl LearningUnitCreatedV1 {
    /// Event of a newly created unit.
    #[must_use]
    pub fn of(unit: &LearningUnit) -> Self {
        Self {
            unit_id: unit.id(),
            sense_ids: unit.selections().values().copied().collect(),
            occurred_at: unit.created_at(),
        }
    }
}

/// Event type of a deleted unit.
pub const LEARNING_UNIT_DELETED_V1: &str = "LearningUnitDeletedV1";

/// Version of [`LearningUnitDeletedV1`].
pub const LEARNING_UNIT_DELETED_VERSION: i32 = 1;

/// A unit that referenced these senses was deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningUnitDeletedV1 {
    pub unit_id: LearningUnitId,
    /// Senses the unit referenced, in language tag order.
    pub sense_ids: Vec<SenseId>,
    /// Server commit time of the deletion.
    pub occurred_at: ServerInstant,
}

impl LearningUnitDeletedV1 {
    /// Event of a removed unit; the owner is left out.
    #[must_use]
    pub fn of(unit: &DeletedUnit) -> Self {
        Self {
            unit_id: unit.unit_id,
            sense_ids: unit.sense_ids.clone(),
            occurred_at: unit.at,
        }
    }
}
