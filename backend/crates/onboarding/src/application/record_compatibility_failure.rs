//! Record a compatibility-unavailable screen resolution and its audit (FR-SEC-004).
//!
//! After `create_or_resume_screen_resolution` has a `draft`, negotiation may prove the
//! client cannot render required content. This use case finalizes that draft as
//! `compatibility_unavailable` with a null binding and records the unsafe-screen-fallback
//! audit through [`OnboardingAuditPolicy`]. The state transition and audit insert are
//! one owning persistence transaction: an audit-write failure rolls the draft back.
//! It never authorizes a mutation and never accepts or invents `AccountBindingId`.
//!
//! FM-SCR-001 (unknown optional section) is skip-and-continue during negotiation and is
//! not recorded here. FM-SCR-002 with no independently supportable fallback and FM-SCR-003
//! forbidden action/value, plus schema/contract mismatch, map to
//! [`OnboardingCompatibilityFailure`].

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::{OnboardingAuditPolicy, OnboardingCompatibilityFailure};
use super::create_or_resume_screen_resolution::{
    OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId, ScreenOperationId,
    ScreenResolutionOutcome, ScreenResolutionRepository, ScreenResolutionRepositoryError,
    ScreenResolutionState, StoredScreenResolution,
};
use super::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAuditCorrelationId, OnboardingAuditDocumentId,
    OnboardingAuditError,
};

/// Compatibility-failure finalization. Binding cannot be supplied.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CompatibilityUnavailableFinalization {
    document_id: ScreenDocumentId,
    failure: OnboardingCompatibilityFailure,
}

impl CompatibilityUnavailableFinalization {
    #[must_use]
    pub const fn new(
        document_id: ScreenDocumentId,
        failure: OnboardingCompatibilityFailure,
    ) -> Self {
        Self {
            document_id,
            failure,
        }
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn failure(self) -> OnboardingCompatibilityFailure {
        self.failure
    }

    #[must_use]
    pub const fn failure_reason(self) -> &'static str {
        self.failure.as_str()
    }
}

impl fmt::Debug for CompatibilityUnavailableFinalization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompatibilityUnavailableFinalization")
            .field("document_id", &self.document_id)
            .field("failure", &self.failure)
            .finish()
    }
}

/// Owner-authenticated command. Binding is deliberately absent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RecordCompatibilityFailureCommand {
    product_user_id: ProductUserId,
    operation_id: ScreenOperationId,
    document_id: ScreenDocumentId,
    failure: OnboardingCompatibilityFailure,
}

impl RecordCompatibilityFailureCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        operation_id: ScreenOperationId,
        document_id: ScreenDocumentId,
        failure: OnboardingCompatibilityFailure,
    ) -> Self {
        Self {
            product_user_id,
            operation_id,
            document_id,
            failure,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn failure(self) -> OnboardingCompatibilityFailure {
        self.failure
    }

    #[must_use]
    pub fn finalization(&self) -> CompatibilityUnavailableFinalization {
        CompatibilityUnavailableFinalization::new(self.document_id, self.failure)
    }
}

impl fmt::Debug for RecordCompatibilityFailureCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecordCompatibilityFailureCommand")
            .field("identifiers", &"REDACTED")
            .field("failure", &self.failure)
            .finish()
    }
}

/// Public identifiers after recording or resuming a compatibility failure.
///
/// Binding is absent: a compatibility failure never receives a public `AccountBindingId`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CompatibilityUnavailableResolution {
    document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: ScreenCorrelationId,
    operation_id: ScreenOperationId,
    failure: OnboardingCompatibilityFailure,
    resolution_state: ScreenResolutionState,
    outcome: ScreenResolutionOutcome,
}

impl CompatibilityUnavailableResolution {
    fn try_from_stored(
        stored: &StoredScreenResolution,
        outcome: ScreenResolutionOutcome,
        failure: OnboardingCompatibilityFailure,
    ) -> Result<Self, RecordCompatibilityFailureError> {
        if stored.account_binding_id().is_some()
            || stored.resolution_state() != ScreenResolutionState::CompatibilityUnavailable
        {
            return Err(RecordCompatibilityFailureError::Unavailable);
        }
        Ok(Self {
            document_id: stored.document_id(),
            onboarding_session_id: stored.onboarding_session_id(),
            correlation_id: stored.correlation_id(),
            operation_id: stored.operation_id(),
            failure,
            resolution_state: stored.resolution_state(),
            outcome,
        })
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> ScreenCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn failure(self) -> OnboardingCompatibilityFailure {
        self.failure
    }

    #[must_use]
    pub const fn resolution_state(self) -> ScreenResolutionState {
        self.resolution_state
    }

    #[must_use]
    pub const fn outcome(self) -> ScreenResolutionOutcome {
        self.outcome
    }
}

impl fmt::Debug for CompatibilityUnavailableResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CompatibilityUnavailableResolution")
            .field("document_id", &self.document_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("correlation_id", &self.correlation_id)
            .field("operation_id", &self.operation_id)
            .field("failure", &self.failure)
            .field("resolution_state", &self.resolution_state)
            .field("outcome", &self.outcome)
            .finish()
    }
}

/// Persistence port for the `draft` → `compatibility_unavailable` transition (ADR-0001).
///
/// Implementations MUST leave `account_binding_id` null, MUST NOT invent a binding, and
/// MUST persist `audit` in the same owning transaction as the state transition so an
/// audit-write failure leaves the resolution `draft`.
#[async_trait]
pub trait RecordCompatibilityFailureRepository: ScreenResolutionRepository {
    async fn record_compatibility_unavailable(
        &self,
        failure: &CompatibilityUnavailableFinalization,
        audit: AppendOnboardingAuditRecord,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError>;
}

/// Fail-closed application errors mapped by later composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RecordCompatibilityFailureError {
    #[error("onboarding screen resolution is unavailable")]
    Unavailable,
    #[error("onboarding screen resolution was not found")]
    ResourceNotFound,
    #[error("onboarding screen resolution cannot record compatibility failure")]
    Conflict,
}

/// Records compatibility failure against a draft resolution and writes the audit.
#[derive(Clone)]
pub struct RecordCompatibilityFailure {
    resolutions: Arc<dyn RecordCompatibilityFailureRepository>,
    audit_policy: OnboardingAuditPolicy,
}

impl RecordCompatibilityFailure {
    #[must_use]
    pub fn new(
        resolutions: Arc<dyn RecordCompatibilityFailureRepository>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            resolutions,
            audit_policy,
        }
    }

    /// Persist `compatibility_unavailable` with no binding, or resume an exact retry.
    #[must_use = "compatibility-failure success or failure must be handled"]
    pub async fn record(
        &self,
        command: RecordCompatibilityFailureCommand,
    ) -> Result<CompatibilityUnavailableResolution, RecordCompatibilityFailureError> {
        let stored = self
            .resolutions
            .load_by_operation_id(command.operation_id)
            .await
            .map_err(map_repository_error)?
            .ok_or(RecordCompatibilityFailureError::ResourceNotFound)?;
        match inspect_stored(&command, &stored)? {
            StoredCompatibilityAction::Resume => {
                self.record_audit(&stored, command.failure).await?;
                CompatibilityUnavailableResolution::try_from_stored(
                    &stored,
                    ScreenResolutionOutcome::Resumed,
                    command.failure,
                )
            }
            StoredCompatibilityAction::MarkUnavailable => {
                self.mark_or_recover_conflict(command, &stored).await
            }
        }
    }

    async fn mark_or_recover_conflict(
        &self,
        command: RecordCompatibilityFailureCommand,
        draft: &StoredScreenResolution,
    ) -> Result<CompatibilityUnavailableResolution, RecordCompatibilityFailureError> {
        let audit = self.compatibility_failure_audit(draft, command.failure)?;
        match self
            .resolutions
            .record_compatibility_unavailable(&command.finalization(), audit)
            .await
        {
            Ok(stored) => confirm_persisted(&command, stored, ScreenResolutionOutcome::Created),
            Err(ScreenResolutionRepositoryError::Conflict) => {
                let stored = self
                    .resolutions
                    .load_by_operation_id(command.operation_id)
                    .await
                    .map_err(map_repository_error)?
                    .ok_or(RecordCompatibilityFailureError::Unavailable)?;
                match inspect_stored(&command, &stored)? {
                    StoredCompatibilityAction::Resume => {
                        self.record_audit(&stored, command.failure).await?;
                        CompatibilityUnavailableResolution::try_from_stored(
                            &stored,
                            ScreenResolutionOutcome::Resumed,
                            command.failure,
                        )
                    }
                    StoredCompatibilityAction::MarkUnavailable => {
                        Err(RecordCompatibilityFailureError::Unavailable)
                    }
                }
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }

    fn compatibility_failure_audit(
        &self,
        stored: &StoredScreenResolution,
        failure: OnboardingCompatibilityFailure,
    ) -> Result<AppendOnboardingAuditRecord, RecordCompatibilityFailureError> {
        self.audit_policy
            .build_compatibility_failure_record(
                stored.product_user_id(),
                OnboardingAuditDocumentId::from_bytes(stored.document_id().as_bytes()),
                Some(OnboardingAuditCorrelationId::from_bytes(
                    stored.correlation_id().as_bytes(),
                )),
                failure,
            )
            .map_err(map_audit_error)
    }

    async fn record_audit(
        &self,
        stored: &StoredScreenResolution,
        failure: OnboardingCompatibilityFailure,
    ) -> Result<(), RecordCompatibilityFailureError> {
        self.audit_policy
            .record_compatibility_failure(
                stored.product_user_id(),
                OnboardingAuditDocumentId::from_bytes(stored.document_id().as_bytes()),
                Some(OnboardingAuditCorrelationId::from_bytes(
                    stored.correlation_id().as_bytes(),
                )),
                failure,
            )
            .await
            .map_err(map_audit_error)
    }
}

enum StoredCompatibilityAction {
    Resume,
    MarkUnavailable,
}

fn confirm_persisted(
    command: &RecordCompatibilityFailureCommand,
    stored: StoredScreenResolution,
    outcome: ScreenResolutionOutcome,
) -> Result<CompatibilityUnavailableResolution, RecordCompatibilityFailureError> {
    if stored.product_user_id() != command.product_user_id
        || stored.operation_id() != command.operation_id
        || stored.document_id() != command.document_id
        || stored.resolution_state() != ScreenResolutionState::CompatibilityUnavailable
        || stored.account_binding_id().is_some()
    {
        return Err(RecordCompatibilityFailureError::Unavailable);
    }
    CompatibilityUnavailableResolution::try_from_stored(&stored, outcome, command.failure)
}

fn inspect_stored(
    command: &RecordCompatibilityFailureCommand,
    stored: &StoredScreenResolution,
) -> Result<StoredCompatibilityAction, RecordCompatibilityFailureError> {
    if stored.product_user_id() != command.product_user_id {
        return Err(RecordCompatibilityFailureError::ResourceNotFound);
    }
    if stored.operation_id() != command.operation_id || stored.document_id() != command.document_id
    {
        return Err(RecordCompatibilityFailureError::Conflict);
    }
    match stored.resolution_state() {
        ScreenResolutionState::Draft => {
            if stored.account_binding_id().is_some() {
                return Err(RecordCompatibilityFailureError::Unavailable);
            }
            Ok(StoredCompatibilityAction::MarkUnavailable)
        }
        ScreenResolutionState::CompatibilityUnavailable => {
            if stored.account_binding_id().is_some() {
                return Err(RecordCompatibilityFailureError::Unavailable);
            }
            Ok(StoredCompatibilityAction::Resume)
        }
        ScreenResolutionState::Issued => Err(RecordCompatibilityFailureError::Conflict),
    }
}

fn map_repository_error(
    _error: ScreenResolutionRepositoryError,
) -> RecordCompatibilityFailureError {
    RecordCompatibilityFailureError::Unavailable
}

fn map_audit_error(error: OnboardingAuditError) -> RecordCompatibilityFailureError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            RecordCompatibilityFailureError::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::application::create_or_resume_screen_resolution::{
        CapabilityRuleVersion, NewDraftScreenResolution,
    };
    use crate::application::ports::onboarding_audit::{OnboardingAudit, OnboardingAuditAppended};

    struct MemoryRepository {
        rows: Mutex<HashMap<[u8; 16], StoredScreenResolution>>,
        record_calls: Mutex<u32>,
        load_error: Mutex<Option<ScreenResolutionRepositoryError>>,
        record_error: Mutex<Option<ScreenResolutionRepositoryError>>,
        concurrent_unavailable: Mutex<bool>,
        last_failure_reason: Mutex<Option<&'static str>>,
        shared_audit: Mutex<Option<Arc<RecordingAudit>>>,
    }

    impl MemoryRepository {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                record_calls: Mutex::new(0),
                load_error: Mutex::new(None),
                record_error: Mutex::new(None),
                concurrent_unavailable: Mutex::new(false),
                last_failure_reason: Mutex::new(None),
                shared_audit: Mutex::new(None),
            })
        }
    }

    fn mark_unavailable(stored: &StoredScreenResolution) -> StoredScreenResolution {
        StoredScreenResolution::new(
            stored.document_id(),
            stored.onboarding_session_id(),
            stored.product_user_id(),
            stored.operation_id(),
            stored.correlation_id(),
            *stored.capabilities_digest(),
            stored.capability_rule_version().clone(),
            ScreenResolutionState::CompatibilityUnavailable,
            None,
        )
    }

    #[async_trait]
    impl ScreenResolutionRepository for MemoryRepository {
        async fn load_by_operation_id(
            &self,
            operation_id: ScreenOperationId,
        ) -> Result<Option<StoredScreenResolution>, ScreenResolutionRepositoryError> {
            if let Some(error) = *self.load_error.lock().expect("load error") {
                return Err(error);
            }
            Ok(self
                .rows
                .lock()
                .expect("rows")
                .get(&operation_id.as_bytes())
                .cloned())
        }

        async fn create_draft(
            &self,
            _draft: &NewDraftScreenResolution,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            Err(ScreenResolutionRepositoryError::Unavailable)
        }
    }

    #[async_trait]
    impl RecordCompatibilityFailureRepository for MemoryRepository {
        async fn record_compatibility_unavailable(
            &self,
            failure: &CompatibilityUnavailableFinalization,
            audit: AppendOnboardingAuditRecord,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.record_calls.lock().expect("record calls") += 1;
            *self.last_failure_reason.lock().expect("failure reason") =
                Some(failure.failure_reason());
            if let Some(error) = *self.record_error.lock().expect("record error") {
                return Err(error);
            }
            if let Some(audit_port) = self.shared_audit.lock().expect("shared audit").clone()
                && audit_port.error.lock().expect("audit error").is_some()
            {
                return Err(ScreenResolutionRepositoryError::Unavailable);
            }
            if *self
                .concurrent_unavailable
                .lock()
                .expect("concurrent unavailable")
            {
                let mut rows = self.rows.lock().expect("rows");
                let Some((operation_bytes, stored)) = rows
                    .iter()
                    .find(|(_, stored)| stored.document_id() == failure.document_id())
                    .map(|(key, stored)| (*key, stored.clone()))
                else {
                    return Err(ScreenResolutionRepositoryError::Conflict);
                };
                rows.insert(operation_bytes, mark_unavailable(&stored));
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == failure.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
            if stored.resolution_state() != ScreenResolutionState::Draft
                || stored.account_binding_id().is_some()
            {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let updated = mark_unavailable(&stored);
            rows.insert(operation_bytes, updated.clone());
            drop(rows);
            if let Some(audit_port) = self.shared_audit.lock().expect("shared audit").clone() {
                audit_port.records.lock().expect("records").push(audit);
            }
            Ok(updated)
        }
    }

    struct RecordingAudit {
        records: Mutex<Vec<AppendOnboardingAuditRecord>>,
        error: Mutex<Option<OnboardingAuditError>>,
    }

    impl RecordingAudit {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                records: Mutex::new(Vec::new()),
                error: Mutex::new(None),
            })
        }
    }

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            if let Some(error) = *self.error.lock().expect("audit error") {
                return Err(error);
            }
            self.records.lock().expect("records").push(record);
            Ok(OnboardingAuditAppended)
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn digest(seed: u8) -> [u8; 32] {
        [seed; 32]
    }

    fn owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x11))
    }

    fn other_owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x12))
    }

    fn operation() -> ScreenOperationId {
        ScreenOperationId::from_bytes(uuid_bytes(0x21))
    }

    fn document() -> ScreenDocumentId {
        ScreenDocumentId::from_bytes(uuid_bytes(0x41))
    }

    fn binding() -> shared_kernel::AccountBindingId {
        shared_kernel::AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x61))
            .expect("v4 binding")
    }

    fn command(
        product_user_id: ProductUserId,
        failure: OnboardingCompatibilityFailure,
    ) -> RecordCompatibilityFailureCommand {
        RecordCompatibilityFailureCommand::new(product_user_id, operation(), document(), failure)
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory compatibility-failure future unexpectedly pending"),
        }
    }

    fn seed_row(
        repo: &MemoryRepository,
        product_user_id: ProductUserId,
        state: ScreenResolutionState,
        account_binding_id: Option<shared_kernel::AccountBindingId>,
        document_id: ScreenDocumentId,
    ) {
        let stored = StoredScreenResolution::new(
            document_id,
            OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
            product_user_id,
            operation(),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x51)),
            digest(0x11),
            CapabilityRuleVersion::try_new("v1").expect("rule"),
            state,
            account_binding_id,
        );
        repo.rows
            .lock()
            .expect("rows")
            .insert(operation().as_bytes(), stored);
    }

    fn service(
        repo: Arc<MemoryRepository>,
        audit: Arc<RecordingAudit>,
    ) -> RecordCompatibilityFailure {
        *repo.shared_audit.lock().expect("shared audit") = Some(audit.clone());
        RecordCompatibilityFailure::new(
            repo,
            OnboardingAuditPolicy::new(audit, "onboarding-audit-v1").expect("policy"),
        )
    }

    fn detail_pairs(record: &AppendOnboardingAuditRecord) -> Vec<(&str, &str)> {
        record
            .details
            .iter()
            .map(|item| (item.key(), item.value().as_str()))
            .collect()
    }

    #[test]
    fn draft_records_compatibility_unavailable_without_binding_and_writes_audit() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        let audit = RecordingAudit::new();
        let result = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::RequiredSectionUnsupported,
        )))
        .expect("recorded");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Created);
        assert_eq!(
            result.resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
        assert_eq!(
            result.failure(),
            OnboardingCompatibilityFailure::RequiredSectionUnsupported
        );
        assert_eq!(result.document_id(), document());
        assert_eq!(
            result.onboarding_session_id(),
            OnboardingSessionId::from_bytes(uuid_bytes(0x31))
        );
        assert_eq!(
            result.correlation_id(),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x51))
        );
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 1);
        assert_eq!(
            *repo.last_failure_reason.lock().expect("failure reason"),
            Some("required_section_unsupported")
        );
        let stored = repo
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(
            stored.resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
        assert_eq!(stored.account_binding_id(), None);
        let records = audit.records.lock().expect("audit records");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "unsafe_screen_fallback");
        assert_eq!(records[0].outcome.as_str(), "rejected");
        assert_eq!(records[0].reason.as_str(), "compatibility_unavailable");
        assert_eq!(records[0].assignment_id, None);
        assert_eq!(
            detail_pairs(&records[0]),
            vec![
                ("error_code", "required_section_unsupported"),
                ("fallback_kind", "guided"),
            ]
        );
        let rendered = format!("{result:?}");
        assert!(
            !rendered.contains("AccountBindingId"),
            "compatibility failure must not invent a binding: {rendered}"
        );
    }

    #[test]
    fn closed_failure_codes_cover_capability_forbidden_and_unsupported_required() {
        let cases = [
            (
                OnboardingCompatibilityFailure::CapabilityMismatch,
                "capability_mismatch",
            ),
            (
                OnboardingCompatibilityFailure::ForbiddenActionOrValue,
                "forbidden_action",
            ),
            (
                OnboardingCompatibilityFailure::RequiredSectionUnsupported,
                "required_section_unsupported",
            ),
        ];
        for (failure, reason) in cases {
            let repo = MemoryRepository::new();
            seed_row(
                &repo,
                owner(),
                ScreenResolutionState::Draft,
                None,
                document(),
            );
            let audit = RecordingAudit::new();
            let result =
                ready(service(repo.clone(), audit.clone()).record(command(owner(), failure)))
                    .expect("recorded");
            assert_eq!(result.failure(), failure);
            assert_eq!(
                *repo.last_failure_reason.lock().expect("failure reason"),
                Some(reason)
            );
            let records = audit.records.lock().expect("audit records");
            assert_eq!(detail_pairs(&records[0])[0], ("error_code", reason));
            assert_eq!(
                repo.rows
                    .lock()
                    .expect("rows")
                    .get(&operation().as_bytes())
                    .expect("stored")
                    .account_binding_id(),
                None
            );
        }
    }

    #[test]
    fn exact_unavailable_retry_resumes_without_rewriting_and_still_audits() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::CompatibilityUnavailable,
            None,
            document(),
        );
        let audit = RecordingAudit::new();
        let result = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect("resumed");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert!(!format!("{result:?}").contains("AccountBindingId"));
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 0);
        assert_eq!(audit.records.lock().expect("audit records").len(), 1);
        assert_eq!(
            repo.rows
                .lock()
                .expect("rows")
                .get(&operation().as_bytes())
                .expect("stored")
                .account_binding_id(),
            None
        );
    }

    #[test]
    fn issued_resolution_cannot_become_compatibility_unavailable() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Issued,
            Some(binding()),
            document(),
        );
        let audit = RecordingAudit::new();
        let error = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::ForbiddenActionOrValue,
        )))
        .expect_err("issued cannot fail compatibility");
        assert_eq!(error, RecordCompatibilityFailureError::Conflict);
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 0);
        assert!(audit.records.lock().expect("audit records").is_empty());
        let stored = repo
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(stored.account_binding_id(), Some(binding()));
    }

    #[test]
    fn other_owner_receives_non_enumerating_not_found() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        let audit = RecordingAudit::new();
        let error = ready(service(repo.clone(), audit.clone()).record(command(
            other_owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect_err("other owner");
        assert_eq!(error, RecordCompatibilityFailureError::ResourceNotFound);
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 0);
        assert!(audit.records.lock().expect("audit records").is_empty());
    }

    #[test]
    fn missing_resolution_is_not_found() {
        let repo = MemoryRepository::new();
        let audit = RecordingAudit::new();
        let error = ready(service(repo, audit).record(command(
            owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect_err("missing");
        assert_eq!(error, RecordCompatibilityFailureError::ResourceNotFound);
    }

    #[test]
    fn document_id_mismatch_is_conflict() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            ScreenDocumentId::from_bytes(uuid_bytes(0x99)),
        );
        let audit = RecordingAudit::new();
        let error = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect_err("mismatch");
        assert_eq!(error, RecordCompatibilityFailureError::Conflict);
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 0);
        assert!(audit.records.lock().expect("audit records").is_empty());
    }

    #[test]
    fn concurrent_unavailable_conflict_resumes_without_binding() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.concurrent_unavailable.lock().expect("concurrent") = true;
        let audit = RecordingAudit::new();
        let result = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::ForbiddenActionOrValue,
        )))
        .expect("resumed");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 1);
        assert_eq!(audit.records.lock().expect("audit records").len(), 1);
        assert_eq!(
            repo.rows
                .lock()
                .expect("rows")
                .get(&operation().as_bytes())
                .expect("stored")
                .account_binding_id(),
            None
        );
    }

    #[test]
    fn unavailable_repository_fails_closed_without_audit() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.load_error.lock().expect("load error") =
            Some(ScreenResolutionRepositoryError::Unavailable);
        let audit = RecordingAudit::new();
        let error = ready(service(repo, audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect_err("unavailable");
        assert_eq!(error, RecordCompatibilityFailureError::Unavailable);
        assert!(audit.records.lock().expect("audit records").is_empty());
    }

    #[test]
    fn audit_write_failure_leaves_draft_and_creates_no_audit() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        let audit = RecordingAudit::new();
        *audit.error.lock().expect("audit error") = Some(OnboardingAuditError::Unavailable);
        let error = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::RequiredSectionUnsupported,
        )))
        .expect_err("audit unavailable");
        assert_eq!(error, RecordCompatibilityFailureError::Unavailable);
        assert_eq!(
            repo.rows
                .lock()
                .expect("rows")
                .get(&operation().as_bytes())
                .expect("stored")
                .resolution_state(),
            ScreenResolutionState::Draft
        );
        assert_eq!(
            repo.rows
                .lock()
                .expect("rows")
                .get(&operation().as_bytes())
                .expect("stored")
                .account_binding_id(),
            None
        );
        assert!(audit.records.lock().expect("audit records").is_empty());
    }

    #[test]
    fn persist_invalid_input_fails_closed_without_audit() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.record_error.lock().expect("record error") =
            Some(ScreenResolutionRepositoryError::InvalidInput);
        let audit = RecordingAudit::new();
        let error = ready(service(repo.clone(), audit.clone()).record(command(
            owner(),
            OnboardingCompatibilityFailure::CapabilityMismatch,
        )))
        .expect_err("invalid input");
        assert_eq!(error, RecordCompatibilityFailureError::Unavailable);
        assert_eq!(*repo.record_calls.lock().expect("record calls"), 1);
        assert!(audit.records.lock().expect("audit records").is_empty());
    }

    #[test]
    fn command_and_result_debug_do_not_mention_account_binding() {
        let command = command(owner(), OnboardingCompatibilityFailure::CapabilityMismatch);
        assert!(!format!("{command:?}").contains("AccountBindingId"));
        assert!(
            !format!("{command:?}")
                .to_ascii_lowercase()
                .contains("binding")
        );
        let finalization = command.finalization();
        assert!(!format!("{finalization:?}").contains("AccountBindingId"));
    }
}
