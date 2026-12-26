//! Consumption of `learning` unit events into sense references (research R8, ADR 0003
//! section 8, FR-021).
//!
//! `knowledge` cannot read `learning` tables (ADR 0002). It learns which senses are in
//! use from the events of the `learning` outbox and keeps one reference per sense and
//! unit. A unit identifier is opaque and never leads to a user.

use async_trait::async_trait;

use super::ports::store::KnowledgeStoreError;
use crate::domain::sense::SenseId;

/// Identity of one inbound event; a redelivery carries the same identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InboundEventId(pub [u8; 16]);

/// Opaque identity of a `LearningUnit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReferencingUnitId(pub [u8; 16]);

/// What happened to the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitChange {
    /// The unit was created with these selected senses.
    Created { sense_ids: Vec<SenseId> },
    /// A sense was confirmed for the unit after its creation (032 FR-002). The unit
    /// gains a reference to it; a reference it already holds stays one.
    Confirmed { sense_id: SenseId },
    /// The unit was deleted, which releases every reference it holds.
    Deleted,
}

/// One unit event delivered from the `learning` outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitEvent {
    pub event_id: InboundEventId,
    pub unit_id: ReferencingUnitId,
    pub change: UnitChange,
}

/// Outcome of a successful delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitEventDelivery {
    Applied,
    /// The event was consumed before; nothing changed.
    AlreadyProcessed,
}

/// Applies unit events to the stored sense references.
#[async_trait]
pub trait SenseReferenceStore: Send + Sync {
    /// Records the event identity and changes the references of its unit in one
    /// transaction. Repeating an event, or a change the unit already has, changes no
    /// reference. The senses may be unknown: `learning` tolerates a removed sense.
    async fn apply(&self, event: &UnitEvent) -> Result<UnitEventDelivery, KnowledgeStoreError>;
}
