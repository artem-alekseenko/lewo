//! Use case `confirm_sense`: add a `Sense` for a missing language of a `Draft` unit
//! (FR-006, FR-009, FR-019, FR-025; DM-002..DM-004, DM-009).
//!
//! One owner-scoped transaction:
//! 1. an operation record of the same identifier replays its original result, or
//!    rejects a different payload as `operation_conflict` (FR-006);
//! 2. the unit must be the owner's (`not_found`);
//! 3. the language must be a language of the unit's creation-time `LanguageSet` version
//!    without a selected `Sense` (`language_not_missing`);
//! 4. the `Sense` is checked through the `knowledge` port as a served `Sense` of the
//!    unit's `Concept` in that language (`knowledge_changed`);
//! 5. the selection, a `LearningUnitSenseConfirmedV1` event with only the confirmed
//!    `Sense` (032 FR-001), the operation result and an audit record are written
//!    together.
//!
//! The status is derived from the selections, so the unit is `Ready` exactly when no
//! language is missing (DM-003). A rejection stores nothing.

use sha2::{Digest, Sha256};
use shared_kernel::ProductUserId;

use super::outbox::LearningUnitSenseConfirmedV1;
use super::ports::{
    EntryRecord, KnowledgeSelectionPort, PortUnavailable, SavedEntry, SelectionVerdict,
    UnitLanguageSetPort, UnitStore,
};
use crate::domain::learning_unit::{
    LanguageTag, LearningUnit, LearningUnitError, LearningUnitId, SenseId, SenseSelection,
};
use crate::domain::operation::{
    OperationId, OperationKind, PayloadDigest, Retry, VocabularyOperation,
};

/// A confirm request of an authenticated owner (contract `confirmVocabularySense`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmSenseCommand {
    pub owner: ProductUserId,
    pub operation_id: OperationId,
    pub unit_id: LearningUnitId,
    /// Missing language to complete.
    pub language: LanguageTag,
    pub sense_id: SenseId,
}

/// Why a confirmation is rejected; each maps to one contract error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmSenseError {
    /// `not_found`: no such unit of this owner (FR-009).
    NotFound,
    /// `operation_conflict` (FM-004).
    OperationConflict,
    /// `language_not_missing`: already selected or not a language of the unit's set.
    LanguageNotMissing,
    /// `knowledge_changed`: not a served `Sense` of the unit's `Concept` and language.
    KnowledgeChanged,
    /// `temporarily_unavailable`.
    Unavailable,
}

impl ConfirmSenseError {
    /// Contract error code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::OperationConflict => "operation_conflict",
            Self::LanguageNotMissing => "language_not_missing",
            Self::KnowledgeChanged => "knowledge_changed",
            Self::Unavailable => "temporarily_unavailable",
        }
    }
}

impl std::fmt::Display for ConfirmSenseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for ConfirmSenseError {}

impl From<PortUnavailable> for ConfirmSenseError {
    fn from(_: PortUnavailable) -> Self {
        Self::Unavailable
    }
}

/// The `confirm_sense` use case over its ports.
pub struct ConfirmSense<'a> {
    pub store: &'a dyn UnitStore,
    pub language_sets: &'a dyn UnitLanguageSetPort,
    pub knowledge: &'a dyn KnowledgeSelectionPort,
}

impl ConfirmSense<'_> {
    /// Confirms the `Sense` or replays the original result of its operation identifier.
    /// The returned unit derives its status and missing languages (DM-003).
    pub async fn execute(
        &self,
        command: &ConfirmSenseCommand,
    ) -> Result<LearningUnit, ConfirmSenseError> {
        let digest = payload_digest(command);
        let mut session = self.store.begin(command.owner).await?;
        if let Some(operation) = session.operation(command.operation_id).await? {
            match operation.retry(OperationKind::Confirm, &digest, session.now()) {
                Retry::Replay(Some(result)) => {
                    return self.unit(command.owner, &result.entry).await;
                }
                Retry::Replay(None) => return Err(ConfirmSenseError::Unavailable),
                Retry::Conflict => return Err(ConfirmSenseError::OperationConflict),
                Retry::Expired => session.delete_operation(command.operation_id).await?,
            }
        }
        let entry = session
            .unit(command.unit_id)
            .await?
            .ok_or(ConfirmSenseError::NotFound)?;
        let mut unit = self.unit(command.owner, &entry).await?;
        if !unit.missing_languages().any(|l| *l == command.language) {
            return Err(ConfirmSenseError::LanguageNotMissing);
        }
        let selection = self.checked_selection(command, &unit).await?;
        unit.confirm(selection, session.now())
            .map_err(domain_error)?;
        session
            .insert_selection(unit.id(), &command.language, command.sense_id)
            .await?;
        session
            .insert_sense_confirmed_event(&LearningUnitSenseConfirmedV1 {
                unit_id: unit.id(),
                sense_id: command.sense_id,
                occurred_at: session.now(),
            })
            .await?;
        let operation = VocabularyOperation::record(
            command.owner,
            command.operation_id,
            OperationKind::Confirm,
            digest,
            Some(SavedEntry {
                entry: EntryRecord::of(&unit),
                created: false,
            }),
            session.now(),
        );
        session.insert_operation(&operation).await?;
        session
            .insert_audit(OperationKind::Confirm, command.operation_id, unit.id())
            .await?;
        session.commit().await?;
        Ok(unit)
    }

    /// The domain unit of a stored record with its creation-time set version (DM-004).
    async fn unit(
        &self,
        owner: ProductUserId,
        entry: &EntryRecord,
    ) -> Result<LearningUnit, ConfirmSenseError> {
        let (set_id, version) = (entry.language_set_id, entry.language_set_version);
        let set = self
            .language_sets
            .language_set_version(owner, set_id, version)
            .await?
            .filter(|set| set.id() == set_id && set.version() == version)
            .ok_or(ConfirmSenseError::Unavailable)?;
        let selections = entry
            .selections
            .iter()
            .map(|(language, sense_id)| SenseSelection {
                language: language.clone(),
                sense_id: *sense_id,
                concept_id: entry.concept_id,
            })
            .collect();
        LearningUnit::save(
            entry.unit_id,
            owner,
            entry.concept_id,
            set,
            entry.typed_language.clone(),
            selections,
            entry.created_at,
        )
        .map_err(|_| ConfirmSenseError::Unavailable)
    }

    /// The `Sense` confirmed by `knowledge` as served for the unit's `Concept` in the
    /// requested language.
    async fn checked_selection(
        &self,
        command: &ConfirmSenseCommand,
        unit: &LearningUnit,
    ) -> Result<SenseSelection, ConfirmSenseError> {
        let SelectionVerdict::Served(served) = self
            .knowledge
            .resolve_selection(unit.concept_id(), &[command.sense_id])
            .await?
        else {
            return Err(ConfirmSenseError::KnowledgeChanged);
        };
        let confirmed = served.iter().any(|sense| {
            sense.sense_id == command.sense_id && sense.language == command.language.as_str()
        });
        if !confirmed {
            return Err(ConfirmSenseError::KnowledgeChanged);
        }
        Ok(SenseSelection {
            language: command.language.clone(),
            sense_id: command.sense_id,
            concept_id: unit.concept_id(),
        })
    }
}

fn domain_error(error: LearningUnitError) -> ConfirmSenseError {
    match error {
        LearningUnitError::LanguageAlreadySelected | LearningUnitError::LanguageOutsideSet => {
            ConfirmSenseError::LanguageNotMissing
        }
        LearningUnitError::ConceptMismatch => ConfirmSenseError::KnowledgeChanged,
        LearningUnitError::InvalidLanguageTag
        | LearningUnitError::InvalidLanguageSetVersion
        | LearningUnitError::InvalidLanguageSetLanguages
        | LearningUnitError::TypedLanguageOutsideSet => ConfirmSenseError::Unavailable,
    }
}

/// SHA-256 over the canonical confirm payload. Ids are 16 bytes; tags hold no `\n`.
fn payload_digest(command: &ConfirmSenseCommand) -> PayloadDigest {
    let mut hasher = Sha256::new();
    hasher.update(b"learning-confirm-payload/1\n");
    hasher.update(command.unit_id.as_bytes());
    hasher.update(command.language.as_str().as_bytes());
    hasher.update(b"\n");
    hasher.update(command.sense_id.as_bytes());
    PayloadDigest(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::save_entry::tests::{FakeKnowledge, FakeStore, tag, version};
    use crate::domain::learning_unit::{
        ConceptId, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, UnitStatus,
    };

    const UNIT: LearningUnitId = LearningUnitId::from_bytes([5; 16]);

    /// Every version of the owner's set is {en, ru, sr-Latn}.
    struct FakeVersions;

    #[async_trait]
    impl UnitLanguageSetPort for FakeVersions {
        async fn language_set_version(
            &self,
            _: ProductUserId,
            id: LanguageSetId,
            version: LanguageSetVersion,
        ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
            let languages = vec![tag("en"), tag("ru"), tag("sr-Latn")];
            Ok(LanguageSetSnapshot::new(id, version, languages).ok())
        }
    }

    /// A store with one Draft unit that selects only `en`.
    fn draft_store() -> FakeStore {
        let store = FakeStore::default();
        store.0.lock().expect("lock").units.push(EntryRecord {
            unit_id: UNIT,
            concept_id: ConceptId::from_bytes([8; 16]),
            language_set_id: LanguageSetId::from_bytes([9; 16]),
            language_set_version: version(2),
            typed_language: tag("en"),
            selections: BTreeMap::from([(tag("en"), SenseId::from_bytes([1; 16]))]),
            created_at: ServerInstant::from_unix_micros(10),
        });
        store
    }

    fn command(operation: u8, language: &str, sense: u8) -> ConfirmSenseCommand {
        ConfirmSenseCommand {
            owner: ProductUserId::from_bytes([7; 16]),
            operation_id: OperationId::from_bytes([operation; 16]),
            unit_id: UNIT,
            language: tag(language),
            sense_id: SenseId::from_bytes([sense; 16]),
        }
    }

    async fn run(
        store: &FakeStore,
        command: &ConfirmSenseCommand,
    ) -> Result<LearningUnit, ConfirmSenseError> {
        let use_case = ConfirmSense {
            store,
            language_sets: &FakeVersions,
            knowledge: &FakeKnowledge,
        };
        use_case.execute(command).await
    }

    /// Selections of the unit, operation records, audit records and confirmed events.
    fn stored(store: &FakeStore) -> (usize, usize, usize, usize) {
        let state = store.0.lock().expect("lock");
        (
            state.units[0].selections.len(),
            state.operations.len(),
            state.audits,
            state.confirmed_events.len(),
        )
    }

    #[tokio::test]
    async fn an_accepted_confirm_appends_one_event_with_only_the_confirmed_sense() {
        let store = draft_store();
        run(&store, &command(1, "ru", 2)).await.expect("ru");
        let state = store.0.lock().expect("lock");
        assert_eq!(
            state.confirmed_events,
            [LearningUnitSenseConfirmedV1 {
                unit_id: UNIT,
                sense_id: SenseId::from_bytes([2; 16]),
                occurred_at: ServerInstant::from_unix_micros(1_000),
            }]
        );
    }

    #[tokio::test]
    async fn confirming_every_missing_language_makes_the_unit_ready() {
        let store = draft_store();
        let ru = run(&store, &command(1, "ru", 2)).await.expect("ru");
        assert_eq!(ru.status(), UnitStatus::Draft);
        assert_eq!(
            ru.missing_languages().collect::<Vec<_>>(),
            [&tag("sr-Latn")]
        );
        let sr = run(&store, &command(2, "sr-Latn", 3))
            .await
            .expect("sr-Latn");
        assert_eq!(sr.status(), UnitStatus::Ready);
        assert_eq!(sr.created_at(), ServerInstant::from_unix_micros(10));
        assert_eq!(stored(&store), (3, 2, 2, 2));
    }

    #[tokio::test]
    async fn replay_returns_the_original_and_a_changed_payload_conflicts() {
        let store = draft_store();
        let first = run(&store, &command(1, "ru", 2)).await.expect("ru");
        run(&store, &command(2, "sr-Latn", 3))
            .await
            .expect("sr-Latn");
        assert_eq!(run(&store, &command(1, "ru", 2)).await, Ok(first));
        assert_eq!(
            run(&store, &command(1, "sr-Latn", 3)).await,
            Err(ConfirmSenseError::OperationConflict)
        );
        assert_eq!(stored(&store), (3, 2, 2, 2));
    }

    #[tokio::test]
    async fn rejections_store_nothing() {
        let store = draft_store();
        let unknown = ConfirmSenseCommand {
            unit_id: LearningUnitId::from_bytes([6; 16]),
            ..command(1, "ru", 2)
        };
        let cases = [
            (unknown, ConfirmSenseError::NotFound),
            (command(1, "en", 1), ConfirmSenseError::LanguageNotMissing),
            (
                command(1, "sr-Cyrl", 2),
                ConfirmSenseError::LanguageNotMissing,
            ),
            // Unknown, withdrawn or of another concept; then of another language.
            (command(1, "ru", 4), ConfirmSenseError::KnowledgeChanged),
            (command(1, "ru", 3), ConfirmSenseError::KnowledgeChanged),
        ];
        for (command, error) in cases {
            assert_eq!(run(&store, &command).await, Err(error));
        }
        assert_eq!(stored(&store), (1, 0, 0, 0));
    }
}
