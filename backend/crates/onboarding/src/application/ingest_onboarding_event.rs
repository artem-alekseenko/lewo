//! Typed onboarding event ingestion (FR-EXP-009..011).
//!
//! Classifies first-use `experiment_variant_rendered` evidence through the timing-anchor
//! verifier and application exposure classification, persists all seven TypeSpec
//! variants through [`OnboardingEventIngestionRepository`], and records
//! event-identifier-reuse audits. Event-digest HMAC verification remains an adapter
//! concern. Assignment is not exposure (FR-EXP-008, RISK-007).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::audit_policy::{
    OnboardingAuditPolicy, OnboardingEventResultKind, OnboardingTimingRejection,
};
use super::classify_exposure::{
    ClassifiedExposure, ExposureTimingEvidence, classify_exposure_from_verification,
};
use super::negotiate_screen_document::ClientPlatform;
use super::ports::assignment_repository::{
    ExperimentAssignmentId, ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
    ExperimentAssignmentVariant,
};
use super::ports::experiment_configuration_repository::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use super::ports::onboarding_audit::{
    OnboardingAuditAssignmentId, OnboardingAuditCorrelationId, OnboardingAuditDocumentId,
    OnboardingAuditError,
};
use super::ports::timing_anchor::{
    TimingAnchorVerifier, VerifyTimingAnchorCommand, VerifyTimingAnchorError,
};
use crate::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId, SemanticId,
};

const MAXIMUM_APPLICATION_VERSION_CHARS: usize = 64;
const MAXIMUM_TIMING_TOKEN_BYTES: usize = 4096;
const MAXIMUM_VALIDATION_ISSUES: usize = 16;

/// Opaque client-generated event identity used as the ingestion idempotency key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct IngestedOnboardingEventId([u8; 16]);

impl IngestedOnboardingEventId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for IngestedOnboardingEventId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IngestedOnboardingEventId(REDACTED)")
    }
}

/// Opaque accepted-first language-set identity bound into completion events.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct IngestedLanguageSetId([u8; 16]);

impl IngestedLanguageSetId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for IngestedLanguageSetId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IngestedLanguageSetId(REDACTED)")
    }
}

/// Closed TypeSpec `preventedAction` for validation-error events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestedValidationPreventedAction {
    Advance,
    Save,
}

impl IngestedValidationPreventedAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Advance => "advance",
            Self::Save => "save",
        }
    }
}

/// Closed TypeSpec `ProfileValidationIssueCode` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IngestedValidationIssueCode {
    NativeLanguageRequired,
    LearningLanguageRequired,
    NativeLanguageIsTarget,
    TargetLanguageRequired,
    TargetLanguageLimitExceeded,
    DuplicateTargetLanguage,
    UnsupportedLanguage,
    WritingSystemRequired,
}

impl IngestedValidationIssueCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeLanguageRequired => "native_language_required",
            Self::LearningLanguageRequired => "learning_language_required",
            Self::NativeLanguageIsTarget => "native_language_is_target",
            Self::TargetLanguageRequired => "target_language_required",
            Self::TargetLanguageLimitExceeded => "target_language_limit_exceeded",
            Self::DuplicateTargetLanguage => "duplicate_target_language",
            Self::UnsupportedLanguage => "unsupported_language",
            Self::WritingSystemRequired => "writing_system_required",
        }
    }
}

/// Closed TypeSpec `OnboardingExitReason` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestedOnboardingExitReason {
    UserSelectedExit,
    UserClosedOnboarding,
    UserNavigatedAway,
}

impl IngestedOnboardingExitReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserSelectedExit => "user_selected_exit",
            Self::UserClosedOnboarding => "user_closed_onboarding",
            Self::UserNavigatedAway => "user_navigated_away",
        }
    }
}

/// Closed TypeSpec `SafeFallbackReason` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestedSafeFallbackReason {
    UnsupportedRequiredComponent,
    UnsupportedRequiredAction,
    DocumentIncompatible,
    DocumentExpired,
    CachedDocumentInvalid,
}

impl IngestedSafeFallbackReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedRequiredComponent => "unsupported_required_component",
            Self::UnsupportedRequiredAction => "unsupported_required_action",
            Self::DocumentIncompatible => "document_incompatible",
            Self::DocumentExpired => "document_expired",
            Self::CachedDocumentInvalid => "cached_document_invalid",
        }
    }
}

/// Closed TypeSpec `SynchronizationFailureCode` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestedSynchronizationFailureCode {
    AuthenticationRequired,
    TokenExpired,
    InvalidToken,
    IdentityNotMappable,
    ConsentRequired,
    AccountDisabled,
    AccountDeleted,
    AccountAccessUnavailable,
    EligibilityUnavailable,
    ResourceNotFound,
    LanguageSetVersionConflict,
    OperationIdentifierReused,
    OperationExpired,
    InputLimitExceeded,
    NativeLanguageRequired,
    LearningLanguageRequired,
    NativeLanguageIsTarget,
    TargetLanguageRequired,
    TargetLanguageLimitExceeded,
    DuplicateTargetLanguage,
    UnsupportedLanguage,
    WritingSystemRequired,
    RateLimitExceeded,
    AuthenticationUnavailable,
}

impl IngestedSynchronizationFailureCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthenticationRequired => "authentication_required",
            Self::TokenExpired => "token_expired",
            Self::InvalidToken => "invalid_token",
            Self::IdentityNotMappable => "identity_not_mappable",
            Self::ConsentRequired => "consent_required",
            Self::AccountDisabled => "account_disabled",
            Self::AccountDeleted => "account_deleted",
            Self::AccountAccessUnavailable => "account_access_unavailable",
            Self::EligibilityUnavailable => "eligibility_unavailable",
            Self::ResourceNotFound => "resource_not_found",
            Self::LanguageSetVersionConflict => "language_set_version_conflict",
            Self::OperationIdentifierReused => "operation_identifier_reused",
            Self::OperationExpired => "operation_expired",
            Self::InputLimitExceeded => "input_limit_exceeded",
            Self::NativeLanguageRequired => "native_language_required",
            Self::LearningLanguageRequired => "learning_language_required",
            Self::NativeLanguageIsTarget => "native_language_is_target",
            Self::TargetLanguageRequired => "target_language_required",
            Self::TargetLanguageLimitExceeded => "target_language_limit_exceeded",
            Self::DuplicateTargetLanguage => "duplicate_target_language",
            Self::UnsupportedLanguage => "unsupported_language",
            Self::WritingSystemRequired => "writing_system_required",
            Self::RateLimitExceeded => "rate_limit_exceeded",
            Self::AuthenticationUnavailable => "authentication_unavailable",
        }
    }
}

/// Assignment identity and variant copied from a client experiment context.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IngestedExperimentContext {
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
}

impl IngestedExperimentContext {
    #[must_use]
    pub const fn new(
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
    ) -> Self {
        Self {
            assignment_id,
            variant,
        }
    }

    #[must_use]
    pub const fn assignment_id(self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub const fn variant(self) -> ExperimentAssignmentVariant {
        self.variant
    }
}

impl fmt::Debug for IngestedExperimentContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IngestedExperimentContext")
            .field("experiment_id", &LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
            .field(
                "experiment_version",
                &LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
            )
            .field("assignment_id", &"REDACTED")
            .field("variant", &self.variant)
            .finish()
    }
}

/// Server-known issued-document bindings for timing-anchor verification.
///
/// Client event fields are never authority for [`AccountBindingId`] (ADR-0007).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IssuedDocumentTimingContext {
    account_binding_id: AccountBindingId,
    document_expires_at: ServerInstant,
    allowlist_version: u32,
}

impl IssuedDocumentTimingContext {
    #[must_use]
    pub const fn new(
        account_binding_id: AccountBindingId,
        document_expires_at: ServerInstant,
        allowlist_version: u32,
    ) -> Self {
        Self {
            account_binding_id,
            document_expires_at,
            allowlist_version,
        }
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn document_expires_at(self) -> ServerInstant {
        self.document_expires_at
    }

    #[must_use]
    pub const fn allowlist_version(self) -> u32 {
        self.allowlist_version
    }
}

impl fmt::Debug for IssuedDocumentTimingContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedDocumentTimingContext")
            .field("account_binding_id", &"REDACTED")
            .field("document_expires_at", &self.document_expires_at)
            .field("allowlist_version", &self.allowlist_version)
            .finish()
    }
}

/// Shared v1 envelope fields required on every client event (FR-EXP-010).
#[derive(Clone, PartialEq, Eq)]
pub struct IngestedEventEnvelope {
    event_id: IngestedOnboardingEventId,
    schema_version: SchemaVersion,
    occurred_at: ServerInstant,
    session_id: OnboardingSessionId,
    platform: ClientPlatform,
    application_version: Box<str>,
    document_id: ScreenDocumentId,
    correlation_id: CorrelationId,
}

impl IngestedEventEnvelope {
    /// Accept `application_version` of 1..=64 Unicode scalars with no ASCII controls.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        event_id: IngestedOnboardingEventId,
        schema_version: SchemaVersion,
        occurred_at: ServerInstant,
        session_id: OnboardingSessionId,
        platform: ClientPlatform,
        application_version: impl Into<String>,
        document_id: ScreenDocumentId,
        correlation_id: CorrelationId,
    ) -> Result<Self, IngestOnboardingEventError> {
        let application_version = application_version.into();
        let chars = application_version.chars().count();
        if !(1..=MAXIMUM_APPLICATION_VERSION_CHARS).contains(&chars)
            || application_version
                .bytes()
                .any(|byte| byte.is_ascii_control())
        {
            return Err(IngestOnboardingEventError::InvalidInput);
        }
        Ok(Self {
            event_id,
            schema_version,
            occurred_at,
            session_id,
            platform,
            application_version: application_version.into_boxed_str(),
            document_id,
            correlation_id,
        })
    }

    #[must_use]
    pub const fn event_id(&self) -> IngestedOnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub const fn session_id(&self) -> OnboardingSessionId {
        self.session_id
    }

    #[must_use]
    pub const fn platform(&self) -> ClientPlatform {
        self.platform
    }

    #[must_use]
    pub fn application_version(&self) -> &str {
        &self.application_version
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }
}

impl fmt::Debug for IngestedEventEnvelope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IngestedEventEnvelope")
            .field("event_id", &"REDACTED")
            .field("schema_version", &self.schema_version)
            .field("occurred_at", &self.occurred_at)
            .field("session_id", &"REDACTED")
            .field("platform", &self.platform)
            .field("application_version", &self.application_version)
            .field("document_id", &"REDACTED")
            .field("correlation_id", &"REDACTED")
            .finish()
    }
}

/// TypeSpec-aligned render timing: bounded elapsed or clock discontinuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestedTimingEvidence {
    Elapsed { milliseconds: u32 },
    ClockDiscontinuity,
}

impl IngestedTimingEvidence {
    fn as_classification(self) -> ExposureTimingEvidence {
        match self {
            Self::Elapsed { milliseconds } => ExposureTimingEvidence::Elapsed { milliseconds },
            Self::ClockDiscontinuity => ExposureTimingEvidence::ClockDiscontinuity,
        }
    }
}

/// Closed type-specific body for the seven v1 event variants.
#[derive(Clone, PartialEq, Eq)]
pub enum IngestedOnboardingEventBody {
    OnboardingStarted {
        operation_id: OperationId,
        experiment: Option<IngestedExperimentContext>,
    },
    ExperimentVariantRendered {
        operation_id: OperationId,
        experiment: IngestedExperimentContext,
        timing: IngestedTimingEvidence,
        anchor_id: [u8; 16],
        timing_token: Box<str>,
        issued_document: IssuedDocumentTimingContext,
    },
    ValidationError {
        operation_id: OperationId,
        prevented_action: IngestedValidationPreventedAction,
        issue_codes: Vec<IngestedValidationIssueCode>,
        experiment: Option<IngestedExperimentContext>,
    },
    OnboardingCompleted {
        operation_id: OperationId,
        language_set_id: IngestedLanguageSetId,
        language_set_version: u32,
        experiment: Option<IngestedExperimentContext>,
    },
    OnboardingExited {
        operation_id: OperationId,
        reason: IngestedOnboardingExitReason,
        experiment: Option<IngestedExperimentContext>,
    },
    SafeFallbackRendered {
        operation_id: Option<OperationId>,
        reason: IngestedSafeFallbackReason,
        failed_section_id: Option<SemanticId>,
        experiment: Option<IngestedExperimentContext>,
    },
    SynchronizationFailed {
        operation_id: OperationId,
        result_code: IngestedSynchronizationFailureCode,
        retryable: bool,
        attempt_number: u8,
        experiment: Option<IngestedExperimentContext>,
    },
}

impl IngestedOnboardingEventBody {
    /// TypeSpec `eventType` token for the variant.
    #[must_use]
    pub const fn event_type_token(&self) -> &'static str {
        match self {
            Self::OnboardingStarted { .. } => "onboarding_started",
            Self::ExperimentVariantRendered { .. } => "experiment_variant_rendered",
            Self::ValidationError { .. } => "validation_error",
            Self::OnboardingCompleted { .. } => "onboarding_completed",
            Self::OnboardingExited { .. } => "onboarding_exited",
            Self::SafeFallbackRendered { .. } => "safe_fallback_rendered",
            Self::SynchronizationFailed { .. } => "synchronization_failed",
        }
    }

    #[must_use]
    pub const fn operation_id(&self) -> Option<OperationId> {
        match self {
            Self::OnboardingStarted { operation_id, .. }
            | Self::ExperimentVariantRendered { operation_id, .. }
            | Self::ValidationError { operation_id, .. }
            | Self::OnboardingCompleted { operation_id, .. }
            | Self::OnboardingExited { operation_id, .. }
            | Self::SynchronizationFailed { operation_id, .. } => Some(*operation_id),
            Self::SafeFallbackRendered { operation_id, .. } => *operation_id,
        }
    }

    #[must_use]
    pub const fn experiment(&self) -> Option<IngestedExperimentContext> {
        match self {
            Self::OnboardingStarted { experiment, .. }
            | Self::ValidationError { experiment, .. }
            | Self::OnboardingCompleted { experiment, .. }
            | Self::OnboardingExited { experiment, .. }
            | Self::SafeFallbackRendered { experiment, .. }
            | Self::SynchronizationFailed { experiment, .. } => *experiment,
            Self::ExperimentVariantRendered { experiment, .. } => Some(*experiment),
        }
    }
}

impl fmt::Debug for IngestedOnboardingEventBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OnboardingStarted { experiment, .. } => formatter
                .debug_struct("OnboardingStarted")
                .field("operation_id", &"REDACTED")
                .field("experiment", experiment)
                .finish(),
            Self::ExperimentVariantRendered {
                experiment,
                timing,
                issued_document,
                ..
            } => formatter
                .debug_struct("ExperimentVariantRendered")
                .field("operation_id", &"REDACTED")
                .field("experiment", experiment)
                .field("timing", timing)
                .field("anchor_id", &"REDACTED")
                .field("timing_token", &"REDACTED")
                .field("issued_document", issued_document)
                .finish(),
            Self::ValidationError {
                prevented_action,
                issue_codes,
                experiment,
                ..
            } => formatter
                .debug_struct("ValidationError")
                .field("operation_id", &"REDACTED")
                .field("prevented_action", prevented_action)
                .field("issue_count", &issue_codes.len())
                .field("experiment", experiment)
                .finish(),
            Self::OnboardingCompleted {
                language_set_version,
                experiment,
                ..
            } => formatter
                .debug_struct("OnboardingCompleted")
                .field("operation_id", &"REDACTED")
                .field("language_set_id", &"REDACTED")
                .field("language_set_version", language_set_version)
                .field("experiment", experiment)
                .finish(),
            Self::OnboardingExited {
                reason, experiment, ..
            } => formatter
                .debug_struct("OnboardingExited")
                .field("operation_id", &"REDACTED")
                .field("reason", reason)
                .field("experiment", experiment)
                .finish(),
            Self::SafeFallbackRendered {
                operation_id,
                reason,
                failed_section_id,
                experiment,
            } => formatter
                .debug_struct("SafeFallbackRendered")
                .field("operation_id", &operation_id.map(|_| "REDACTED"))
                .field("reason", reason)
                .field("failed_section_id", failed_section_id)
                .field("experiment", experiment)
                .finish(),
            Self::SynchronizationFailed {
                result_code,
                retryable,
                attempt_number,
                experiment,
                ..
            } => formatter
                .debug_struct("SynchronizationFailed")
                .field("operation_id", &"REDACTED")
                .field("result_code", result_code)
                .field("retryable", retryable)
                .field("attempt_number", attempt_number)
                .field("experiment", experiment)
                .finish(),
        }
    }
}

/// Owner-authenticated ingestion command for one typed client event.
#[derive(Clone, PartialEq, Eq)]
pub struct IngestOnboardingEventCommand {
    product_user_id: ProductUserId,
    envelope: IngestedEventEnvelope,
    body: IngestedOnboardingEventBody,
}

impl IngestOnboardingEventCommand {
    pub fn new(
        product_user_id: ProductUserId,
        envelope: IngestedEventEnvelope,
        body: IngestedOnboardingEventBody,
    ) -> Result<Self, IngestOnboardingEventError> {
        validate_body(&body)?;
        Ok(Self {
            product_user_id,
            envelope,
            body,
        })
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub fn envelope(&self) -> &IngestedEventEnvelope {
        &self.envelope
    }

    #[must_use]
    pub fn body(&self) -> &IngestedOnboardingEventBody {
        &self.body
    }

    #[must_use]
    pub const fn event_id(&self) -> IngestedOnboardingEventId {
        self.envelope.event_id
    }
}

impl fmt::Debug for IngestOnboardingEventCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IngestOnboardingEventCommand")
            .field("product_user_id", &"REDACTED")
            .field("envelope", &self.envelope)
            .field("body", &self.body)
            .finish()
    }
}

/// Public ingestion result returned to composition after persist or exact retry.
///
/// TypeSpec `OnboardingEventIngestionResult` fields (`eventId`, `receivedAt`,
/// `canonicalExposureAt`, and diagnostic `reason`) are preserved so HTTP adapters
/// can emit the v1 body without inventing receipt time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IngestOnboardingEventOutcome {
    Recorded {
        event_id: IngestedOnboardingEventId,
        received_at: ServerInstant,
    },
    Counted {
        event_id: IngestedOnboardingEventId,
        received_at: ServerInstant,
        canonical_exposure_at: ServerInstant,
    },
    DiagnosticOnly {
        event_id: IngestedOnboardingEventId,
        received_at: ServerInstant,
        reason: OnboardingTimingRejection,
    },
}

impl fmt::Debug for IngestOnboardingEventOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Recorded { received_at, .. } => formatter
                .debug_struct("Recorded")
                .field("event_id", &"REDACTED")
                .field("received_at", received_at)
                .finish(),
            Self::Counted {
                received_at,
                canonical_exposure_at,
                ..
            } => formatter
                .debug_struct("Counted")
                .field("event_id", &"REDACTED")
                .field("received_at", received_at)
                .field("canonical_exposure_at", canonical_exposure_at)
                .finish(),
            Self::DiagnosticOnly {
                received_at,
                reason,
                ..
            } => formatter
                .debug_struct("DiagnosticOnly")
                .field("event_id", &"REDACTED")
                .field("received_at", received_at)
                .field("reason", reason)
                .finish(),
        }
    }
}

/// Fail-closed ingestion errors. Storage, tokens, and owner details are never exposed.
#[derive(Clone, Copy, PartialEq, Eq, Error)]
pub enum IngestOnboardingEventError {
    #[error("onboarding event ingestion is unavailable")]
    Unavailable,
    #[error("onboarding event input is invalid")]
    InvalidInput,
    #[error("account access is unavailable")]
    AccountAccessUnavailable,
    #[error("onboarding event identifier was reused")]
    EventIdentifierReused {
        event_id: IngestedOnboardingEventId,
        received_at: ServerInstant,
        first_result: OnboardingEventResultKind,
    },
}

impl fmt::Debug for IngestOnboardingEventError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("Unavailable"),
            Self::InvalidInput => formatter.write_str("InvalidInput"),
            Self::AccountAccessUnavailable => formatter.write_str("AccountAccessUnavailable"),
            Self::EventIdentifierReused {
                received_at,
                first_result,
                ..
            } => formatter
                .debug_struct("EventIdentifierReused")
                .field("event_id", &"REDACTED")
                .field("received_at", received_at)
                .field("first_result", first_result)
                .finish(),
        }
    }
}

/// Timing mode stored with a counted first-use exposure (FR-EXP-016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountedExposureTimingMode {
    OnlineReceived,
    OfflineAnchored,
}

impl CountedExposureTimingMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnlineReceived => "online_received",
            Self::OfflineAnchored => "offline_anchored",
        }
    }
}

/// Classified persist command: typed event plus the first-use ingestion result.
#[derive(Clone, PartialEq, Eq)]
pub struct ClassifiedOnboardingEventPersist {
    command: IngestOnboardingEventCommand,
    result: PersistedOnboardingEventResult,
    received_at: ServerInstant,
}

impl ClassifiedOnboardingEventPersist {
    #[must_use]
    pub fn new(
        command: IngestOnboardingEventCommand,
        result: PersistedOnboardingEventResult,
        received_at: ServerInstant,
    ) -> Self {
        Self {
            command,
            result,
            received_at,
        }
    }

    #[must_use]
    pub fn command(&self) -> &IngestOnboardingEventCommand {
        &self.command
    }

    #[must_use]
    pub const fn result(&self) -> PersistedOnboardingEventResult {
        self.result
    }

    #[must_use]
    pub const fn received_at(&self) -> ServerInstant {
        self.received_at
    }
}

impl fmt::Debug for ClassifiedOnboardingEventPersist {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClassifiedOnboardingEventPersist")
            .field("command", &self.command)
            .field("result", &self.result)
            .field("received_at", &self.received_at)
            .finish()
    }
}

/// First immutable ingestion result persisted with the event row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistedOnboardingEventResult {
    Recorded,
    Counted {
        canonical_exposure_at: ServerInstant,
        timing_mode: CountedExposureTimingMode,
    },
    DiagnosticOnly {
        reason: OnboardingTimingRejection,
    },
}

impl PersistedOnboardingEventResult {
    #[must_use]
    pub const fn kind(self) -> OnboardingEventResultKind {
        match self {
            Self::Recorded => OnboardingEventResultKind::Recorded,
            Self::Counted { .. } => OnboardingEventResultKind::Counted,
            Self::DiagnosticOnly { .. } => OnboardingEventResultKind::DiagnosticOnly,
        }
    }
}

/// Stored event identity, owner, first result, and receipt time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PersistedOnboardingEvent {
    event_id: IngestedOnboardingEventId,
    product_user_id: ProductUserId,
    result: PersistedOnboardingEventResult,
    received_at: ServerInstant,
    assignment_id: Option<OnboardingAuditAssignmentId>,
}

impl PersistedOnboardingEvent {
    #[must_use]
    pub fn new(
        event_id: IngestedOnboardingEventId,
        product_user_id: ProductUserId,
        result: PersistedOnboardingEventResult,
        received_at: ServerInstant,
        assignment_id: Option<OnboardingAuditAssignmentId>,
    ) -> Self {
        Self {
            event_id,
            product_user_id,
            result,
            received_at,
            assignment_id,
        }
    }

    #[must_use]
    pub const fn event_id(self) -> IngestedOnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn result(self) -> PersistedOnboardingEventResult {
        self.result
    }

    #[must_use]
    pub const fn received_at(self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub const fn assignment_id(self) -> Option<OnboardingAuditAssignmentId> {
        self.assignment_id
    }
}

impl fmt::Debug for PersistedOnboardingEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistedOnboardingEvent")
            .field("event_id", &"REDACTED")
            .field("product_user_id", &"REDACTED")
            .field("result", &self.result)
            .field("received_at", &self.received_at)
            .field("assignment_id", &self.assignment_id)
            .finish()
    }
}

/// Persistence outcome for one classified ingest attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestOnboardingEventPersistOutcome {
    Inserted(PersistedOnboardingEvent),
    ExactRetry(PersistedOnboardingEvent),
    IdentifierReused { stored: PersistedOnboardingEvent },
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OnboardingEventIngestionRepositoryError {
    #[error("onboarding event ingestion repository unavailable")]
    Unavailable,
    #[error("stored onboarding event is invalid")]
    CorruptStoredState,
    #[error("onboarding event persistence conflict")]
    Conflict,
    #[error("onboarding event input is invalid")]
    InvalidInput,
    #[error("onboarding event was not found")]
    NotFound,
}

/// Persistence boundary for typed events, digest replay, and counted-exposure pairing.
#[async_trait]
pub trait OnboardingEventIngestionRepository: Send + Sync {
    /// Authoritative server receipt instant for the next first insertion (ADR-0005).
    async fn receipt_instant(
        &self,
    ) -> Result<ServerInstant, OnboardingEventIngestionRepositoryError>;

    /// Whether this owner already has a counted first-use exposure (FR-EXP-008).
    async fn has_counted_exposure(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<bool, OnboardingEventIngestionRepositoryError>;

    /// Insert, exact-retry, or reject changed-payload reuse for one classified event.
    async fn ingest(
        &self,
        command: ClassifiedOnboardingEventPersist,
    ) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError>;
}

/// Coordinates first-use classification, persist, and event-reuse audit.
#[derive(Clone)]
pub struct IngestOnboardingEvent {
    events: Arc<dyn OnboardingEventIngestionRepository>,
    assignments: Arc<dyn ExperimentAssignmentRepository>,
    verifier: Arc<dyn TimingAnchorVerifier>,
    audit_policy: OnboardingAuditPolicy,
}

impl IngestOnboardingEvent {
    #[must_use]
    pub fn new(
        events: Arc<dyn OnboardingEventIngestionRepository>,
        assignments: Arc<dyn ExperimentAssignmentRepository>,
        verifier: Arc<dyn TimingAnchorVerifier>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            events,
            assignments,
            verifier,
            audit_policy,
        }
    }

    /// Classify first-use exposure, persist the typed event, and map the stored result.
    #[must_use = "ingestion success or failure must be handled"]
    pub async fn ingest(
        &self,
        command: IngestOnboardingEventCommand,
    ) -> Result<IngestOnboardingEventOutcome, IngestOnboardingEventError> {
        let received_at = self
            .events
            .receipt_instant()
            .await
            .map_err(map_exposure_lookup_error)?;
        let result = self.classify_first_use(&command, received_at).await?;
        let document_id =
            OnboardingAuditDocumentId::from_bytes(command.envelope().document_id().as_bytes());
        let correlation_id = OnboardingAuditCorrelationId::from_bytes(
            command.envelope().correlation_id().as_bytes(),
        );
        let product_user_id = command.product_user_id();
        let event_id = command.event_id();
        let classified = ClassifiedOnboardingEventPersist::new(command, result, received_at);
        match self.events.ingest(classified).await {
            Ok(
                IngestOnboardingEventPersistOutcome::Inserted(stored)
                | IngestOnboardingEventPersistOutcome::ExactRetry(stored),
            ) => Ok(map_stored_outcome(&stored)),
            Ok(IngestOnboardingEventPersistOutcome::IdentifierReused { stored }) => {
                self.audit_policy
                    .record_event_reuse(
                        product_user_id,
                        Some(document_id),
                        stored.assignment_id(),
                        Some(correlation_id),
                        stored.result().kind(),
                    )
                    .await
                    .map_err(map_audit_error)?;
                Err(IngestOnboardingEventError::EventIdentifierReused {
                    event_id,
                    received_at: stored.received_at(),
                    first_result: stored.result().kind(),
                })
            }
            Err(OnboardingEventIngestionRepositoryError::NotFound) => {
                Err(IngestOnboardingEventError::AccountAccessUnavailable)
            }
            Err(OnboardingEventIngestionRepositoryError::InvalidInput) => {
                Err(IngestOnboardingEventError::InvalidInput)
            }
            Err(OnboardingEventIngestionRepositoryError::Unavailable)
            | Err(OnboardingEventIngestionRepositoryError::CorruptStoredState)
            | Err(OnboardingEventIngestionRepositoryError::Conflict) => {
                Err(IngestOnboardingEventError::Unavailable)
            }
        }
    }

    async fn classify_first_use(
        &self,
        command: &IngestOnboardingEventCommand,
        received_at: ServerInstant,
    ) -> Result<PersistedOnboardingEventResult, IngestOnboardingEventError> {
        let IngestedOnboardingEventBody::ExperimentVariantRendered {
            experiment,
            timing,
            anchor_id,
            timing_token,
            issued_document,
            ..
        } = command.body()
        else {
            return Ok(PersistedOnboardingEventResult::Recorded);
        };

        let already_counted = self
            .events
            .has_counted_exposure(command.product_user_id())
            .await
            .map_err(map_exposure_lookup_error)?;
        if already_counted {
            return Ok(PersistedOnboardingEventResult::Recorded);
        }

        let assignment = self
            .assignments
            .load_language_profile_onboarding_assignment(command.product_user_id())
            .await
            .map_err(map_assignment_repository_error)?;
        let Some(assignment) = assignment else {
            return Ok(PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::AssignmentNotFound,
            });
        };
        if assignment.assignment_id != experiment.assignment_id()
            || assignment.variant != experiment.variant()
        {
            return Ok(PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::VariantMismatch,
            });
        }

        let verify_command = VerifyTimingAnchorCommand::new(
            timing_token.clone(),
            command.envelope().document_id(),
            issued_document.account_binding_id(),
            command.envelope().session_id(),
            command.envelope().correlation_id(),
            experiment.assignment_id(),
            experiment.variant(),
            issued_document.document_expires_at(),
            command.envelope().schema_version().clone(),
            issued_document.allowlist_version(),
        );
        let outcome = self
            .verifier
            .verify(&verify_command)
            .map_err(map_verify_error)?;
        Ok(map_classified_exposure(
            classify_exposure_from_verification(
                outcome,
                *anchor_id,
                timing.as_classification(),
                received_at,
            ),
        ))
    }
}

fn validate_body(body: &IngestedOnboardingEventBody) -> Result<(), IngestOnboardingEventError> {
    match body {
        IngestedOnboardingEventBody::ExperimentVariantRendered {
            timing_token,
            issued_document,
            ..
        } => {
            if timing_token.is_empty() || timing_token.len() > MAXIMUM_TIMING_TOKEN_BYTES {
                return Err(IngestOnboardingEventError::InvalidInput);
            }
            if issued_document.allowlist_version() == 0 {
                return Err(IngestOnboardingEventError::InvalidInput);
            }
        }
        IngestedOnboardingEventBody::ValidationError { issue_codes, .. } => {
            if issue_codes.is_empty() || issue_codes.len() > MAXIMUM_VALIDATION_ISSUES {
                return Err(IngestOnboardingEventError::InvalidInput);
            }
            let mut seen = issue_codes.clone();
            seen.sort_unstable();
            seen.dedup();
            if seen.len() != issue_codes.len() {
                return Err(IngestOnboardingEventError::InvalidInput);
            }
        }
        IngestedOnboardingEventBody::SynchronizationFailed { attempt_number, .. } => {
            if *attempt_number == 0 {
                return Err(IngestOnboardingEventError::InvalidInput);
            }
        }
        IngestedOnboardingEventBody::OnboardingStarted { .. }
        | IngestedOnboardingEventBody::OnboardingCompleted { .. }
        | IngestedOnboardingEventBody::OnboardingExited { .. }
        | IngestedOnboardingEventBody::SafeFallbackRendered { .. } => {}
    }
    Ok(())
}

fn map_stored_outcome(stored: &PersistedOnboardingEvent) -> IngestOnboardingEventOutcome {
    match stored.result() {
        PersistedOnboardingEventResult::Recorded => IngestOnboardingEventOutcome::Recorded {
            event_id: stored.event_id(),
            received_at: stored.received_at(),
        },
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            ..
        } => IngestOnboardingEventOutcome::Counted {
            event_id: stored.event_id(),
            received_at: stored.received_at(),
            canonical_exposure_at,
        },
        PersistedOnboardingEventResult::DiagnosticOnly { reason } => {
            IngestOnboardingEventOutcome::DiagnosticOnly {
                event_id: stored.event_id(),
                received_at: stored.received_at(),
                reason,
            }
        }
    }
}

fn map_classified_exposure(classified: ClassifiedExposure) -> PersistedOnboardingEventResult {
    match classified {
        ClassifiedExposure::Counted {
            canonical_exposure_at,
            timing_mode,
        } => PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            timing_mode,
        },
        ClassifiedExposure::DiagnosticOnly { reason } => {
            PersistedOnboardingEventResult::DiagnosticOnly { reason }
        }
    }
}

fn map_exposure_lookup_error(
    error: OnboardingEventIngestionRepositoryError,
) -> IngestOnboardingEventError {
    match error {
        OnboardingEventIngestionRepositoryError::InvalidInput => {
            IngestOnboardingEventError::InvalidInput
        }
        OnboardingEventIngestionRepositoryError::Unavailable
        | OnboardingEventIngestionRepositoryError::CorruptStoredState
        | OnboardingEventIngestionRepositoryError::Conflict
        | OnboardingEventIngestionRepositoryError::NotFound => {
            IngestOnboardingEventError::Unavailable
        }
    }
}

fn map_assignment_repository_error(
    _error: ExperimentAssignmentRepositoryError,
) -> IngestOnboardingEventError {
    IngestOnboardingEventError::Unavailable
}

fn map_verify_error(_error: VerifyTimingAnchorError) -> IngestOnboardingEventError {
    IngestOnboardingEventError::Unavailable
}

fn map_audit_error(error: OnboardingAuditError) -> IngestOnboardingEventError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            IngestOnboardingEventError::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::ports::TimingAnchorDiagnostic;
    use crate::application::ports::TimingAnchorVerifyOutcome;
    use crate::application::ports::assignment_repository::{
        EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
        PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
    };
    use crate::application::ports::experiment_configuration_repository::{
        AssignmentRuleVersion, LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion,
    };
    use crate::application::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
    };

    const NOW_MICROS: i64 = 1_700_000_000_000_000;
    const RECEIPT_MICROS: i64 = NOW_MICROS + 500_000;
    const DAY_MICROS: i64 = 86_400_000_000;
    const SECRET_TOKEN: &str = "header.payload.secret-signature";

    struct MemoryEvents {
        rows: Mutex<HashMap<[u8; 16], (IngestOnboardingEventCommand, PersistedOnboardingEvent)>>,
        counted: Mutex<HashSet<[u8; 16]>>,
    }

    impl MemoryEvents {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                counted: Mutex::new(HashSet::new()),
            })
        }

        fn stored(&self, event_id: IngestedOnboardingEventId) -> PersistedOnboardingEvent {
            self.rows
                .lock()
                .expect("rows")
                .get(&event_id.as_bytes())
                .expect("stored event")
                .1
        }
    }

    #[async_trait]
    impl OnboardingEventIngestionRepository for MemoryEvents {
        async fn receipt_instant(
            &self,
        ) -> Result<ServerInstant, OnboardingEventIngestionRepositoryError> {
            Ok(ServerInstant::from_unix_micros(RECEIPT_MICROS))
        }

        async fn has_counted_exposure(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<bool, OnboardingEventIngestionRepositoryError> {
            Ok(self
                .counted
                .lock()
                .expect("counted")
                .contains(product_user_id.as_bytes()))
        }

        async fn ingest(
            &self,
            command: ClassifiedOnboardingEventPersist,
        ) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError>
        {
            let event_id = command.command().event_id().as_bytes();
            let owner = command.command().product_user_id();
            let mut rows = self.rows.lock().expect("rows");
            if let Some((stored_command, stored)) = rows.get(&event_id) {
                if stored_command.product_user_id() != owner {
                    return Err(OnboardingEventIngestionRepositoryError::NotFound);
                }
                if stored_command == command.command() {
                    return Ok(IngestOnboardingEventPersistOutcome::ExactRetry(*stored));
                }
                return Ok(IngestOnboardingEventPersistOutcome::IdentifierReused {
                    stored: *stored,
                });
            }
            let stored = PersistedOnboardingEvent::new(
                command.command().event_id(),
                owner,
                command.result(),
                command.received_at(),
                command.command().body().experiment().map(|context| {
                    OnboardingAuditAssignmentId::from_bytes(context.assignment_id().as_bytes())
                }),
            );
            if matches!(
                command.result(),
                PersistedOnboardingEventResult::Counted { .. }
            ) {
                self.counted
                    .lock()
                    .expect("counted")
                    .insert(*owner.as_bytes());
            }
            rows.insert(event_id, (command.command().clone(), stored));
            Ok(IngestOnboardingEventPersistOutcome::Inserted(stored))
        }
    }

    struct MemoryAssignments {
        rows: Mutex<HashMap<[u8; 16], ExperimentAssignment>>,
    }

    impl MemoryAssignments {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
            })
        }

        fn insert(&self, assignment: ExperimentAssignment) {
            self.rows
                .lock()
                .expect("rows")
                .insert(*assignment.product_user_id.as_bytes(), assignment);
        }
    }

    #[async_trait]
    impl ExperimentAssignmentRepository for MemoryAssignments {
        async fn load_language_profile_onboarding_assignment(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
            Ok(self
                .rows
                .lock()
                .expect("rows")
                .get(product_user_id.as_bytes())
                .cloned())
        }

        async fn persist_language_profile_onboarding_assignment(
            &self,
            _command: PersistExperimentAssignment,
        ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError>
        {
            Err(ExperimentAssignmentRepositoryError::Unavailable)
        }
    }

    struct MemoryVerifier {
        outcome: Mutex<Option<TimingAnchorVerifyOutcome>>,
        calls: Mutex<u32>,
    }

    impl MemoryVerifier {
        fn unused() -> Arc<Self> {
            Arc::new(Self {
                outcome: Mutex::new(None),
                calls: Mutex::new(0),
            })
        }

        fn with(outcome: TimingAnchorVerifyOutcome) -> Arc<Self> {
            Arc::new(Self {
                outcome: Mutex::new(Some(outcome)),
                calls: Mutex::new(0),
            })
        }

        fn calls(&self) -> u32 {
            *self.calls.lock().expect("calls")
        }
    }

    impl TimingAnchorVerifier for MemoryVerifier {
        fn verify(
            &self,
            _command: &VerifyTimingAnchorCommand,
        ) -> Result<TimingAnchorVerifyOutcome, VerifyTimingAnchorError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(self
                .outcome
                .lock()
                .expect("outcome")
                .expect("timing-anchor verifier should not be called"))
        }
    }

    struct RecordingAudit {
        records: Mutex<Vec<AppendOnboardingAuditRecord>>,
    }

    impl RecordingAudit {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                records: Mutex::new(Vec::new()),
            })
        }
    }

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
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

    fn owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x11))
    }

    fn other_owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x12))
    }

    fn event_id(seed: u8) -> IngestedOnboardingEventId {
        IngestedOnboardingEventId::from_bytes(uuid_bytes(seed))
    }

    fn operation() -> OperationId {
        OperationId::from_bytes(uuid_bytes(0x31))
    }

    fn assignment_id() -> ExperimentAssignmentId {
        ExperimentAssignmentId::from_bytes(uuid_bytes(0x51))
    }

    fn experiment(variant: ExperimentAssignmentVariant) -> IngestedExperimentContext {
        IngestedExperimentContext::new(assignment_id(), variant)
    }

    fn binding() -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x61)).expect("binding")
    }

    fn issued_document() -> IssuedDocumentTimingContext {
        IssuedDocumentTimingContext::new(
            binding(),
            ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000),
            1,
        )
    }

    fn envelope(seed: u8) -> IngestedEventEnvelope {
        IngestedEventEnvelope::new(
            event_id(seed),
            SchemaVersion::new("1").expect("schema"),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ClientPlatform::Web,
            "1.0.0",
            ScreenDocumentId::from_bytes(uuid_bytes(0x42)),
            CorrelationId::from_bytes(uuid_bytes(0x43)),
        )
        .expect("envelope")
    }

    fn command(
        owner: ProductUserId,
        envelope: IngestedEventEnvelope,
        body: IngestedOnboardingEventBody,
    ) -> IngestOnboardingEventCommand {
        IngestOnboardingEventCommand::new(owner, envelope, body).expect("command")
    }

    fn started_body() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::OnboardingStarted {
            operation_id: operation(),
            experiment: None,
        }
    }

    fn validation_body(codes: Vec<IngestedValidationIssueCode>) -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::ValidationError {
            operation_id: operation(),
            prevented_action: IngestedValidationPreventedAction::Advance,
            issue_codes: codes,
            experiment: None,
        }
    }

    fn completed_body() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::OnboardingCompleted {
            operation_id: operation(),
            language_set_id: IngestedLanguageSetId::from_bytes(uuid_bytes(0x81)),
            language_set_version: 1,
            experiment: None,
        }
    }

    fn exited_body() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::OnboardingExited {
            operation_id: operation(),
            reason: IngestedOnboardingExitReason::UserSelectedExit,
            experiment: None,
        }
    }

    fn fallback_body() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::SafeFallbackRendered {
            operation_id: None,
            reason: IngestedSafeFallbackReason::DocumentIncompatible,
            failed_section_id: Some(SemanticId::new("role_explanation").expect("section")),
            experiment: None,
        }
    }

    fn sync_failed_body() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::SynchronizationFailed {
            operation_id: operation(),
            result_code: IngestedSynchronizationFailureCode::RateLimitExceeded,
            retryable: true,
            attempt_number: 1,
            experiment: None,
        }
    }

    fn rendered_body(anchor_id: [u8; 16]) -> IngestedOnboardingEventBody {
        rendered_body_with_elapsed(anchor_id, 120)
    }

    fn rendered_body_with_elapsed(
        anchor_id: [u8; 16],
        elapsed_milliseconds: u32,
    ) -> IngestedOnboardingEventBody {
        rendered_body_with_timing(
            anchor_id,
            IngestedTimingEvidence::Elapsed {
                milliseconds: elapsed_milliseconds,
            },
        )
    }

    fn rendered_body_clock_discontinuity(anchor_id: [u8; 16]) -> IngestedOnboardingEventBody {
        rendered_body_with_timing(anchor_id, IngestedTimingEvidence::ClockDiscontinuity)
    }

    fn rendered_body_with_timing(
        anchor_id: [u8; 16],
        timing: IngestedTimingEvidence,
    ) -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::ExperimentVariantRendered {
            operation_id: operation(),
            experiment: experiment(ExperimentAssignmentVariant::Compact),
            timing,
            anchor_id,
            timing_token: SECRET_TOKEN.into(),
            issued_document: issued_document(),
        }
    }

    fn verified_outcome(anchor: [u8; 16]) -> TimingAnchorVerifyOutcome {
        TimingAnchorVerifyOutcome::Verified {
            anchor_id: anchor,
            anchored_at: ServerInstant::from_unix_micros(NOW_MICROS),
            document_expires_at: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000),
            evidence_deadline: ServerInstant::from_unix_micros(
                NOW_MICROS + 1_000_000 + 7 * DAY_MICROS,
            ),
        }
    }

    fn delayed_offline_verified_outcome(anchor: [u8; 16]) -> TimingAnchorVerifyOutcome {
        TimingAnchorVerifyOutcome::Verified {
            anchor_id: anchor,
            anchored_at: ServerInstant::from_unix_micros(NOW_MICROS - DAY_MICROS),
            document_expires_at: ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + DAY_MICROS,
            ),
            evidence_deadline: ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + DAY_MICROS + 7 * DAY_MICROS,
            ),
        }
    }

    fn sticky_assignment(variant: ExperimentAssignmentVariant) -> ExperimentAssignment {
        ExperimentAssignment::new(
            assignment_id(),
            owner(),
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            variant,
            ExperimentAssignmentBucket::try_from_stored(0).expect("bucket"),
            AssignmentRuleVersion::try_from_stored("layout-v1").expect("rule"),
            EligibilityPolicyVersion::try_from_stored("adult-confirmed-v1").expect("eligibility"),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory ingest future unexpectedly pending"),
        }
    }

    fn service(
        events: Arc<MemoryEvents>,
        assignments: Arc<MemoryAssignments>,
        verifier: Arc<MemoryVerifier>,
        audit: Arc<RecordingAudit>,
    ) -> IngestOnboardingEvent {
        IngestOnboardingEvent::new(
            events,
            assignments,
            verifier,
            OnboardingAuditPolicy::new(audit, "onboarding-audit-v1").expect("policy"),
        )
    }

    fn ingest(
        events: Arc<MemoryEvents>,
        assignments: Arc<MemoryAssignments>,
        verifier: Arc<MemoryVerifier>,
        audit: Arc<RecordingAudit>,
        command: IngestOnboardingEventCommand,
    ) -> Result<IngestOnboardingEventOutcome, IngestOnboardingEventError> {
        ready(service(events, assignments, verifier, audit).ingest(command))
    }

    fn receipt() -> ServerInstant {
        ServerInstant::from_unix_micros(RECEIPT_MICROS)
    }

    fn assert_recorded(outcome: IngestOnboardingEventOutcome, seed: u8) {
        assert_eq!(
            outcome,
            IngestOnboardingEventOutcome::Recorded {
                event_id: event_id(seed),
                received_at: receipt(),
            }
        );
    }

    fn assert_counted(outcome: IngestOnboardingEventOutcome, canonical_exposure_at: ServerInstant) {
        assert_eq!(
            outcome,
            IngestOnboardingEventOutcome::Counted {
                event_id: event_id(0x21),
                received_at: receipt(),
                canonical_exposure_at,
            }
        );
    }

    fn assert_diagnostic(outcome: IngestOnboardingEventOutcome, reason: OnboardingTimingRejection) {
        assert_eq!(
            outcome,
            IngestOnboardingEventOutcome::DiagnosticOnly {
                event_id: event_id(0x21),
                received_at: receipt(),
                reason,
            }
        );
    }

    #[test]
    fn ingest_records_all_non_exposure_variants() {
        let bodies = [
            started_body(),
            validation_body(vec![IngestedValidationIssueCode::NativeLanguageRequired]),
            completed_body(),
            exited_body(),
            fallback_body(),
            sync_failed_body(),
        ];
        for (index, body) in bodies.into_iter().enumerate() {
            let events = MemoryEvents::new();
            let audit = RecordingAudit::new();
            let verifier = MemoryVerifier::unused();
            let outcome = ingest(
                events.clone(),
                MemoryAssignments::new(),
                verifier.clone(),
                audit.clone(),
                command(owner(), envelope(0x21 + index as u8), body),
            )
            .expect("recorded");
            assert_recorded(outcome, 0x21 + index as u8);
            assert_eq!(verifier.calls(), 0);
            assert!(audit.records.lock().expect("audit").is_empty());
            assert_eq!(
                events.stored(event_id(0x21 + index as u8)).result(),
                PersistedOnboardingEventResult::Recorded
            );
        }
    }

    #[test]
    fn ingest_exact_retry_returns_first_recorded_result_without_audit() {
        let events = MemoryEvents::new();
        let audit = RecordingAudit::new();
        let assignments = MemoryAssignments::new();
        let verifier = MemoryVerifier::unused();
        let first_command = command(owner(), envelope(0x21), started_body());
        let first = ingest(
            events.clone(),
            assignments.clone(),
            verifier.clone(),
            audit.clone(),
            first_command.clone(),
        )
        .expect("first");
        let retry =
            ingest(events, assignments, verifier, audit.clone(), first_command).expect("retry");
        assert_recorded(first, 0x21);
        assert_recorded(retry, 0x21);
        assert!(audit.records.lock().expect("audit").is_empty());
    }

    #[test]
    fn ingest_changed_payload_records_event_reuse_audit() {
        let events = MemoryEvents::new();
        let audit = RecordingAudit::new();
        let assignments = MemoryAssignments::new();
        let verifier = MemoryVerifier::unused();
        ingest(
            events.clone(),
            assignments.clone(),
            verifier.clone(),
            audit.clone(),
            command(owner(), envelope(0x21), started_body()),
        )
        .expect("first");
        let error = ingest(
            events,
            assignments,
            verifier,
            audit.clone(),
            command(owner(), envelope(0x21), exited_body()),
        )
        .expect_err("reuse");
        assert_eq!(
            error,
            IngestOnboardingEventError::EventIdentifierReused {
                event_id: event_id(0x21),
                received_at: ServerInstant::from_unix_micros(RECEIPT_MICROS),
                first_result: OnboardingEventResultKind::Recorded,
            }
        );
        let records = audit.records.lock().expect("audit");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].category.as_str(), "event_ownership_denial");
        assert_eq!(records[0].outcome.as_str(), "reused");
        assert_eq!(records[0].reason.as_str(), "event_identifier_reused");
    }

    #[test]
    fn ingest_other_owner_event_id_is_account_access_unavailable() {
        let events = MemoryEvents::new();
        let audit = RecordingAudit::new();
        ingest(
            events.clone(),
            MemoryAssignments::new(),
            MemoryVerifier::unused(),
            audit.clone(),
            command(owner(), envelope(0x21), started_body()),
        )
        .expect("owner insert");
        let error = ingest(
            events,
            MemoryAssignments::new(),
            MemoryVerifier::unused(),
            audit.clone(),
            command(other_owner(), envelope(0x21), started_body()),
        )
        .expect_err("other owner");
        assert_eq!(error, IngestOnboardingEventError::AccountAccessUnavailable);
        assert!(audit.records.lock().expect("audit").is_empty());
    }

    #[test]
    fn ingest_verified_variant_rendered_is_counted() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let verifier = MemoryVerifier::with(verified_outcome(anchor));
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier.clone(),
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(anchor)),
        )
        .expect("counted");
        assert_counted(outcome, receipt());
        assert_eq!(verifier.calls(), 1);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::Counted {
                canonical_exposure_at: ServerInstant::from_unix_micros(RECEIPT_MICROS),
                timing_mode: CountedExposureTimingMode::OnlineReceived,
            }
        );
        assert_eq!(
            events.stored(event_id(0x21)).received_at(),
            ServerInstant::from_unix_micros(RECEIPT_MICROS)
        );
    }

    #[test]
    fn ingest_online_counted_canonical_matches_persisted_receipt() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let verifier = MemoryVerifier::with(verified_outcome(anchor));
        ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(anchor)),
        )
        .expect("counted");
        let stored = events.stored(event_id(0x21));
        let PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            timing_mode,
        } = stored.result()
        else {
            panic!("expected counted online exposure");
        };
        assert_eq!(timing_mode, CountedExposureTimingMode::OnlineReceived);
        assert_eq!(canonical_exposure_at, stored.received_at());
        assert_ne!(
            stored.received_at(),
            ServerInstant::from_unix_micros(NOW_MICROS)
        );
    }

    #[test]
    fn ingest_verified_delayed_render_is_offline_anchored() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let elapsed_ms = 60_000_u32;
        let verifier = MemoryVerifier::with(delayed_offline_verified_outcome(anchor));
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            command(
                owner(),
                envelope(0x21),
                rendered_body_with_elapsed(anchor, elapsed_ms),
            ),
        )
        .expect("counted");
        assert_counted(
            outcome,
            ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + i64::from(elapsed_ms) * 1_000,
            ),
        );
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::Counted {
                canonical_exposure_at: ServerInstant::from_unix_micros(
                    NOW_MICROS - DAY_MICROS + i64::from(elapsed_ms) * 1_000
                ),
                timing_mode: CountedExposureTimingMode::OfflineAnchored,
            }
        );
    }

    #[test]
    fn ingest_exact_retry_preserves_offline_anchored_result() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let elapsed_ms = 60_000_u32;
        let verifier = MemoryVerifier::with(delayed_offline_verified_outcome(anchor));
        let first_command = command(
            owner(),
            envelope(0x21),
            rendered_body_with_elapsed(anchor, elapsed_ms),
        );
        let first = ingest(
            events.clone(),
            assignments.clone(),
            verifier.clone(),
            RecordingAudit::new(),
            first_command.clone(),
        )
        .expect("first");
        let retry = ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            first_command,
        )
        .expect("retry");
        let expected = PersistedOnboardingEventResult::Counted {
            canonical_exposure_at: ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + i64::from(elapsed_ms) * 1_000,
            ),
            timing_mode: CountedExposureTimingMode::OfflineAnchored,
        };
        assert_counted(
            first,
            ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + i64::from(elapsed_ms) * 1_000,
            ),
        );
        assert_counted(
            retry,
            ServerInstant::from_unix_micros(
                NOW_MICROS - DAY_MICROS + i64::from(elapsed_ms) * 1_000,
            ),
        );
        assert_eq!(events.stored(event_id(0x21)).result(), expected);
    }

    #[test]
    fn ingest_future_elapsed_is_diagnostic_only() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let verifier = MemoryVerifier::with(verified_outcome(anchor));
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            command(
                owner(),
                envelope(0x21),
                rendered_body_with_elapsed(anchor, 5_000),
            ),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::DerivedTimeInFuture);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::DerivedTimeInFuture,
            }
        );
    }

    #[test]
    fn ingest_clock_discontinuity_is_diagnostic_only() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let verifier = MemoryVerifier::with(verified_outcome(anchor));
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier.clone(),
            RecordingAudit::new(),
            command(
                owner(),
                envelope(0x21),
                rendered_body_clock_discontinuity(anchor),
            ),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::ClockDiscontinuity);
        assert_eq!(verifier.calls(), 1);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::ClockDiscontinuity,
            }
        );
    }

    #[test]
    fn ingest_invalid_anchor_is_diagnostic_only() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let verifier = MemoryVerifier::with(TimingAnchorVerifyOutcome::Diagnostic {
            reason: TimingAnchorDiagnostic::AnchorInvalid,
        });
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(uuid_bytes(0x71))),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::AnchorInvalid);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::AnchorInvalid,
            }
        );
    }

    #[test]
    fn ingest_assignment_not_found_is_diagnostic_only() {
        let events = MemoryEvents::new();
        let verifier = MemoryVerifier::unused();
        let outcome = ingest(
            events.clone(),
            MemoryAssignments::new(),
            verifier.clone(),
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(uuid_bytes(0x71))),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::AssignmentNotFound);
        assert_eq!(verifier.calls(), 0);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::AssignmentNotFound,
            }
        );
    }

    #[test]
    fn ingest_variant_mismatch_is_diagnostic_only() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Guided));
        let verifier = MemoryVerifier::unused();
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier.clone(),
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(uuid_bytes(0x71))),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::VariantMismatch);
        assert_eq!(verifier.calls(), 0);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::VariantMismatch,
            }
        );
    }

    #[test]
    fn ingest_existing_counted_exposure_records_later_render() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let anchor = uuid_bytes(0x71);
        let verifier = MemoryVerifier::with(verified_outcome(anchor));
        let first = ingest(
            events.clone(),
            assignments.clone(),
            verifier.clone(),
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(anchor)),
        )
        .expect("first counted");
        let later = ingest(
            events.clone(),
            assignments,
            verifier.clone(),
            RecordingAudit::new(),
            command(owner(), envelope(0x22), rendered_body(anchor)),
        )
        .expect("later recorded");
        assert_counted(first, receipt());
        assert_recorded(later, 0x22);
        assert_eq!(verifier.calls(), 1);
        assert_eq!(
            events.stored(event_id(0x22)).result(),
            PersistedOnboardingEventResult::Recorded
        );
    }

    #[test]
    fn ingest_anchor_id_mismatch_is_binding_mismatch() {
        let events = MemoryEvents::new();
        let assignments = MemoryAssignments::new();
        assignments.insert(sticky_assignment(ExperimentAssignmentVariant::Compact));
        let verifier = MemoryVerifier::with(verified_outcome(uuid_bytes(0x72)));
        let outcome = ingest(
            events.clone(),
            assignments,
            verifier,
            RecordingAudit::new(),
            command(owner(), envelope(0x21), rendered_body(uuid_bytes(0x71))),
        )
        .expect("diagnostic");
        assert_diagnostic(outcome, OnboardingTimingRejection::AnchorBindingMismatch);
        assert_eq!(
            events.stored(event_id(0x21)).result(),
            PersistedOnboardingEventResult::DiagnosticOnly {
                reason: OnboardingTimingRejection::AnchorBindingMismatch,
            }
        );
    }

    #[test]
    fn ingest_command_and_errors_redact_tokens_and_bindings() {
        let rendered_command = command(owner(), envelope(0x21), rendered_body(uuid_bytes(0x71)));
        let command_debug = format!("{rendered_command:?}");
        assert!(command_debug.contains("REDACTED"));
        assert!(!command_debug.contains(SECRET_TOKEN));
        assert!(!command_debug.contains("secret-signature"));
        assert!(!command_debug.contains("AccountBindingId"));
        assert!(!command_debug.to_ascii_lowercase().contains("11111111"));
        assert!(!command_debug.to_ascii_lowercase().contains("61616161"));

        let error = IngestOnboardingEventError::EventIdentifierReused {
            event_id: event_id(0x21),
            received_at: ServerInstant::from_unix_micros(NOW_MICROS),
            first_result: OnboardingEventResultKind::Counted,
        };
        let error_debug = format!("{error:?}");
        assert!(error_debug.contains("REDACTED"));
        assert!(!error_debug.to_ascii_lowercase().contains("11111111"));
        assert!(!error_debug.contains(SECRET_TOKEN));

        let outcome_debug = format!(
            "{:?}",
            IngestOnboardingEventOutcome::Counted {
                event_id: event_id(0x21),
                received_at: receipt(),
                canonical_exposure_at: receipt(),
            }
        );
        assert!(outcome_debug.contains("REDACTED"));
        assert!(!outcome_debug.to_ascii_lowercase().contains("11111111"));
    }

    #[test]
    fn ingest_rejects_duplicate_validation_issue_codes() {
        let error = IngestOnboardingEventCommand::new(
            owner(),
            envelope(0x21),
            validation_body(vec![
                IngestedValidationIssueCode::NativeLanguageRequired,
                IngestedValidationIssueCode::NativeLanguageRequired,
            ]),
        )
        .expect_err("duplicate codes");
        assert_eq!(error, IngestOnboardingEventError::InvalidInput);
    }
}
