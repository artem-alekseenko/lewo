//! Ports of the `learning` application layer (FR-021, ADR 0002).
//!
//! `learning` reads the `LanguageSet` only through [`LanguageSetPort`] and
//! [`UnitLanguageSetPort`] and checks knowledge records only through
//! [`KnowledgeSelectionPort`]; composition adapts the `language_profile` and
//! `knowledge` public interfaces to them. [`UnitStore`] is the repository of schema
//! `learning`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};

use super::outbox::{LearningUnitCreatedV1, LearningUnitDeletedV1, LearningUnitSenseConfirmedV1};
use crate::domain::learning_unit::{
    ConceptId, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag, LearningUnit,
    LearningUnitId, SenseId,
};
use crate::domain::operation::{OperationId, OperationKind, VocabularyOperation};

/// A port or the store failed; details stay inside the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortUnavailable;

impl std::fmt::Display for PortUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("dependency is unavailable")
    }
}

impl std::error::Error for PortUnavailable {}

/// Current `LanguageSet` of an owner, read through the `language_profile` interface.
#[async_trait]
pub trait LanguageSetPort: Send + Sync {
    /// `None` when the owner has no completed `LanguageSet` (onboarding incomplete).
    async fn current_language_set(
        &self,
        owner: ProductUserId,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable>;
}

/// Accepted `LanguageSet` versions of an owner, read through the `language_profile`
/// interface. A unit keeps its creation-time version (DM-004), which may no longer be
/// the current one.
#[async_trait]
pub trait UnitLanguageSetPort: Send + Sync {
    /// `None` when the owner has no such accepted version.
    async fn language_set_version(
        &self,
        owner: ProductUserId,
        id: LanguageSetId,
        version: LanguageSetVersion,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable>;
}

/// A served `Sense` confirmed by the `knowledge` interface, with its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedSense {
    pub sense_id: SenseId,
    /// Catalogue language tag of the sense as stored by `knowledge`.
    pub language: String,
}

/// Answer of `knowledge` `resolve_selection` (FR-004, FM-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionVerdict {
    /// Every sense is served and belongs to the concept, in the order asked.
    Served(Vec<ServedSense>),
    /// A sense is unknown, withdrawn or of another concept.
    KnowledgeChanged,
}

/// Selection check through the `knowledge` public interface (FR-004).
#[async_trait]
pub trait KnowledgeSelectionPort: Send + Sync {
    async fn resolve_selection(
        &self,
        concept_id: ConceptId,
        sense_ids: &[SenseId],
    ) -> Result<SelectionVerdict, PortUnavailable>;
}

/// A stored unit as returned by save, replayed from an operation record or read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRecord {
    pub unit_id: LearningUnitId,
    pub concept_id: ConceptId,
    pub language_set_id: LanguageSetId,
    pub language_set_version: LanguageSetVersion,
    pub typed_language: LanguageTag,
    /// Selected `Sense` per language, in tag order.
    pub selections: BTreeMap<LanguageTag, SenseId>,
    /// Server creation time.
    pub created_at: ServerInstant,
}

impl EntryRecord {
    /// Record of a domain unit.
    #[must_use]
    pub fn of(unit: &LearningUnit) -> Self {
        Self {
            unit_id: unit.id(),
            concept_id: unit.concept_id(),
            language_set_id: unit.language_set().id(),
            language_set_version: unit.language_set().version(),
            typed_language: unit.typed_language().clone(),
            selections: unit.selections().clone(),
            created_at: unit.created_at(),
        }
    }
}

/// Result of `save` or `confirm`: the unit and whether this operation created it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedEntry {
    pub entry: EntryRecord,
    /// `false` when an existing unit of the same `Concept` was returned, and always
    /// for `confirm`.
    pub created: bool,
}

/// Place of a unit in the owner's list, which is ordered by creation time and then id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryPosition {
    pub created_at: ServerInstant,
    pub unit_id: LearningUnitId,
}

/// Opens owner-scoped write sessions on schema `learning`.
#[async_trait]
pub trait UnitStore: Send + Sync {
    /// Begins one transaction that serializes the owner's mutations.
    async fn begin(&self, owner: ProductUserId) -> Result<Box<dyn UnitSession>, PortUnavailable>;
}

/// One owner-scoped transaction. Dropping it without `commit` stores nothing.
#[async_trait]
pub trait UnitSession: Send {
    /// Server commit time of this transaction (DM-009).
    fn now(&self) -> ServerInstant;

    /// A new server-issued UUIDv7 unit identity.
    async fn new_unit_id(&mut self) -> Result<LearningUnitId, PortUnavailable>;

    /// The owner's operation record of `id`, expired or not. The result is `None` for
    /// a kind other than `save` or `confirm`.
    async fn operation(
        &mut self,
        id: OperationId,
    ) -> Result<Option<VocabularyOperation<Option<SavedEntry>>>, PortUnavailable>;

    /// Removes an expired operation record so its identifier can be reused.
    async fn delete_operation(&mut self, id: OperationId) -> Result<(), PortUnavailable>;

    /// The owner's unit of `concept_id`, if any.
    async fn unit_by_concept(
        &mut self,
        concept_id: ConceptId,
    ) -> Result<Option<EntryRecord>, PortUnavailable>;

    /// The owner's unit `id`; `None` also for another owner's unit (FR-009).
    async fn unit(&mut self, id: LearningUnitId) -> Result<Option<EntryRecord>, PortUnavailable>;

    /// At most `limit` units of the owner, newest first, that follow `after` in the
    /// list (FR-007).
    async fn units_after(
        &mut self,
        after: Option<EntryPosition>,
        limit: u32,
    ) -> Result<Vec<EntryRecord>, PortUnavailable>;

    /// Number of the owner's units (FR-010).
    async fn unit_count(&mut self) -> Result<u64, PortUnavailable>;

    /// Inserts the unit and its selections.
    async fn insert_unit(&mut self, unit: &LearningUnit) -> Result<(), PortUnavailable>;

    /// Adds the selected `Sense` of one language to the unit.
    async fn insert_selection(
        &mut self,
        unit_id: LearningUnitId,
        language: &LanguageTag,
        sense_id: SenseId,
    ) -> Result<(), PortUnavailable>;

    /// Removes the owner's unit `id` with its selections (FR-008).
    async fn delete_unit(&mut self, id: LearningUnitId) -> Result<(), PortUnavailable>;

    /// Whether the owner has deleted unit `id` before, by its audit record.
    async fn was_deleted(&mut self, id: LearningUnitId) -> Result<bool, PortUnavailable>;

    /// Inserts the operation record with its result (FR-006). The result is `None` for
    /// `delete`.
    async fn insert_operation(
        &mut self,
        operation: &VocabularyOperation<Option<SavedEntry>>,
    ) -> Result<(), PortUnavailable>;

    /// Appends an audit record without typed forms (FR-025).
    async fn insert_audit(
        &mut self,
        kind: OperationKind,
        operation_id: OperationId,
        unit_id: LearningUnitId,
    ) -> Result<(), PortUnavailable>;

    /// Appends a `LearningUnitCreatedV1` event to the outbox (research R8, FR-021).
    async fn insert_created_event(
        &mut self,
        event: &LearningUnitCreatedV1,
    ) -> Result<(), PortUnavailable>;

    /// Appends a `LearningUnitSenseConfirmedV1` event to the outbox (032 FR-001).
    async fn insert_sense_confirmed_event(
        &mut self,
        event: &LearningUnitSenseConfirmedV1,
    ) -> Result<(), PortUnavailable>;

    /// Appends a `LearningUnitDeletedV1` event to the outbox (research R8, FR-021).
    async fn insert_deleted_event(
        &mut self,
        event: &LearningUnitDeletedV1,
    ) -> Result<(), PortUnavailable>;

    async fn commit(self: Box<Self>) -> Result<(), PortUnavailable>;
}
