//! Finalize a compatible screen-document resolution as `issued` (FR-SCR-001, ADR-0001).
//!
//! The caller supplies one authoritative `AccountBindingId` from
//! `language_profile.AuthorizeProfileOperation`. This use case writes that binding in
//! the same persistence transition that moves `draft` → `issued` and never invents a
//! binding. Compatibility-unavailable rows stay unbound. Exact retry of an already
//! issued attempt with the same binding resumes without rewriting. This module does
//! not assemble a `ScreenDocument`, authorize a profile mutation, or record
//! compatibility failure.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::create_or_resume_screen_resolution::{
    OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId, ScreenOperationId,
    ScreenResolutionOutcome, ScreenResolutionRepository, ScreenResolutionRepositoryError,
    ScreenResolutionState, StoredIssuedDocument, StoredScreenResolution,
};

const MAXIMUM_SCHEMA_VERSION_BYTES: usize = 32;
const MAXIMUM_LOCALE_BYTES: usize = 35;
const MINIMUM_LOCALE_BYTES: usize = 2;
const MAXIMUM_MANIFEST_BYTES: usize = 8192;
const MAXIMUM_TIMING_ANCHOR_KEY_ID_BYTES: usize = 64;

/// Assignment plus timing-anchor columns written atomically with `draft` → `issued`.
///
/// Unassigned (guided) documents omit this bundle. Assigned documents must persist
/// it in the same UPDATE: terminal issued rows freeze these columns, and counted
/// event ingestions require the document assignment FK to match.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedDocumentAssignmentBinding {
    assignment_id: [u8; 16],
    experiment_version: i32,
    variant: Box<str>,
    timing_anchor_id: [u8; 16],
    timing_anchor_key_id: Box<str>,
    timing_anchor_at: ServerInstant,
}

impl IssuedDocumentAssignmentBinding {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        assignment_id: [u8; 16],
        experiment_version: i32,
        variant: impl Into<String>,
        timing_anchor_id: [u8; 16],
        timing_anchor_key_id: impl Into<String>,
        timing_anchor_at: ServerInstant,
    ) -> Result<Self, FinalizeScreenResolutionError> {
        let variant = variant.into();
        let timing_anchor_key_id = timing_anchor_key_id.into();
        if experiment_version <= 0 {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if variant != "guided" && variant != "compact" {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if timing_anchor_key_id.is_empty()
            || timing_anchor_key_id.len() > MAXIMUM_TIMING_ANCHOR_KEY_ID_BYTES
        {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        Ok(Self {
            assignment_id,
            experiment_version,
            variant: variant.into_boxed_str(),
            timing_anchor_id,
            timing_anchor_key_id: timing_anchor_key_id.into_boxed_str(),
            timing_anchor_at,
        })
    }

    #[must_use]
    pub const fn assignment_id(&self) -> [u8; 16] {
        self.assignment_id
    }

    #[must_use]
    pub const fn experiment_version(&self) -> i32 {
        self.experiment_version
    }

    #[must_use]
    pub fn variant(&self) -> &str {
        &self.variant
    }

    #[must_use]
    pub const fn timing_anchor_id(&self) -> [u8; 16] {
        self.timing_anchor_id
    }

    #[must_use]
    pub fn timing_anchor_key_id(&self) -> &str {
        &self.timing_anchor_key_id
    }

    #[must_use]
    pub const fn timing_anchor_at(&self) -> ServerInstant {
        self.timing_anchor_at
    }
}

impl fmt::Debug for IssuedDocumentAssignmentBinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedDocumentAssignmentBinding")
            .field("assignment_id", &"REDACTED")
            .field("experiment_version", &self.experiment_version)
            .field("variant", &self.variant)
            .field("timing_anchor_id", &"REDACTED")
            .field("timing_anchor_key_id", &"REDACTED")
            .field("timing_anchor_at", &self.timing_anchor_at)
            .finish()
    }
}

/// Issued-document metadata written atomically with the binding.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedScreenResolutionFinalization {
    document_id: ScreenDocumentId,
    account_binding_id: AccountBindingId,
    schema_version: Box<str>,
    document_version: i32,
    catalogue_version: i64,
    presentation_locale: Box<str>,
    direction: Box<str>,
    required_component_manifest: Box<str>,
    document_digest: [u8; 32],
    assignment_binding: Option<IssuedDocumentAssignmentBinding>,
}

impl IssuedScreenResolutionFinalization {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        schema_version: impl Into<String>,
        document_version: i32,
        catalogue_version: i64,
        presentation_locale: impl Into<String>,
        direction: impl Into<String>,
        required_component_manifest: impl Into<String>,
        document_digest: [u8; 32],
    ) -> Result<Self, FinalizeScreenResolutionError> {
        let schema_version = schema_version.into();
        let presentation_locale = presentation_locale.into();
        let direction = direction.into();
        let required_component_manifest = required_component_manifest.into();
        if schema_version.is_empty() || schema_version.len() > MAXIMUM_SCHEMA_VERSION_BYTES {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if document_version <= 0 || catalogue_version <= 0 {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if presentation_locale.len() < MINIMUM_LOCALE_BYTES
            || presentation_locale.len() > MAXIMUM_LOCALE_BYTES
        {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if direction != "ltr" && direction != "rtl" {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        if required_component_manifest.is_empty()
            || required_component_manifest.len() > MAXIMUM_MANIFEST_BYTES
        {
            return Err(FinalizeScreenResolutionError::InvalidIssuedEvidence);
        }
        Ok(Self {
            document_id,
            account_binding_id,
            schema_version: schema_version.into_boxed_str(),
            document_version,
            catalogue_version,
            presentation_locale: presentation_locale.into_boxed_str(),
            direction: direction.into_boxed_str(),
            required_component_manifest: required_component_manifest.into_boxed_str(),
            document_digest,
            assignment_binding: None,
        })
    }

    /// Persist assignment and timing-anchor columns with the `draft` → `issued` UPDATE.
    pub fn with_assignment_binding(mut self, binding: IssuedDocumentAssignmentBinding) -> Self {
        self.assignment_binding = Some(binding);
        self
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    #[must_use]
    pub const fn document_version(&self) -> i32 {
        self.document_version
    }

    #[must_use]
    pub const fn catalogue_version(&self) -> i64 {
        self.catalogue_version
    }

    #[must_use]
    pub fn presentation_locale(&self) -> &str {
        &self.presentation_locale
    }

    #[must_use]
    pub fn direction(&self) -> &str {
        &self.direction
    }

    #[must_use]
    pub fn required_component_manifest(&self) -> &str {
        &self.required_component_manifest
    }

    #[must_use]
    pub const fn document_digest(&self) -> &[u8; 32] {
        &self.document_digest
    }

    #[must_use]
    pub const fn assignment_binding(&self) -> Option<&IssuedDocumentAssignmentBinding> {
        self.assignment_binding.as_ref()
    }
}

impl fmt::Debug for IssuedScreenResolutionFinalization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedScreenResolutionFinalization")
            .field("document_id", &self.document_id)
            .field("account_binding_id", &"REDACTED")
            .field("schema_version", &self.schema_version)
            .field("document_version", &self.document_version)
            .field("catalogue_version", &self.catalogue_version)
            .field("direction", &self.direction)
            .field("assignment_binding", &self.assignment_binding)
            .finish()
    }
}

/// Owner-authenticated finalize command. Binding is required and never generated here.
#[derive(Clone, PartialEq, Eq)]
pub struct FinalizeScreenResolutionCommand {
    product_user_id: ProductUserId,
    operation_id: ScreenOperationId,
    issued: IssuedScreenResolutionFinalization,
}

impl FinalizeScreenResolutionCommand {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        operation_id: ScreenOperationId,
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        schema_version: impl Into<String>,
        document_version: i32,
        catalogue_version: i64,
        presentation_locale: impl Into<String>,
        direction: impl Into<String>,
        required_component_manifest: impl Into<String>,
        document_digest: [u8; 32],
    ) -> Result<Self, FinalizeScreenResolutionError> {
        Ok(Self {
            product_user_id,
            operation_id,
            issued: IssuedScreenResolutionFinalization::new(
                document_id,
                account_binding_id,
                schema_version,
                document_version,
                catalogue_version,
                presentation_locale,
                direction,
                required_component_manifest,
                document_digest,
            )?,
        })
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.issued.document_id
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.issued.account_binding_id
    }

    #[must_use]
    pub fn issued(&self) -> &IssuedScreenResolutionFinalization {
        &self.issued
    }

    /// Attach assignment and timing-anchor columns for assigned ScreenDocument issue.
    #[must_use]
    pub fn with_assignment_binding(mut self, binding: IssuedDocumentAssignmentBinding) -> Self {
        self.issued = self.issued.with_assignment_binding(binding);
        self
    }
}

impl fmt::Debug for FinalizeScreenResolutionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FinalizeScreenResolutionCommand")
            .field("identifiers", &"REDACTED")
            .field("issued", &self.issued)
            .finish()
    }
}

/// Public issued identifiers after atomic finalization or exact retry.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedScreenResolution {
    document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: ScreenCorrelationId,
    operation_id: ScreenOperationId,
    account_binding_id: AccountBindingId,
    resolution_state: ScreenResolutionState,
    outcome: ScreenResolutionOutcome,
    issued_document: StoredIssuedDocument,
}

impl IssuedScreenResolution {
    fn try_from_stored(
        stored: &StoredScreenResolution,
        outcome: ScreenResolutionOutcome,
    ) -> Result<Self, FinalizeScreenResolutionError> {
        let Some(account_binding_id) = stored.account_binding_id() else {
            return Err(FinalizeScreenResolutionError::Unavailable);
        };
        if stored.resolution_state() != ScreenResolutionState::Issued {
            return Err(FinalizeScreenResolutionError::Unavailable);
        }
        let Some(issued_document) = stored.issued_document().cloned() else {
            return Err(FinalizeScreenResolutionError::Unavailable);
        };
        Ok(Self {
            document_id: stored.document_id(),
            onboarding_session_id: stored.onboarding_session_id(),
            correlation_id: stored.correlation_id(),
            operation_id: stored.operation_id(),
            account_binding_id,
            resolution_state: stored.resolution_state(),
            outcome,
            issued_document,
        })
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> ScreenCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn resolution_state(&self) -> ScreenResolutionState {
        self.resolution_state
    }

    #[must_use]
    pub const fn outcome(&self) -> ScreenResolutionOutcome {
        self.outcome
    }

    #[must_use]
    pub const fn issued_document(&self) -> &StoredIssuedDocument {
        &self.issued_document
    }
}

impl fmt::Debug for IssuedScreenResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedScreenResolution")
            .field("document_id", &self.document_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("correlation_id", &self.correlation_id)
            .field("operation_id", &self.operation_id)
            .field("account_binding_id", &"REDACTED")
            .field("resolution_state", &self.resolution_state)
            .field("outcome", &self.outcome)
            .field("issued_document", &self.issued_document)
            .finish()
    }
}

/// Persistence port for the `draft` → `issued` transition (ADR-0001).
///
/// Implementations MUST set `account_binding_id` in the same UPDATE that transitions
/// `draft` → `issued` and MUST NOT invent a binding.
#[async_trait]
pub trait FinalizeScreenResolutionRepository: ScreenResolutionRepository {
    async fn finalize_issued(
        &self,
        issued: &IssuedScreenResolutionFinalization,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError>;
}

/// Fail-closed application errors mapped by later composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FinalizeScreenResolutionError {
    #[error("onboarding screen resolution is unavailable")]
    Unavailable,
    #[error("onboarding screen resolution was not found")]
    ResourceNotFound,
    #[error("onboarding screen resolution cannot be issued")]
    Conflict,
    #[error("onboarding issued-document evidence is invalid")]
    InvalidIssuedEvidence,
}

/// Transitions a draft resolution to `issued` with the caller-supplied binding.
#[derive(Clone)]
pub struct FinalizeScreenResolution {
    resolutions: Arc<dyn FinalizeScreenResolutionRepository>,
}

impl FinalizeScreenResolution {
    #[must_use]
    pub fn new(resolutions: Arc<dyn FinalizeScreenResolutionRepository>) -> Self {
        Self { resolutions }
    }

    /// Persist `issued` with the authoritative binding, or resume an exact issued retry.
    #[must_use = "finalize success or failure must be handled"]
    pub async fn finalize(
        &self,
        command: FinalizeScreenResolutionCommand,
    ) -> Result<IssuedScreenResolution, FinalizeScreenResolutionError> {
        let stored = self
            .resolutions
            .load_by_operation_id(command.operation_id)
            .await
            .map_err(map_repository_error)?
            .ok_or(FinalizeScreenResolutionError::ResourceNotFound)?;
        match inspect_stored(&command, &stored)? {
            StoredFinalizeAction::Resume => {
                IssuedScreenResolution::try_from_stored(&stored, ScreenResolutionOutcome::Resumed)
            }
            StoredFinalizeAction::Issue => self.issue_or_recover_conflict(command).await,
        }
    }

    async fn issue_or_recover_conflict(
        &self,
        command: FinalizeScreenResolutionCommand,
    ) -> Result<IssuedScreenResolution, FinalizeScreenResolutionError> {
        match self.resolutions.finalize_issued(command.issued()).await {
            Ok(stored) => issued_if_owner_and_binding_match(
                &command,
                stored,
                ScreenResolutionOutcome::Created,
            ),
            Err(ScreenResolutionRepositoryError::Conflict) => {
                let stored = self
                    .resolutions
                    .load_by_operation_id(command.operation_id)
                    .await
                    .map_err(map_repository_error)?
                    .ok_or(FinalizeScreenResolutionError::Unavailable)?;
                match inspect_stored(&command, &stored)? {
                    StoredFinalizeAction::Resume => IssuedScreenResolution::try_from_stored(
                        &stored,
                        ScreenResolutionOutcome::Resumed,
                    ),
                    StoredFinalizeAction::Issue => Err(FinalizeScreenResolutionError::Unavailable),
                }
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

enum StoredFinalizeAction {
    Resume,
    Issue,
}

fn inspect_stored(
    command: &FinalizeScreenResolutionCommand,
    stored: &StoredScreenResolution,
) -> Result<StoredFinalizeAction, FinalizeScreenResolutionError> {
    if stored.product_user_id() != command.product_user_id {
        return Err(FinalizeScreenResolutionError::ResourceNotFound);
    }
    if stored.operation_id() != command.operation_id
        || stored.document_id() != command.document_id()
    {
        return Err(FinalizeScreenResolutionError::Conflict);
    }
    match stored.resolution_state() {
        ScreenResolutionState::Draft => {
            if stored.account_binding_id().is_some() {
                return Err(FinalizeScreenResolutionError::Unavailable);
            }
            Ok(StoredFinalizeAction::Issue)
        }
        ScreenResolutionState::Issued => match stored.account_binding_id() {
            Some(binding) if binding == command.account_binding_id() => {
                let Some(stored_issued) = stored.issued_document() else {
                    return Err(FinalizeScreenResolutionError::Unavailable);
                };
                if !issued_evidence_matches(stored_issued, command.issued()) {
                    return Err(FinalizeScreenResolutionError::Conflict);
                }
                Ok(StoredFinalizeAction::Resume)
            }
            Some(_) => Err(FinalizeScreenResolutionError::Conflict),
            None => Err(FinalizeScreenResolutionError::Unavailable),
        },
        ScreenResolutionState::CompatibilityUnavailable => {
            Err(FinalizeScreenResolutionError::Conflict)
        }
    }
}

fn issued_if_owner_and_binding_match(
    command: &FinalizeScreenResolutionCommand,
    stored: StoredScreenResolution,
    outcome: ScreenResolutionOutcome,
) -> Result<IssuedScreenResolution, FinalizeScreenResolutionError> {
    if stored.product_user_id() != command.product_user_id
        || stored.operation_id() != command.operation_id
        || stored.document_id() != command.document_id()
        || stored.resolution_state() != ScreenResolutionState::Issued
        || stored.account_binding_id() != Some(command.account_binding_id())
    {
        return Err(FinalizeScreenResolutionError::Unavailable);
    }
    IssuedScreenResolution::try_from_stored(&stored, outcome)
}

fn issued_evidence_matches(
    stored: &StoredIssuedDocument,
    command: &IssuedScreenResolutionFinalization,
) -> bool {
    stored.schema_version() == command.schema_version()
        && stored.document_version() == command.document_version()
        && stored.catalogue_version() == command.catalogue_version()
        && stored.presentation_locale() == command.presentation_locale()
        && stored.direction() == command.direction()
        && stored.document_digest() == command.document_digest()
        && manifest_matches(
            stored.required_component_manifest(),
            command.required_component_manifest(),
        )
}

fn manifest_matches(stored: &str, command: &str) -> bool {
    if stored == command {
        return true;
    }
    match (
        serde_json::from_str::<serde_json::Value>(stored),
        serde_json::from_str::<serde_json::Value>(command),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn map_repository_error(error: ScreenResolutionRepositoryError) -> FinalizeScreenResolutionError {
    match error {
        ScreenResolutionRepositoryError::Unavailable
        | ScreenResolutionRepositoryError::CorruptStoredState
        | ScreenResolutionRepositoryError::Conflict => FinalizeScreenResolutionError::Unavailable,
        ScreenResolutionRepositoryError::InvalidInput => {
            FinalizeScreenResolutionError::InvalidIssuedEvidence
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

    struct MemoryRepository {
        rows: Mutex<HashMap<[u8; 16], StoredScreenResolution>>,
        finalize_calls: Mutex<u32>,
        load_error: Mutex<Option<ScreenResolutionRepositoryError>>,
        finalize_error: Mutex<Option<ScreenResolutionRepositoryError>>,
        concurrent_issued_binding: Mutex<Option<AccountBindingId>>,
    }

    impl MemoryRepository {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                finalize_calls: Mutex::new(0),
                load_error: Mutex::new(None),
                finalize_error: Mutex::new(None),
                concurrent_issued_binding: Mutex::new(None),
            })
        }
    }

    fn promote_to_issued(
        stored: &StoredScreenResolution,
        issued: &IssuedScreenResolutionFinalization,
    ) -> StoredScreenResolution {
        StoredScreenResolution::new(
            stored.document_id(),
            stored.onboarding_session_id(),
            stored.product_user_id(),
            stored.operation_id(),
            stored.correlation_id(),
            *stored.capabilities_digest(),
            stored.capability_rule_version().clone(),
            ScreenResolutionState::Issued,
            Some(issued.account_binding_id()),
        )
        .with_issued_document(stored_issued_from(issued))
        .expect("issued evidence")
    }

    fn stored_issued_from(issued: &IssuedScreenResolutionFinalization) -> StoredIssuedDocument {
        StoredIssuedDocument::try_new(
            issued.schema_version(),
            issued.document_version(),
            issued.catalogue_version(),
            issued.presentation_locale(),
            issued.direction(),
            issued.required_component_manifest(),
            *issued.document_digest(),
        )
        .expect("valid issued evidence")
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
    impl FinalizeScreenResolutionRepository for MemoryRepository {
        async fn finalize_issued(
            &self,
            issued: &IssuedScreenResolutionFinalization,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.finalize_calls.lock().expect("finalize calls") += 1;
            if let Some(error) = *self.finalize_error.lock().expect("finalize error") {
                return Err(error);
            }
            if let Some(binding) = *self.concurrent_issued_binding.lock().expect("concurrent") {
                let mut rows = self.rows.lock().expect("rows");
                let Some((operation_bytes, stored)) = rows
                    .iter()
                    .find(|(_, stored)| stored.document_id() == issued.document_id())
                    .map(|(key, stored)| (*key, stored.clone()))
                else {
                    return Err(ScreenResolutionRepositoryError::Conflict);
                };
                let concurrent = IssuedScreenResolutionFinalization::new(
                    issued.document_id(),
                    binding,
                    issued.schema_version(),
                    issued.document_version(),
                    issued.catalogue_version(),
                    issued.presentation_locale(),
                    issued.direction(),
                    issued.required_component_manifest(),
                    *issued.document_digest(),
                )
                .expect("concurrent issued evidence");
                rows.insert(operation_bytes, promote_to_issued(&stored, &concurrent));
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == issued.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
            if stored.resolution_state() != ScreenResolutionState::Draft
                || stored.account_binding_id().is_some()
            {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let updated = promote_to_issued(&stored, issued);
            rows.insert(operation_bytes, updated.clone());
            Ok(updated)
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

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("v4 binding")
    }

    fn command(
        product_user_id: ProductUserId,
        account_binding_id: AccountBindingId,
    ) -> FinalizeScreenResolutionCommand {
        FinalizeScreenResolutionCommand::new(
            product_user_id,
            operation(),
            document(),
            account_binding_id,
            "1",
            1,
            1,
            "en",
            "ltr",
            "{}",
            digest(0x22),
        )
        .expect("valid command")
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory finalize future unexpectedly pending"),
        }
    }

    fn seed_row(
        repo: &MemoryRepository,
        product_user_id: ProductUserId,
        state: ScreenResolutionState,
        account_binding_id: Option<AccountBindingId>,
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
        let stored = if state == ScreenResolutionState::Issued {
            stored
                .with_issued_document(
                    StoredIssuedDocument::try_new("1", 1, 1, "en", "ltr", "{}", digest(0x22))
                        .expect("issued evidence"),
                )
                .expect("issued row")
        } else {
            stored
        };
        repo.rows
            .lock()
            .expect("rows")
            .insert(operation().as_bytes(), stored);
    }

    #[test]
    fn draft_finalizes_issued_with_caller_binding_atomically() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let account_binding = binding(0x61);
        let result = ready(service.finalize(command(owner(), account_binding))).expect("issued");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Created);
        assert_eq!(result.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(result.account_binding_id(), account_binding);
        assert_eq!(result.document_id(), document());
        assert_eq!(result.issued_document().catalogue_version(), 1);
        assert_eq!(result.issued_document().document_digest(), &digest(0x22));
        assert_eq!(
            result.onboarding_session_id(),
            OnboardingSessionId::from_bytes(uuid_bytes(0x31))
        );
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 1);
        let stored = repo
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(stored.account_binding_id(), Some(account_binding));
        let rendered = format!("{result:?}");
        assert!(
            !rendered.contains(&account_binding.to_canonical_uuid_text()),
            "issued result Debug must redact binding: {rendered}"
        );
    }

    #[test]
    fn exact_issued_retry_resumes_without_rewriting() {
        let repo = MemoryRepository::new();
        let account_binding = binding(0x61);
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Issued,
            Some(account_binding),
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let result = ready(service.finalize(command(owner(), account_binding))).expect("resumed");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(result.account_binding_id(), account_binding);
        assert_eq!(result.issued_document().catalogue_version(), 1);
        assert_eq!(result.issued_document().schema_version(), "1");
        assert_eq!(result.issued_document().presentation_locale(), "en");
        assert_eq!(result.issued_document().direction(), "ltr");
        assert_eq!(result.issued_document().document_digest(), &digest(0x22));
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
    }

    #[test]
    fn issued_retry_with_changed_catalogue_version_is_conflict() {
        let repo = MemoryRepository::new();
        let account_binding = binding(0x61);
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Issued,
            Some(account_binding),
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(
            service.finalize(
                FinalizeScreenResolutionCommand::new(
                    owner(),
                    operation(),
                    document(),
                    account_binding,
                    "1",
                    1,
                    2,
                    "en",
                    "ltr",
                    "{}",
                    digest(0x22),
                )
                .expect("valid command"),
            ),
        )
        .expect_err("catalogue changed");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
    }

    #[test]
    fn issued_retry_with_changed_document_digest_is_conflict() {
        let repo = MemoryRepository::new();
        let account_binding = binding(0x61);
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Issued,
            Some(account_binding),
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(
            service.finalize(
                FinalizeScreenResolutionCommand::new(
                    owner(),
                    operation(),
                    document(),
                    account_binding,
                    "1",
                    1,
                    1,
                    "en",
                    "ltr",
                    "{}",
                    digest(0x99),
                )
                .expect("valid command"),
            ),
        )
        .expect_err("digest changed");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
    }

    #[test]
    fn issued_retry_with_different_binding_is_conflict() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Issued,
            Some(binding(0x61)),
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(service.finalize(command(owner(), binding(0x62)))).expect_err("conflict");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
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
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(service.finalize(command(other_owner(), binding(0x61))))
            .expect_err("other owner");
        assert_eq!(error, FinalizeScreenResolutionError::ResourceNotFound);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
    }

    #[test]
    fn missing_resolution_is_not_found() {
        let repo = MemoryRepository::new();
        let service = FinalizeScreenResolution::new(repo);
        let error = ready(service.finalize(command(owner(), binding(0x61)))).expect_err("missing");
        assert_eq!(error, FinalizeScreenResolutionError::ResourceNotFound);
    }

    #[test]
    fn compatibility_unavailable_cannot_receive_a_binding() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::CompatibilityUnavailable,
            None,
            document(),
        );
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(service.finalize(command(owner(), binding(0x61))))
            .expect_err("compatibility cannot issue");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
        let stored = repo
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.account_binding_id(), None);
        assert_eq!(
            stored.resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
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
        let service = FinalizeScreenResolution::new(repo.clone());
        let error = ready(service.finalize(command(owner(), binding(0x61)))).expect_err("mismatch");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 0);
    }

    #[test]
    fn concurrent_issue_conflict_resumes_matching_binding() {
        let repo = MemoryRepository::new();
        let account_binding = binding(0x61);
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.concurrent_issued_binding.lock().expect("concurrent") = Some(account_binding);
        let service = FinalizeScreenResolution::new(repo.clone());
        let result = ready(service.finalize(command(owner(), account_binding))).expect("resumed");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(result.account_binding_id(), account_binding);
        assert_eq!(*repo.finalize_calls.lock().expect("finalize calls"), 1);
    }

    #[test]
    fn concurrent_issue_conflict_with_different_binding_is_conflict() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.concurrent_issued_binding.lock().expect("concurrent") = Some(binding(0x61));
        let service = FinalizeScreenResolution::new(repo);
        let error = ready(service.finalize(command(owner(), binding(0x62)))).expect_err("conflict");
        assert_eq!(error, FinalizeScreenResolutionError::Conflict);
    }

    #[test]
    fn unavailable_repository_fails_closed() {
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
        let service = FinalizeScreenResolution::new(repo);
        let error =
            ready(service.finalize(command(owner(), binding(0x61)))).expect_err("unavailable");
        assert_eq!(error, FinalizeScreenResolutionError::Unavailable);
    }

    #[test]
    fn invalid_persist_input_fails_closed_as_invalid_issued_evidence() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            ScreenResolutionState::Draft,
            None,
            document(),
        );
        *repo.finalize_error.lock().expect("finalize error") =
            Some(ScreenResolutionRepositoryError::InvalidInput);
        let service = FinalizeScreenResolution::new(repo);
        let error =
            ready(service.finalize(command(owner(), binding(0x61)))).expect_err("invalid input");
        assert_eq!(error, FinalizeScreenResolutionError::InvalidIssuedEvidence);
    }

    #[test]
    fn empty_schema_version_is_rejected_before_persistence() {
        let error = FinalizeScreenResolutionCommand::new(
            owner(),
            operation(),
            document(),
            binding(0x61),
            "",
            1,
            1,
            "en",
            "ltr",
            "{}",
            digest(0x22),
        )
        .expect_err("empty schema");
        assert_eq!(error, FinalizeScreenResolutionError::InvalidIssuedEvidence);
    }

    #[test]
    fn invalid_direction_is_rejected_before_persistence() {
        let error = FinalizeScreenResolutionCommand::new(
            owner(),
            operation(),
            document(),
            binding(0x61),
            "1",
            1,
            1,
            "en",
            "up",
            "{}",
            digest(0x22),
        )
        .expect_err("bad direction");
        assert_eq!(error, FinalizeScreenResolutionError::InvalidIssuedEvidence);
    }

    #[test]
    fn command_debug_does_not_leak_binding_text() {
        let account_binding = binding(0x61);
        let command = command(owner(), account_binding);
        let rendered = format!("{command:?}");
        assert!(!rendered.contains(&account_binding.to_canonical_uuid_text()));
        assert!(rendered.contains("REDACTED"));
    }
}
