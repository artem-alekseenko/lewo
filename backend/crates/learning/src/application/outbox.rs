//! Events of the `learning` outbox consumed by `knowledge` for sense reference counts
//! (research R8, FR-021).
//!
//! An event is appended to `learning.learning_outbox` in the transaction that changes
//! the unit, so the event exists exactly when the change commits. The payload is
//! `{unit_id, sense_ids}`, for a confirmed sense `{unit_id, sense_id}`, and carries no
//! user id.

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use super::ports::PortUnavailable;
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

/// Event type of a sense confirmed for an existing unit (032 FR-001).
pub const LEARNING_UNIT_SENSE_CONFIRMED_V1: &str = "LearningUnitSenseConfirmedV1";

/// Version of [`LearningUnitSenseConfirmedV1`].
pub const LEARNING_UNIT_SENSE_CONFIRMED_VERSION: i32 = 1;

/// A sense was confirmed for a unit after its creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningUnitSenseConfirmedV1 {
    pub unit_id: LearningUnitId,
    /// The confirmed sense only.
    pub sense_id: SenseId,
    /// Server commit time of the confirmation.
    pub occurred_at: ServerInstant,
}

/// Identity of one stored outbox event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutboxEventId([u8; 16]);

impl OutboxEventId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// An event read back from the outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LearningUnitEvent {
    Created(LearningUnitCreatedV1),
    SenseConfirmed(LearningUnitSenseConfirmedV1),
    Deleted(LearningUnitDeletedV1),
}

/// An event handed to one worker for delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedEvent {
    pub event_id: OutboxEventId,
    pub event: LearningUnitEvent,
    /// Delivery attempts including this one.
    pub attempt_count: i32,
}

/// Delivery side of the outbox. Events are delivered at least once, so the consumer
/// recognises a repeated [`OutboxEventId`].
#[async_trait]
pub trait LearningOutbox: Send + Sync {
    /// Takes the next available event, or `None`. The event becomes available again
    /// after a growing delay unless it is acknowledged; it is never given up, because a
    /// lost event would leave wrong reference counts. A deleted event waits until the
    /// created and confirmed events of its unit are acknowledged (032 FR-003).
    async fn claim(&self) -> Result<Option<ClaimedEvent>, PortUnavailable>;

    /// Marks a delivered event as processed; repeating it succeeds.
    async fn acknowledge(&self, id: OutboxEventId) -> Result<(), PortUnavailable>;

    /// Stores the closed code of a failed attempt.
    async fn record_failure(
        &self,
        id: OutboxEventId,
        error_code: &'static str,
    ) -> Result<(), PortUnavailable>;
}
