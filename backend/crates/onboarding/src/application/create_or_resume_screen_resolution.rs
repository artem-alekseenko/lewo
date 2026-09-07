//! Create or resume a screen-document resolution attempt (FR-SCR-001, ADR-0001).
//!
//! A client-generated operation ID identifies one resolution attempt. The first use
//! persists a `draft` row (no `AccountBindingId`) together with server-generated
//! session, document, and correlation identifiers. An exact retry of the same owner,
//! operation, capabilities digest, and capability-rule version resumes the stored
//! `draft`, `issued`, or `compatibility_unavailable` state. A changed payload keeps
//! the stored row and returns `operation_identifier_reused`. This use case does not
//! assemble a `ScreenDocument`, authorize a profile mutation, or transition `draft`
//! to `issued`. Issued finalization is owned by `finalize_screen_resolution`.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId};
use thiserror::Error;

/// Bounded capability-rule version accepted as idempotency evidence.
const MAXIMUM_CAPABILITY_RULE_VERSION_BYTES: usize = 128;
const MAXIMUM_SCHEMA_VERSION_BYTES: usize = 32;
const MAXIMUM_LOCALE_BYTES: usize = 35;
const MINIMUM_LOCALE_BYTES: usize = 2;
const MAXIMUM_MANIFEST_BYTES: usize = 8192;

macro_rules! opaque_uuid_identifier {
    ($(#[$metadata:meta])* $name:ident, $debug_name:literal) => {
        $(#[$metadata])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Construct from the validated UUID bytes supplied by the owning boundary.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Return the opaque UUID bytes for an application-port call.
            #[must_use]
            pub const fn as_bytes(self) -> [u8; 16] {
                self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!($debug_name, "(REDACTED)"))
            }
        }
    };
}

opaque_uuid_identifier!(
    /// Client-generated identifier for one screen-document resolution attempt.
    ScreenOperationId,
    "ScreenOperationId"
);
opaque_uuid_identifier!(
    /// Server-generated onboarding session identity.
    OnboardingSessionId,
    "OnboardingSessionId"
);
opaque_uuid_identifier!(
    /// Server-generated screen-document / attempt identity.
    ScreenDocumentId,
    "ScreenDocumentId"
);
opaque_uuid_identifier!(
    /// Server-generated correlation identity shared by the session and attempt.
    ScreenCorrelationId,
    "ScreenCorrelationId"
);

/// Bounded capability-rule version stored with the resolution attempt.
#[derive(Clone, PartialEq, Eq)]
pub struct CapabilityRuleVersion(Box<str>);

impl CapabilityRuleVersion {
    /// Accept a non-empty version of at most 128 bytes.
    pub fn try_new(value: impl Into<String>) -> Result<Self, CreateOrResumeScreenResolutionError> {
        let value = value.into();
        if value.is_empty() || value.len() > MAXIMUM_CAPABILITY_RULE_VERSION_BYTES {
            return Err(CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CapabilityRuleVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CapabilityRuleVersion(BOUNDED)")
    }
}

/// Persisted resolution lifecycle owned by this use case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenResolutionState {
    Draft,
    Issued,
    CompatibilityUnavailable,
}

/// Whether persistence created a draft or reused the stored attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenResolutionOutcome {
    Created,
    Resumed,
}

/// Owner-authenticated create-or-resume command.
///
/// `AccountBindingId` is deliberately absent: drafts never store a binding, and
/// issued finalization is owned by `finalize_screen_resolution`.
#[derive(Clone, PartialEq, Eq)]
pub struct CreateOrResumeScreenResolutionCommand {
    product_user_id: ProductUserId,
    operation_id: ScreenOperationId,
    capabilities_digest: [u8; 32],
    capability_rule_version: CapabilityRuleVersion,
}

impl CreateOrResumeScreenResolutionCommand {
    /// Construct a command after validating capability-rule evidence bounds.
    pub fn new(
        product_user_id: ProductUserId,
        operation_id: ScreenOperationId,
        capabilities_digest: [u8; 32],
        capability_rule_version: impl Into<String>,
    ) -> Result<Self, CreateOrResumeScreenResolutionError> {
        Ok(Self {
            product_user_id,
            operation_id,
            capabilities_digest,
            capability_rule_version: CapabilityRuleVersion::try_new(capability_rule_version)?,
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
    pub const fn capabilities_digest(&self) -> &[u8; 32] {
        &self.capabilities_digest
    }

    #[must_use]
    pub fn capability_rule_version(&self) -> &CapabilityRuleVersion {
        &self.capability_rule_version
    }
}

impl fmt::Debug for CreateOrResumeScreenResolutionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreateOrResumeScreenResolutionCommand")
            .field("identifiers", &"REDACTED")
            .field("capability_rule_version", &self.capability_rule_version)
            .finish()
    }
}

/// Draft insert accepted by the persistence port. Binding cannot be supplied.
#[derive(Clone, PartialEq, Eq)]
pub struct NewDraftScreenResolution {
    product_user_id: ProductUserId,
    operation_id: ScreenOperationId,
    capabilities_digest: [u8; 32],
    capability_rule_version: CapabilityRuleVersion,
}

impl NewDraftScreenResolution {
    #[must_use]
    pub fn from_command(command: &CreateOrResumeScreenResolutionCommand) -> Self {
        Self {
            product_user_id: command.product_user_id,
            operation_id: command.operation_id,
            capabilities_digest: command.capabilities_digest,
            capability_rule_version: command.capability_rule_version.clone(),
        }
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
    pub const fn capabilities_digest(&self) -> &[u8; 32] {
        &self.capabilities_digest
    }

    #[must_use]
    pub fn capability_rule_version(&self) -> &CapabilityRuleVersion {
        &self.capability_rule_version
    }
}

impl fmt::Debug for NewDraftScreenResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewDraftScreenResolution")
            .field("identifiers", &"REDACTED")
            .field("capability_rule_version", &self.capability_rule_version)
            .finish()
    }
}

/// Persisted issued-document fields recovered for exact retry (data-model Semantic delivery).
///
/// Draft and compatibility-unavailable rows leave this absent. Exact retry of an issued
/// resolution must recover every field so composition can return the stored logical
/// document or fail closed instead of silently reassembling changed content.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredIssuedDocument {
    schema_version: Box<str>,
    document_version: i32,
    catalogue_version: i64,
    presentation_locale: Box<str>,
    direction: Box<str>,
    required_component_manifest: Box<str>,
    document_digest: [u8; 32],
}

impl StoredIssuedDocument {
    /// Validate bounded issued metadata restored from persistence or finalization.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        schema_version: impl Into<String>,
        document_version: i32,
        catalogue_version: i64,
        presentation_locale: impl Into<String>,
        direction: impl Into<String>,
        required_component_manifest: impl Into<String>,
        document_digest: [u8; 32],
    ) -> Result<Self, ScreenResolutionRepositoryError> {
        let schema_version = schema_version.into();
        let presentation_locale = presentation_locale.into();
        let direction = direction.into();
        let required_component_manifest = required_component_manifest.into();
        if schema_version.is_empty() || schema_version.len() > MAXIMUM_SCHEMA_VERSION_BYTES {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        if document_version <= 0 || catalogue_version <= 0 {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        if presentation_locale.len() < MINIMUM_LOCALE_BYTES
            || presentation_locale.len() > MAXIMUM_LOCALE_BYTES
        {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        if direction != "ltr" && direction != "rtl" {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        if required_component_manifest.is_empty()
            || required_component_manifest.len() > MAXIMUM_MANIFEST_BYTES
        {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        Ok(Self {
            schema_version: schema_version.into_boxed_str(),
            document_version,
            catalogue_version,
            presentation_locale: presentation_locale.into_boxed_str(),
            direction: direction.into_boxed_str(),
            required_component_manifest: required_component_manifest.into_boxed_str(),
            document_digest,
        })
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
}

impl fmt::Debug for StoredIssuedDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredIssuedDocument")
            .field("schema_version", &self.schema_version)
            .field("document_version", &self.document_version)
            .field("catalogue_version", &self.catalogue_version)
            .field("direction", &self.direction)
            .field("document_digest", &"REDACTED")
            .finish()
    }
}

/// Owner-scoped stored attempt restored through the application port.
///
/// Binding is present only for `issued` rows written by `finalize_screen_resolution`.
/// Drafts and compatibility failures remain `None`; this type never invents a binding.
/// Issued rows also recover [`StoredIssuedDocument`] so exact retry can enforce the
/// stored logical document.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredScreenResolution {
    document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    product_user_id: ProductUserId,
    operation_id: ScreenOperationId,
    correlation_id: ScreenCorrelationId,
    capabilities_digest: [u8; 32],
    capability_rule_version: CapabilityRuleVersion,
    resolution_state: ScreenResolutionState,
    account_binding_id: Option<AccountBindingId>,
    issued_document: Option<StoredIssuedDocument>,
}

impl StoredScreenResolution {
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub const fn new(
        document_id: ScreenDocumentId,
        onboarding_session_id: OnboardingSessionId,
        product_user_id: ProductUserId,
        operation_id: ScreenOperationId,
        correlation_id: ScreenCorrelationId,
        capabilities_digest: [u8; 32],
        capability_rule_version: CapabilityRuleVersion,
        resolution_state: ScreenResolutionState,
        account_binding_id: Option<AccountBindingId>,
    ) -> Self {
        Self {
            document_id,
            onboarding_session_id,
            product_user_id,
            operation_id,
            correlation_id,
            capabilities_digest,
            capability_rule_version,
            resolution_state,
            account_binding_id,
            issued_document: None,
        }
    }

    /// Attach recovered issued-document metadata. Valid only for `issued` rows.
    pub fn with_issued_document(
        mut self,
        issued_document: StoredIssuedDocument,
    ) -> Result<Self, ScreenResolutionRepositoryError> {
        if self.resolution_state != ScreenResolutionState::Issued
            || self.account_binding_id.is_none()
        {
            return Err(ScreenResolutionRepositoryError::CorruptStoredState);
        }
        self.issued_document = Some(issued_document);
        Ok(self)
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
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> ScreenCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn capabilities_digest(&self) -> &[u8; 32] {
        &self.capabilities_digest
    }

    #[must_use]
    pub fn capability_rule_version(&self) -> &CapabilityRuleVersion {
        &self.capability_rule_version
    }

    #[must_use]
    pub const fn resolution_state(&self) -> ScreenResolutionState {
        self.resolution_state
    }

    /// Stored binding for an `issued` row. `None` for draft and compatibility failure.
    #[must_use]
    pub const fn account_binding_id(&self) -> Option<AccountBindingId> {
        self.account_binding_id
    }

    /// Recovered issued-document fields. Present only for `issued` rows.
    #[must_use]
    pub const fn issued_document(&self) -> Option<&StoredIssuedDocument> {
        self.issued_document.as_ref()
    }
}

impl fmt::Debug for StoredScreenResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredScreenResolution")
            .field("document_id", &self.document_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("product_user_id", &"REDACTED")
            .field("operation_id", &self.operation_id)
            .field("correlation_id", &self.correlation_id)
            .field("capabilities_digest", &"REDACTED")
            .field("capability_rule_version", &self.capability_rule_version)
            .field("resolution_state", &self.resolution_state)
            .field("account_binding_id", &"REDACTED")
            .field("issued_document", &self.issued_document)
            .finish()
    }
}

/// Public identifiers and lifecycle state after create or resume.
///
/// Binding is absent: issued documents receive it only through later authorization
/// and finalization.
#[derive(Clone, PartialEq, Eq)]
pub struct ScreenResolution {
    document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: ScreenCorrelationId,
    operation_id: ScreenOperationId,
    resolution_state: ScreenResolutionState,
    outcome: ScreenResolutionOutcome,
}

impl ScreenResolution {
    fn from_stored(stored: &StoredScreenResolution, outcome: ScreenResolutionOutcome) -> Self {
        Self {
            document_id: stored.document_id,
            onboarding_session_id: stored.onboarding_session_id,
            correlation_id: stored.correlation_id,
            operation_id: stored.operation_id,
            resolution_state: stored.resolution_state,
            outcome,
        }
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
    pub const fn resolution_state(&self) -> ScreenResolutionState {
        self.resolution_state
    }

    #[must_use]
    pub const fn outcome(&self) -> ScreenResolutionOutcome {
        self.outcome
    }
}

impl fmt::Debug for ScreenResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScreenResolution")
            .field("document_id", &self.document_id)
            .field("onboarding_session_id", &self.onboarding_session_id)
            .field("correlation_id", &self.correlation_id)
            .field("operation_id", &self.operation_id)
            .field("resolution_state", &self.resolution_state)
            .field("outcome", &self.outcome)
            .finish()
    }
}

/// Bounded persistence failures. Owner and binding identifiers are never included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ScreenResolutionRepositoryError {
    #[error("onboarding screen resolution repository unavailable")]
    Unavailable,
    #[error("onboarding screen resolution persistence conflict")]
    Conflict,
    #[error("stored onboarding resolution is invalid")]
    CorruptStoredState,
    #[error("invalid onboarding resolution persistence input")]
    InvalidInput,
}

/// Application-owned port for resolution-state persistence (ADR-0001).
///
/// Implementations create `draft` rows with a null binding, generate session/document/
/// correlation identifiers server-side, and never accept a caller-supplied binding.
#[async_trait]
pub trait ScreenResolutionRepository: Send + Sync {
    async fn load_by_operation_id(
        &self,
        operation_id: ScreenOperationId,
    ) -> Result<Option<StoredScreenResolution>, ScreenResolutionRepositoryError>;

    async fn create_draft(
        &self,
        draft: &NewDraftScreenResolution,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError>;
}

/// Fail-closed application errors mapped by later composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CreateOrResumeScreenResolutionError {
    #[error("onboarding screen resolution is unavailable")]
    Unavailable,
    #[error("onboarding screen resolution was not found")]
    ResourceNotFound,
    #[error("onboarding screen operation identifier was reused")]
    OperationIdentifierReused,
    #[error("onboarding screen capability evidence is invalid")]
    InvalidCapabilitiesEvidence,
}

/// Creates a draft resolution or resumes the stored attempt for one operation ID.
#[derive(Clone)]
pub struct CreateOrResumeScreenResolution {
    resolutions: Arc<dyn ScreenResolutionRepository>,
}

impl CreateOrResumeScreenResolution {
    #[must_use]
    pub fn new(resolutions: Arc<dyn ScreenResolutionRepository>) -> Self {
        Self { resolutions }
    }

    /// Create a `draft` attempt or resume the stored lifecycle state.
    #[must_use = "create-or-resume success or failure must be handled"]
    pub async fn create_or_resume(
        &self,
        command: CreateOrResumeScreenResolutionCommand,
    ) -> Result<ScreenResolution, CreateOrResumeScreenResolutionError> {
        match self
            .resolutions
            .load_by_operation_id(command.operation_id)
            .await
            .map_err(map_repository_error)?
        {
            Some(stored) => resume_if_owner_and_capabilities_match(&command, stored),
            None => self.create_or_recover_conflict(command).await,
        }
    }

    async fn create_or_recover_conflict(
        &self,
        command: CreateOrResumeScreenResolutionCommand,
    ) -> Result<ScreenResolution, CreateOrResumeScreenResolutionError> {
        let draft = NewDraftScreenResolution::from_command(&command);
        match self.resolutions.create_draft(&draft).await {
            Ok(stored) => created_if_owner_matches(&command, stored),
            Err(ScreenResolutionRepositoryError::Conflict) => {
                let stored = self
                    .resolutions
                    .load_by_operation_id(command.operation_id)
                    .await
                    .map_err(map_repository_error)?
                    .ok_or(CreateOrResumeScreenResolutionError::Unavailable)?;
                resume_if_owner_and_capabilities_match(&command, stored)
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

fn resume_if_owner_and_capabilities_match(
    command: &CreateOrResumeScreenResolutionCommand,
    stored: StoredScreenResolution,
) -> Result<ScreenResolution, CreateOrResumeScreenResolutionError> {
    if stored.product_user_id != command.product_user_id {
        return Err(CreateOrResumeScreenResolutionError::ResourceNotFound);
    }
    if stored.capabilities_digest != command.capabilities_digest
        || stored.capability_rule_version != command.capability_rule_version
    {
        return Err(CreateOrResumeScreenResolutionError::OperationIdentifierReused);
    }
    Ok(ScreenResolution::from_stored(
        &stored,
        ScreenResolutionOutcome::Resumed,
    ))
}

fn created_if_owner_matches(
    command: &CreateOrResumeScreenResolutionCommand,
    stored: StoredScreenResolution,
) -> Result<ScreenResolution, CreateOrResumeScreenResolutionError> {
    if stored.product_user_id != command.product_user_id
        || stored.operation_id != command.operation_id
        || stored.capabilities_digest != command.capabilities_digest
        || stored.capability_rule_version != command.capability_rule_version
        || stored.resolution_state != ScreenResolutionState::Draft
        || stored.account_binding_id.is_some()
    {
        return Err(CreateOrResumeScreenResolutionError::Unavailable);
    }
    Ok(ScreenResolution::from_stored(
        &stored,
        ScreenResolutionOutcome::Created,
    ))
}

fn map_repository_error(
    error: ScreenResolutionRepositoryError,
) -> CreateOrResumeScreenResolutionError {
    match error {
        ScreenResolutionRepositoryError::Unavailable
        | ScreenResolutionRepositoryError::CorruptStoredState
        | ScreenResolutionRepositoryError::Conflict => {
            CreateOrResumeScreenResolutionError::Unavailable
        }
        ScreenResolutionRepositoryError::InvalidInput => {
            CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence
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

    struct MemoryRepository {
        rows: Mutex<HashMap<[u8; 16], StoredScreenResolution>>,
        create_calls: Mutex<u32>,
        load_calls: Mutex<u32>,
        miss_first_load: Mutex<bool>,
        force_conflict: Mutex<bool>,
        load_error: Mutex<Option<ScreenResolutionRepositoryError>>,
        create_error: Mutex<Option<ScreenResolutionRepositoryError>>,
    }

    impl MemoryRepository {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                create_calls: Mutex::new(0),
                load_calls: Mutex::new(0),
                miss_first_load: Mutex::new(false),
                force_conflict: Mutex::new(false),
                load_error: Mutex::new(None),
                create_error: Mutex::new(None),
            })
        }
    }

    #[async_trait]
    impl ScreenResolutionRepository for MemoryRepository {
        async fn load_by_operation_id(
            &self,
            operation_id: ScreenOperationId,
        ) -> Result<Option<StoredScreenResolution>, ScreenResolutionRepositoryError> {
            *self.load_calls.lock().expect("load calls") += 1;
            if let Some(error) = *self.load_error.lock().expect("load error") {
                return Err(error);
            }
            if *self.miss_first_load.lock().expect("miss first load") {
                *self.miss_first_load.lock().expect("miss first load") = false;
                return Ok(None);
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
            draft: &NewDraftScreenResolution,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.create_calls.lock().expect("create calls") += 1;
            if let Some(error) = *self.create_error.lock().expect("create error") {
                return Err(error);
            }
            if *self.force_conflict.lock().expect("force conflict") {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let mut rows = self.rows.lock().expect("rows");
            if rows.contains_key(&draft.operation_id.as_bytes()) {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let stored = StoredScreenResolution::new(
                ScreenDocumentId::from_bytes(uuid_bytes(0x41)),
                OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
                draft.product_user_id,
                draft.operation_id,
                ScreenCorrelationId::from_bytes(uuid_bytes(0x51)),
                draft.capabilities_digest,
                draft.capability_rule_version.clone(),
                ScreenResolutionState::Draft,
                None,
            );
            rows.insert(draft.operation_id.as_bytes(), stored.clone());
            Ok(stored)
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

    fn command(
        product_user_id: ProductUserId,
        digest_seed: u8,
        rule: &str,
    ) -> CreateOrResumeScreenResolutionCommand {
        CreateOrResumeScreenResolutionCommand::new(
            product_user_id,
            operation(),
            digest(digest_seed),
            rule,
        )
        .expect("valid command")
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory resolution future unexpectedly pending"),
        }
    }

    fn seed_row(
        repo: &MemoryRepository,
        product_user_id: ProductUserId,
        digest_seed: u8,
        rule: &str,
        state: ScreenResolutionState,
    ) {
        let stored = StoredScreenResolution::new(
            ScreenDocumentId::from_bytes(uuid_bytes(0x91)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x81)),
            product_user_id,
            operation(),
            ScreenCorrelationId::from_bytes(uuid_bytes(0xa1)),
            digest(digest_seed),
            CapabilityRuleVersion::try_new(rule).expect("rule"),
            state,
            None,
        );
        repo.rows
            .lock()
            .expect("rows")
            .insert(operation().as_bytes(), stored);
    }

    #[test]
    fn first_use_creates_a_draft_without_binding() {
        let repo = MemoryRepository::new();
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let result =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("created");

        assert_eq!(result.outcome(), ScreenResolutionOutcome::Created);
        assert_eq!(result.resolution_state(), ScreenResolutionState::Draft);
        assert_eq!(result.operation_id(), operation());
        assert_eq!(result.document_id().as_bytes(), uuid_bytes(0x41));
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 1);
        let stored = repo
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Draft);
        assert_eq!(stored.account_binding_id(), None);
        let rendered = format!("{result:?}");
        assert!(
            !rendered.contains("AccountBindingId"),
            "create must not invent a binding: {rendered}"
        );
        let draft = NewDraftScreenResolution::from_command(&command(owner(), 0x22, "v1"));
        assert!(
            !format!("{draft:?}").contains("account_binding"),
            "draft port type must not carry a binding field"
        );
    }

    #[test]
    fn exact_retry_resumes_draft_without_creating_again() {
        let repo = MemoryRepository::new();
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let first = ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("created");
        let second =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("resumed");

        assert_eq!(second.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(second.document_id(), first.document_id());
        assert_eq!(
            second.onboarding_session_id(),
            first.onboarding_session_id()
        );
        assert_eq!(second.correlation_id(), first.correlation_id());
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 1);
    }

    #[test]
    fn changed_capabilities_digest_is_operation_identifier_reused() {
        let repo = MemoryRepository::new();
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("created");
        let error = ready(service.create_or_resume(command(owner(), 0x23, "v1")))
            .expect_err("changed digest");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::OperationIdentifierReused
        );
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 1);
    }

    #[test]
    fn changed_capability_rule_version_is_operation_identifier_reused() {
        let repo = MemoryRepository::new();
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("created");
        let error = ready(service.create_or_resume(command(owner(), 0x22, "v2")))
            .expect_err("changed rule");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::OperationIdentifierReused
        );
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 1);
    }

    #[test]
    fn other_owner_receives_non_enumerating_not_found() {
        let repo = MemoryRepository::new();
        seed_row(&repo, owner(), 0x22, "v1", ScreenResolutionState::Draft);
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let error = ready(service.create_or_resume(command(other_owner(), 0x22, "v1")))
            .expect_err("other owner");
        assert_eq!(error, CreateOrResumeScreenResolutionError::ResourceNotFound);
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 0);
    }

    #[test]
    fn issued_exact_retry_resumes_without_creating() {
        let repo = MemoryRepository::new();
        seed_row(&repo, owner(), 0x22, "v1", ScreenResolutionState::Issued);
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let result =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("resumed");
        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(result.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 0);
    }

    #[test]
    fn compatibility_unavailable_exact_retry_resumes_without_creating() {
        let repo = MemoryRepository::new();
        seed_row(
            &repo,
            owner(),
            0x22,
            "v1",
            ScreenResolutionState::CompatibilityUnavailable,
        );
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let result =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("resumed");
        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(
            result.resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 0);
    }

    #[test]
    fn create_conflict_with_matching_row_resumes() {
        let repo = MemoryRepository::new();
        seed_row(&repo, owner(), 0x22, "v1", ScreenResolutionState::Draft);
        *repo.force_conflict.lock().expect("force") = true;
        *repo.miss_first_load.lock().expect("miss") = true;
        let service = CreateOrResumeScreenResolution::new(repo.clone());
        let result =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("resumed");
        assert_eq!(result.outcome(), ScreenResolutionOutcome::Resumed);
        assert_eq!(*repo.create_calls.lock().expect("create calls"), 1);
        assert_eq!(*repo.load_calls.lock().expect("load calls"), 2);
    }

    #[test]
    fn create_conflict_with_changed_payload_is_reused() {
        let repo = MemoryRepository::new();
        seed_row(&repo, owner(), 0x99, "v1", ScreenResolutionState::Draft);
        *repo.force_conflict.lock().expect("force") = true;
        *repo.miss_first_load.lock().expect("miss") = true;
        let service = CreateOrResumeScreenResolution::new(repo);
        let error = ready(service.create_or_resume(command(owner(), 0x22, "v1")))
            .expect_err("changed after conflict");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::OperationIdentifierReused
        );
    }

    #[test]
    fn invalid_create_input_fails_closed_as_invalid_capabilities_evidence() {
        let repo = MemoryRepository::new();
        *repo.create_error.lock().expect("create error") =
            Some(ScreenResolutionRepositoryError::InvalidInput);
        let service = CreateOrResumeScreenResolution::new(repo);
        let error = ready(service.create_or_resume(command(owner(), 0x22, "v1")))
            .expect_err("invalid input");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence
        );
    }

    #[test]
    fn unavailable_repository_fails_closed() {
        let repo = MemoryRepository::new();
        *repo.load_error.lock().expect("load error") =
            Some(ScreenResolutionRepositoryError::Unavailable);
        let service = CreateOrResumeScreenResolution::new(repo);
        let error =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect_err("unavailable");
        assert_eq!(error, CreateOrResumeScreenResolutionError::Unavailable);
    }

    #[test]
    fn empty_capability_rule_version_is_rejected_before_persistence() {
        let error =
            CreateOrResumeScreenResolutionCommand::new(owner(), operation(), digest(0x22), "")
                .expect_err("empty rule");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence
        );
    }

    #[test]
    fn oversized_capability_rule_version_is_rejected_before_persistence() {
        let error = CreateOrResumeScreenResolutionCommand::new(
            owner(),
            operation(),
            digest(0x22),
            "x".repeat(129),
        )
        .expect_err("oversized rule");
        assert_eq!(
            error,
            CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence
        );
    }

    #[test]
    fn public_result_debug_does_not_mention_account_binding() {
        let repo = MemoryRepository::new();
        let service = CreateOrResumeScreenResolution::new(repo);
        let result =
            ready(service.create_or_resume(command(owner(), 0x22, "v1"))).expect("created");
        let rendered = format!("{result:?}");
        assert!(!rendered.to_ascii_lowercase().contains("binding"));
        assert!(!rendered.contains("AccountBindingId"));
    }
}
