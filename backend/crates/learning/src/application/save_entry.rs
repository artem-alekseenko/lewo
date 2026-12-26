//! Use case `save_entry`: create a `LearningUnit` from a looked-up meaning
//! (FR-004, FR-005, FR-006, FR-010, FR-025; FM-002..FM-004, FM-006).
//!
//! One owner-scoped transaction:
//! 1. an operation record of the same identifier replays its original result, or
//!    rejects a different payload as `operation_conflict` (FR-006);
//! 2. the `LanguageSet` version is read through the `language_profile` port and must
//!    equal the one the client looked up with (`language_set_changed`);
//! 3. at least one language other than the typed one is selected (`no_translations`);
//! 4. the selection is checked through the `knowledge` port (`knowledge_changed`);
//! 5. a unit of the same `Concept` is returned as is; otherwise the 10,000 limit is
//!    enforced and the unit is created;
//! 6. the operation result and an audit record are written with the unit, and a
//!    created unit appends `LearningUnitCreatedV1` to the outbox (research R8, FR-021).
//!
//! A rejection stores nothing.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use shared_kernel::ProductUserId;

use super::outbox::LearningUnitCreatedV1;
use super::ports::{
    EntryRecord, KnowledgeSelectionPort, LanguageSetPort, PortUnavailable, SavedEntry,
    SelectionVerdict, UnitSession, UnitStore,
};
use crate::domain::learning_unit::{
    ConceptId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag, LearningUnit,
    LearningUnitError, SenseId, SenseSelection,
};
use crate::domain::operation::{
    OperationId, OperationKind, PayloadDigest, Retry, VocabularyOperation,
};

/// At most 10,000 units per owner (FR-010).
pub const MAX_UNITS_PER_OWNER: u64 = 10_000;

/// A save request of an authenticated owner (contract `CreateVocabularyEntryRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveEntryCommand {
    pub owner: ProductUserId,
    pub operation_id: OperationId,
    /// `LanguageSet` version the client looked up with.
    pub language_set_version: LanguageSetVersion,
    pub typed_language: LanguageTag,
    pub concept_id: ConceptId,
    /// At most one selected `Sense` per language.
    pub selections: BTreeMap<LanguageTag, SenseId>,
}

/// Why a save is rejected; each maps to one contract error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveEntryError {
    /// `onboarding_incomplete`: the owner has no completed `LanguageSet`.
    OnboardingIncomplete,
    /// `operation_conflict` (FM-004).
    OperationConflict,
    /// `language_set_changed` (FM-002).
    LanguageSetChanged,
    /// `language_not_in_set`: the typed or a selected language is not in the set.
    LanguageNotInSet,
    /// `no_translations` (FR-005).
    NoTranslations,
    /// `knowledge_changed` (FM-003).
    KnowledgeChanged,
    /// `vocabulary_limit_reached` (FR-010, FM-006).
    VocabularyLimitReached,
    /// `temporarily_unavailable`.
    Unavailable,
}

impl SaveEntryError {
    /// Contract error code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::OnboardingIncomplete => "onboarding_incomplete",
            Self::OperationConflict => "operation_conflict",
            Self::LanguageSetChanged => "language_set_changed",
            Self::LanguageNotInSet => "language_not_in_set",
            Self::NoTranslations => "no_translations",
            Self::KnowledgeChanged => "knowledge_changed",
            Self::VocabularyLimitReached => "vocabulary_limit_reached",
            Self::Unavailable => "temporarily_unavailable",
        }
    }
}

impl std::fmt::Display for SaveEntryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SaveEntryError {}

impl From<PortUnavailable> for SaveEntryError {
    fn from(_: PortUnavailable) -> Self {
        Self::Unavailable
    }
}

/// The `save_entry` use case over its ports.
pub struct SaveEntry<'a> {
    pub store: &'a dyn UnitStore,
    pub language_sets: &'a dyn LanguageSetPort,
    pub knowledge: &'a dyn KnowledgeSelectionPort,
}

impl SaveEntry<'_> {
    /// Saves the entry or replays the original result of its operation identifier.
    pub async fn execute(&self, command: &SaveEntryCommand) -> Result<SavedEntry, SaveEntryError> {
        let digest = payload_digest(command);
        let mut session = self.store.begin(command.owner).await?;
        if let Some(operation) = session.operation(command.operation_id).await? {
            match operation.retry(OperationKind::Save, &digest, session.now()) {
                Retry::Replay(Some(result)) => return Ok(result.clone()),
                Retry::Replay(None) => return Err(SaveEntryError::Unavailable),
                Retry::Conflict => return Err(SaveEntryError::OperationConflict),
                Retry::Expired => session.delete_operation(command.operation_id).await?,
            }
        }
        let set = self.current_set(command).await?;
        let selections = self.checked_selections(command).await?;
        let saved = match session.unit_by_concept(command.concept_id).await? {
            Some(entry) => SavedEntry {
                entry,
                created: false,
            },
            None => create(session.as_mut(), command, set, selections).await?,
        };
        let operation = VocabularyOperation::record(
            command.owner,
            command.operation_id,
            OperationKind::Save,
            digest,
            Some(saved.clone()),
            session.now(),
        );
        session.insert_operation(&operation).await?;
        session
            .insert_audit(
                OperationKind::Save,
                command.operation_id,
                saved.entry.unit_id,
            )
            .await?;
        session.commit().await?;
        Ok(saved)
    }

    /// The owner's current set; it must be the looked-up version and hold the languages.
    async fn current_set(
        &self,
        command: &SaveEntryCommand,
    ) -> Result<LanguageSetSnapshot, SaveEntryError> {
        let set = self
            .language_sets
            .current_language_set(command.owner)
            .await?
            .ok_or(SaveEntryError::OnboardingIncomplete)?;
        if set.version() != command.language_set_version {
            return Err(SaveEntryError::LanguageSetChanged);
        }
        let in_set = |language: &LanguageTag| set.languages().any(|l| l == language);
        if !in_set(&command.typed_language) || !command.selections.keys().all(in_set) {
            return Err(SaveEntryError::LanguageNotInSet);
        }
        if command
            .selections
            .keys()
            .all(|language| *language == command.typed_language)
        {
            return Err(SaveEntryError::NoTranslations);
        }
        Ok(set)
    }

    /// Senses confirmed by `knowledge` as served senses of the concept in the language
    /// they were selected for (FR-004).
    async fn checked_selections(
        &self,
        command: &SaveEntryCommand,
    ) -> Result<Vec<SenseSelection>, SaveEntryError> {
        let sense_ids: Vec<SenseId> = command.selections.values().copied().collect();
        let SelectionVerdict::Served(served) = self
            .knowledge
            .resolve_selection(command.concept_id, &sense_ids)
            .await?
        else {
            return Err(SaveEntryError::KnowledgeChanged);
        };
        if served.len() != command.selections.len() {
            return Err(SaveEntryError::KnowledgeChanged);
        }
        command
            .selections
            .iter()
            .zip(served)
            .map(|((language, sense_id), served)| {
                if served.sense_id != *sense_id || served.language != language.as_str() {
                    return Err(SaveEntryError::KnowledgeChanged);
                }
                Ok(SenseSelection {
                    language: language.clone(),
                    sense_id: *sense_id,
                    concept_id: command.concept_id,
                })
            })
            .collect()
    }
}

/// Creates the unit within the limit (FR-010) at server commit time.
async fn create(
    session: &mut dyn UnitSession,
    command: &SaveEntryCommand,
    set: LanguageSetSnapshot,
    selections: Vec<SenseSelection>,
) -> Result<SavedEntry, SaveEntryError> {
    if session.unit_count().await? >= MAX_UNITS_PER_OWNER {
        return Err(SaveEntryError::VocabularyLimitReached);
    }
    let unit_id = session.new_unit_id().await?;
    let unit = LearningUnit::save(
        unit_id,
        command.owner,
        command.concept_id,
        set,
        command.typed_language.clone(),
        selections,
        session.now(),
    )
    .map_err(domain_error)?;
    session.insert_unit(&unit).await?;
    session
        .insert_created_event(&LearningUnitCreatedV1::of(&unit))
        .await?;
    Ok(SavedEntry {
        entry: EntryRecord::of(&unit),
        created: true,
    })
}

fn domain_error(error: LearningUnitError) -> SaveEntryError {
    match error {
        LearningUnitError::ConceptMismatch | LearningUnitError::LanguageAlreadySelected => {
            SaveEntryError::KnowledgeChanged
        }
        LearningUnitError::InvalidLanguageTag
        | LearningUnitError::InvalidLanguageSetVersion
        | LearningUnitError::InvalidLanguageSetLanguages
        | LearningUnitError::TypedLanguageOutsideSet
        | LearningUnitError::LanguageOutsideSet => SaveEntryError::LanguageNotInSet,
    }
}

/// SHA-256 over the canonical save payload. Tags hold no `\n`; ids are 16 bytes.
#[must_use]
pub fn payload_digest(command: &SaveEntryCommand) -> PayloadDigest {
    let mut hasher = Sha256::new();
    hasher.update(b"learning-save-payload/1\n");
    hasher.update(command.language_set_version.get().to_be_bytes());
    hasher.update(command.typed_language.as_str().as_bytes());
    hasher.update(b"\n");
    hasher.update(command.concept_id.as_bytes());
    for (language, sense_id) in &command.selections {
        hasher.update(language.as_str().as_bytes());
        hasher.update(b"\n");
        hasher.update(sense_id.as_bytes());
    }
    PayloadDigest(hasher.finalize().into())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::outbox::{LearningUnitDeletedV1, LearningUnitSenseConfirmedV1};
    use crate::application::ports::{EntryPosition, ServedSense};
    use crate::domain::learning_unit::{LanguageSetId, LearningUnitId};

    #[derive(Debug, Clone, Default)]
    pub(crate) struct State {
        pub(crate) units: Vec<EntryRecord>,
        pub(crate) operations: Vec<VocabularyOperation<Option<SavedEntry>>>,
        pub(crate) audits: usize,
        /// Units with an audit record of kind `delete`.
        audited_deletes: Vec<LearningUnitId>,
        pub(crate) deleted_events: Vec<LearningUnitDeletedV1>,
        pub(crate) confirmed_events: Vec<LearningUnitSenseConfirmedV1>,
        events: Vec<LearningUnitCreatedV1>,
        extra_units: u64,
        next_id: u8,
    }

    #[derive(Default)]
    pub(crate) struct FakeStore(pub(crate) Arc<Mutex<State>>);

    /// Works on a copy; `commit` publishes it, so a rejection stores nothing.
    struct FakeSession {
        shared: Arc<Mutex<State>>,
        state: State,
    }

    #[async_trait]
    impl UnitStore for FakeStore {
        async fn begin(&self, _: ProductUserId) -> Result<Box<dyn UnitSession>, PortUnavailable> {
            let state = self.0.lock().expect("lock").clone();
            Ok(Box::new(FakeSession {
                shared: Arc::clone(&self.0),
                state,
            }))
        }
    }

    #[async_trait]
    impl UnitSession for FakeSession {
        fn now(&self) -> ServerInstant {
            ServerInstant::from_unix_micros(1_000)
        }
        async fn new_unit_id(&mut self) -> Result<LearningUnitId, PortUnavailable> {
            self.state.next_id += 1;
            Ok(LearningUnitId::from_bytes([self.state.next_id; 16]))
        }
        async fn operation(
            &mut self,
            id: OperationId,
        ) -> Result<Option<VocabularyOperation<Option<SavedEntry>>>, PortUnavailable> {
            Ok(self.state.operations.iter().find(|o| o.id() == id).cloned())
        }
        async fn delete_operation(&mut self, id: OperationId) -> Result<(), PortUnavailable> {
            self.state.operations.retain(|o| o.id() != id);
            Ok(())
        }
        async fn unit_by_concept(
            &mut self,
            concept_id: ConceptId,
        ) -> Result<Option<EntryRecord>, PortUnavailable> {
            Ok(self
                .state
                .units
                .iter()
                .find(|u| u.concept_id == concept_id)
                .cloned())
        }
        async fn unit(
            &mut self,
            id: LearningUnitId,
        ) -> Result<Option<EntryRecord>, PortUnavailable> {
            Ok(self.state.units.iter().find(|u| u.unit_id == id).cloned())
        }
        async fn units_after(
            &mut self,
            after: Option<EntryPosition>,
            limit: u32,
        ) -> Result<Vec<EntryRecord>, PortUnavailable> {
            let key = |at: ServerInstant, id: LearningUnitId| (at.as_unix_micros(), id);
            let mut units = self.state.units.clone();
            units.retain(|u| {
                after.is_none_or(|a| key(u.created_at, u.unit_id) < key(a.created_at, a.unit_id))
            });
            units.sort_by_key(|u| std::cmp::Reverse(key(u.created_at, u.unit_id)));
            units.truncate(limit as usize);
            Ok(units)
        }
        async fn unit_count(&mut self) -> Result<u64, PortUnavailable> {
            Ok(self.state.units.len() as u64 + self.state.extra_units)
        }
        async fn insert_unit(&mut self, unit: &LearningUnit) -> Result<(), PortUnavailable> {
            self.state.units.push(EntryRecord::of(unit));
            Ok(())
        }
        async fn insert_selection(
            &mut self,
            unit_id: LearningUnitId,
            language: &LanguageTag,
            sense_id: SenseId,
        ) -> Result<(), PortUnavailable> {
            let mut units = self.state.units.iter_mut();
            let unit = units
                .find(|u| u.unit_id == unit_id)
                .ok_or(PortUnavailable)?;
            unit.selections.insert(language.clone(), sense_id);
            Ok(())
        }
        async fn delete_unit(&mut self, id: LearningUnitId) -> Result<(), PortUnavailable> {
            self.state.units.retain(|u| u.unit_id != id);
            Ok(())
        }
        async fn was_deleted(&mut self, id: LearningUnitId) -> Result<bool, PortUnavailable> {
            Ok(self.state.audited_deletes.contains(&id))
        }
        async fn insert_operation(
            &mut self,
            operation: &VocabularyOperation<Option<SavedEntry>>,
        ) -> Result<(), PortUnavailable> {
            self.state.operations.push(operation.clone());
            Ok(())
        }
        async fn insert_audit(
            &mut self,
            kind: OperationKind,
            _: OperationId,
            unit_id: LearningUnitId,
        ) -> Result<(), PortUnavailable> {
            self.state.audits += 1;
            if kind == OperationKind::Delete {
                self.state.audited_deletes.push(unit_id);
            }
            Ok(())
        }
        async fn insert_created_event(
            &mut self,
            event: &LearningUnitCreatedV1,
        ) -> Result<(), PortUnavailable> {
            self.state.events.push(event.clone());
            Ok(())
        }
        async fn insert_sense_confirmed_event(
            &mut self,
            event: &LearningUnitSenseConfirmedV1,
        ) -> Result<(), PortUnavailable> {
            self.state.confirmed_events.push(event.clone());
            Ok(())
        }
        async fn insert_deleted_event(
            &mut self,
            event: &LearningUnitDeletedV1,
        ) -> Result<(), PortUnavailable> {
            self.state.deleted_events.push(event.clone());
            Ok(())
        }
        async fn commit(self: Box<Self>) -> Result<(), PortUnavailable> {
            *self.shared.lock().expect("lock") = self.state;
            Ok(())
        }
    }

    /// Current set {en, ru, sr-Latn} at the given version.
    struct FakeSets(u64);

    #[async_trait]
    impl LanguageSetPort for FakeSets {
        async fn current_language_set(
            &self,
            _: ProductUserId,
        ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
            let set = LanguageSetSnapshot::new(
                LanguageSetId::from_bytes([9; 16]),
                version(self.0),
                vec![tag("en"), tag("ru"), tag("sr-Latn")],
            )
            .expect("set");
            Ok(Some(set))
        }
    }

    /// Serves senses `[1]` (en), `[2]` (ru) and `[3]` (sr-Latn); any other is changed.
    pub(crate) struct FakeKnowledge;

    #[async_trait]
    impl KnowledgeSelectionPort for FakeKnowledge {
        async fn resolve_selection(
            &self,
            _: ConceptId,
            sense_ids: &[SenseId],
        ) -> Result<SelectionVerdict, PortUnavailable> {
            let mut served = Vec::new();
            for sense_id in sense_ids {
                let language = match sense_id.as_bytes()[0] {
                    1 => "en",
                    2 => "ru",
                    3 => "sr-Latn",
                    _ => return Ok(SelectionVerdict::KnowledgeChanged),
                };
                served.push(ServedSense {
                    sense_id: *sense_id,
                    language: language.to_owned(),
                });
            }
            Ok(SelectionVerdict::Served(served))
        }
    }

    pub(crate) fn tag(value: &str) -> LanguageTag {
        LanguageTag::new(value).expect("tag")
    }

    pub(crate) fn version(value: u64) -> LanguageSetVersion {
        LanguageSetVersion::new(value).expect("version")
    }

    fn command(operation: u8, picks: &[(&str, u8)]) -> SaveEntryCommand {
        SaveEntryCommand {
            owner: ProductUserId::from_bytes([7; 16]),
            operation_id: OperationId::from_bytes([operation; 16]),
            language_set_version: version(2),
            typed_language: tag("en"),
            concept_id: ConceptId::from_bytes([8; 16]),
            selections: picks
                .iter()
                .map(|(language, sense)| (tag(language), SenseId::from_bytes([*sense; 16])))
                .collect(),
        }
    }

    async fn run(
        store: &FakeStore,
        set_version: u64,
        command: &SaveEntryCommand,
    ) -> Result<SavedEntry, SaveEntryError> {
        let use_case = SaveEntry {
            store,
            language_sets: &FakeSets(set_version),
            knowledge: &FakeKnowledge,
        };
        use_case.execute(command).await
    }

    fn stored(store: &FakeStore) -> (usize, usize, usize, usize) {
        let state = store.0.lock().expect("lock");
        (
            state.units.len(),
            state.operations.len(),
            state.audits,
            state.events.len(),
        )
    }

    #[tokio::test]
    async fn replay_returns_the_original_and_a_changed_payload_conflicts() {
        let store = FakeStore::default();
        let first = command(1, &[("en", 1), ("ru", 2)]);
        let saved = run(&store, 2, &first).await.expect("saved");
        assert!(saved.created);
        assert_eq!(run(&store, 2, &first).await, Ok(saved.clone()));
        let changed = command(1, &[("en", 1), ("sr-Latn", 3)]);
        assert_eq!(
            run(&store, 2, &changed).await,
            Err(SaveEntryError::OperationConflict)
        );
        assert_eq!(stored(&store), (1, 1, 1, 1));
        let events = store.0.lock().expect("lock").events.clone();
        assert_eq!(
            events,
            [LearningUnitCreatedV1 {
                unit_id: saved.entry.unit_id,
                sense_ids: vec![SenseId::from_bytes([1; 16]), SenseId::from_bytes([2; 16])],
                occurred_at: saved.entry.created_at,
            }]
        );
    }

    #[tokio::test]
    async fn duplicate_concept_returns_the_existing_unit() {
        let store = FakeStore::default();
        let first = run(&store, 2, &command(1, &[("en", 1), ("ru", 2)]))
            .await
            .expect("saved");
        let again = run(&store, 2, &command(2, &[("en", 1), ("sr-Latn", 3)]))
            .await
            .expect("saved");
        assert!(!again.created);
        assert_eq!(again.entry, first.entry);
        assert_eq!(stored(&store), (1, 2, 2, 1));
    }

    #[tokio::test]
    async fn rejections_store_nothing() {
        let store = FakeStore::default();
        let valid = [("en", 1), ("ru", 2)];
        let cases = [
            (3, command(1, &valid), SaveEntryError::LanguageSetChanged),
            (2, command(1, &[("en", 1)]), SaveEntryError::NoTranslations),
            (
                2,
                command(1, &[("en", 1), ("ru", 4)]),
                SaveEntryError::KnowledgeChanged,
            ),
            (
                2,
                command(1, &[("en", 1), ("ru", 3)]),
                SaveEntryError::KnowledgeChanged,
            ),
            (
                2,
                command(1, &[("en", 1), ("sr-Cyrl", 2)]),
                SaveEntryError::LanguageNotInSet,
            ),
        ];
        for (set_version, command, error) in cases {
            assert_eq!(run(&store, set_version, &command).await, Err(error));
        }
        store.0.lock().expect("lock").extra_units = MAX_UNITS_PER_OWNER;
        assert_eq!(
            run(&store, 2, &command(1, &valid)).await,
            Err(SaveEntryError::VocabularyLimitReached)
        );
        assert_eq!(stored(&store), (0, 0, 0, 0));
    }
}
