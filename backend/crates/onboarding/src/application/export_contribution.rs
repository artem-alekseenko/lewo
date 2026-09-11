//! Owner-scoped onboarding export contribution (FR-SEC-006, ADR-0001, ADR-0007).
//!
//! `onboarding` exposes a bounded personal-data contribution for one authenticated
//! [`ProductUserId`]. Persistence stays behind an owner-scoped port: this layer never
//! issues SQL, imports SQLx, or reads another owner's rows. Lookup authority is
//! [`ProductUserId`] only. Copied [`AccountBindingId`] appears only on issued
//! `screen_document_resolutions` records as personal data; drafts and compatibility
//! failures store none. Binding is never an owner key and MUST NOT appear in export
//! audit details. Event HMAC material, timing-anchor tokens, and digest keys are
//! excluded.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::audit_policy::{
    OnboardingAuditPolicy, OnboardingDataActionOutcome, OnboardingEventResultKind,
};
use super::create_or_resume_screen_resolution::{
    CapabilityRuleVersion, OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId,
    ScreenOperationId, ScreenResolutionState,
};
use super::deliver_profile_event::{LanguageSetId, ProfileCompletionSourceEventId};
use super::ingest_onboarding_event::{CountedExposureTimingMode, IngestedOnboardingEventId};
use super::ports::assignment_repository::{
    ExperimentAssignment, ExperimentAssignmentId, ExperimentAssignmentVariant,
};
use super::ports::onboarding_audit::{
    OnboardingAuditCorrelationId, OnboardingAuditDetail, OnboardingAuditDocumentId,
    OnboardingAuditError, OnboardingAuditLabel, OnboardingAuditVersion,
};

/// Owner-authenticated export request. Lookup authority is [`ProductUserId`] only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportContributionCommand {
    product_user_id: ProductUserId,
    correlation_id: Option<OnboardingAuditCorrelationId>,
}

impl ExportContributionCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        correlation_id: Option<OnboardingAuditCorrelationId>,
    ) -> Self {
        Self {
            product_user_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> Option<OnboardingAuditCorrelationId> {
        self.correlation_id
    }
}

impl fmt::Debug for ExportContributionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportContributionCommand")
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// Persisted onboarding session lifecycle included in an owner export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportedOnboardingSessionStatus {
    Open,
    Completed,
    Exited,
    Expired,
}

/// One owner-owned onboarding session. Sessions never store [`AccountBindingId`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportedOnboardingSession {
    product_user_id: ProductUserId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: ScreenCorrelationId,
    status: ExportedOnboardingSessionStatus,
    created_at: ServerInstant,
    expires_at: ServerInstant,
    completed_at: Option<ServerInstant>,
    last_exit_at: Option<ServerInstant>,
}

impl ExportedOnboardingSession {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        product_user_id: ProductUserId,
        onboarding_session_id: OnboardingSessionId,
        correlation_id: ScreenCorrelationId,
        status: ExportedOnboardingSessionStatus,
        created_at: ServerInstant,
        expires_at: ServerInstant,
        completed_at: Option<ServerInstant>,
        last_exit_at: Option<ServerInstant>,
    ) -> Self {
        Self {
            product_user_id,
            onboarding_session_id,
            correlation_id,
            status,
            created_at,
            expires_at,
            completed_at,
            last_exit_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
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
    pub const fn status(self) -> ExportedOnboardingSessionStatus {
        self.status
    }

    #[must_use]
    pub const fn created_at(self) -> ServerInstant {
        self.created_at
    }

    #[must_use]
    pub const fn expires_at(self) -> ServerInstant {
        self.expires_at
    }

    #[must_use]
    pub const fn completed_at(self) -> Option<ServerInstant> {
        self.completed_at
    }

    #[must_use]
    pub const fn last_exit_at(self) -> Option<ServerInstant> {
        self.last_exit_at
    }
}

impl fmt::Debug for ExportedOnboardingSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedOnboardingSession")
            .field("identifiers", &"REDACTED")
            .field("status", &self.status)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .field("completed_at", &self.completed_at)
            .field("last_exit_at", &self.last_exit_at)
            .finish()
    }
}

/// One owner-owned screen-document resolution.
///
/// Copied [`AccountBindingId`] is personal data and is present only for
/// [`ScreenResolutionState::Issued`]. Draft and compatibility-unavailable rows
/// contribute no binding because none is stored. Binding is never lookup authority.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedScreenResolution {
    product_user_id: ProductUserId,
    document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    operation_id: ScreenOperationId,
    correlation_id: ScreenCorrelationId,
    resolution_state: ScreenResolutionState,
    account_binding_id: Option<AccountBindingId>,
    capability_rule_version: CapabilityRuleVersion,
    failure_reason: Option<Box<str>>,
    created_at: ServerInstant,
    issued_at: Option<ServerInstant>,
    expires_at: Option<ServerInstant>,
}

impl ExportedScreenResolution {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        document_id: ScreenDocumentId,
        onboarding_session_id: OnboardingSessionId,
        operation_id: ScreenOperationId,
        correlation_id: ScreenCorrelationId,
        resolution_state: ScreenResolutionState,
        account_binding_id: Option<AccountBindingId>,
        capability_rule_version: CapabilityRuleVersion,
        failure_reason: Option<String>,
        created_at: ServerInstant,
        issued_at: Option<ServerInstant>,
        expires_at: Option<ServerInstant>,
    ) -> Self {
        Self {
            product_user_id,
            document_id,
            onboarding_session_id,
            operation_id,
            correlation_id,
            resolution_state,
            account_binding_id,
            capability_rule_version,
            failure_reason: failure_reason.map(Into::into),
            created_at,
            issued_at,
            expires_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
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
    pub const fn operation_id(&self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> ScreenCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn resolution_state(&self) -> ScreenResolutionState {
        self.resolution_state
    }

    /// Copied binding for an issued resolution. `None` for draft and compatibility failure.
    #[must_use]
    pub const fn account_binding_id(&self) -> Option<AccountBindingId> {
        self.account_binding_id
    }

    #[must_use]
    pub fn capability_rule_version(&self) -> &CapabilityRuleVersion {
        &self.capability_rule_version
    }

    #[must_use]
    pub fn failure_reason(&self) -> Option<&str> {
        self.failure_reason.as_deref()
    }

    #[must_use]
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }

    #[must_use]
    pub const fn issued_at(&self) -> Option<ServerInstant> {
        self.issued_at
    }

    #[must_use]
    pub const fn expires_at(&self) -> Option<ServerInstant> {
        self.expires_at
    }
}

impl fmt::Debug for ExportedScreenResolution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedScreenResolution")
            .field("identifiers", &"REDACTED")
            .field("resolution_state", &self.resolution_state)
            .field("capability_rule_version", &self.capability_rule_version)
            .field("failure_reason", &self.failure_reason)
            .field("created_at", &self.created_at)
            .field("issued_at", &self.issued_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Closed product-fact kinds included as owner personal data. Digest bytes are omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportedProductFactKind {
    Start,
    Exit,
    Validation,
    Fallback,
    SyncFailure,
}

/// Opaque stored product-fact identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExportedProductFactId([u8; 16]);

impl ExportedProductFactId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ExportedProductFactId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ExportedProductFactId(REDACTED)")
    }
}

/// One owner-linked non-exposure product fact. Natural-key digest is omitted.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedProductFact {
    product_user_id: ProductUserId,
    fact_id: ExportedProductFactId,
    fact_kind: ExportedProductFactKind,
    event_id: IngestedOnboardingEventId,
    onboarding_session_id: Option<OnboardingSessionId>,
    document_id: Option<ScreenDocumentId>,
    operation_id: Option<ScreenOperationId>,
    occurred_at: ServerInstant,
    received_at: ServerInstant,
    bounded_reason: Option<Box<str>>,
}

impl ExportedProductFact {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        fact_id: ExportedProductFactId,
        fact_kind: ExportedProductFactKind,
        event_id: IngestedOnboardingEventId,
        onboarding_session_id: Option<OnboardingSessionId>,
        document_id: Option<ScreenDocumentId>,
        operation_id: Option<ScreenOperationId>,
        occurred_at: ServerInstant,
        received_at: ServerInstant,
        bounded_reason: Option<String>,
    ) -> Self {
        Self {
            product_user_id,
            fact_id,
            fact_kind,
            event_id,
            onboarding_session_id,
            document_id,
            operation_id,
            occurred_at,
            received_at,
            bounded_reason: bounded_reason.map(Into::into),
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn fact_id(&self) -> ExportedProductFactId {
        self.fact_id
    }

    #[must_use]
    pub const fn fact_kind(&self) -> ExportedProductFactKind {
        self.fact_kind
    }

    #[must_use]
    pub const fn event_id(&self) -> IngestedOnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> Option<OnboardingSessionId> {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(&self) -> Option<ScreenDocumentId> {
        self.document_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> Option<ScreenOperationId> {
        self.operation_id
    }

    #[must_use]
    pub const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub const fn received_at(&self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub fn bounded_reason(&self) -> Option<&str> {
        self.bounded_reason.as_deref()
    }
}

impl fmt::Debug for ExportedProductFact {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedProductFact")
            .field("identifiers", &"REDACTED")
            .field("fact_kind", &self.fact_kind)
            .field("occurred_at", &self.occurred_at)
            .field("received_at", &self.received_at)
            .field("bounded_reason", &self.bounded_reason)
            .finish()
    }
}

/// One owner-owned ingested event without HMAC, key ID, or timing-token material.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedOnboardingEvent {
    product_user_id: ProductUserId,
    event_id: IngestedOnboardingEventId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    event_type: Box<str>,
    result_kind: OnboardingEventResultKind,
    received_at: ServerInstant,
}

impl ExportedOnboardingEvent {
    #[must_use]
    pub fn new(
        product_user_id: ProductUserId,
        event_id: IngestedOnboardingEventId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        event_type: impl Into<String>,
        result_kind: OnboardingEventResultKind,
        received_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            event_id,
            onboarding_session_id,
            document_id,
            event_type: event_type.into().into_boxed_str(),
            result_kind,
            received_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn event_id(&self) -> IngestedOnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub fn event_type(&self) -> &str {
        &self.event_type
    }

    #[must_use]
    pub const fn result_kind(&self) -> OnboardingEventResultKind {
        self.result_kind
    }

    #[must_use]
    pub const fn received_at(&self) -> ServerInstant {
        self.received_at
    }
}

impl fmt::Debug for ExportedOnboardingEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedOnboardingEvent")
            .field("identifiers", &"REDACTED")
            .field("event_type", &self.event_type)
            .field("result_kind", &self.result_kind)
            .field("received_at", &self.received_at)
            .finish()
    }
}

/// Opaque counted-exposure identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExportedCountedExposureId([u8; 16]);

impl ExportedCountedExposureId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ExportedCountedExposureId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ExportedCountedExposureId(REDACTED)")
    }
}

/// One owner-linked counted exposure. No timing-anchor token or HMAC is represented.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedCountedExposure {
    product_user_id: ProductUserId,
    counted_exposure_id: ExportedCountedExposureId,
    assignment_id: ExperimentAssignmentId,
    event_id: IngestedOnboardingEventId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    variant: ExperimentAssignmentVariant,
    canonical_exposure_at: ServerInstant,
    received_at: ServerInstant,
    timing_mode: CountedExposureTimingMode,
    timing_rule_version: Box<str>,
}

impl ExportedCountedExposure {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        counted_exposure_id: ExportedCountedExposureId,
        assignment_id: ExperimentAssignmentId,
        event_id: IngestedOnboardingEventId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        variant: ExperimentAssignmentVariant,
        canonical_exposure_at: ServerInstant,
        received_at: ServerInstant,
        timing_mode: CountedExposureTimingMode,
        timing_rule_version: impl Into<String>,
    ) -> Self {
        Self {
            product_user_id,
            counted_exposure_id,
            assignment_id,
            event_id,
            onboarding_session_id,
            document_id,
            variant,
            canonical_exposure_at,
            received_at,
            timing_mode,
            timing_rule_version: timing_rule_version.into().into_boxed_str(),
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn counted_exposure_id(&self) -> ExportedCountedExposureId {
        self.counted_exposure_id
    }

    #[must_use]
    pub const fn assignment_id(&self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub const fn event_id(&self) -> IngestedOnboardingEventId {
        self.event_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn variant(&self) -> ExperimentAssignmentVariant {
        self.variant
    }

    #[must_use]
    pub const fn canonical_exposure_at(&self) -> ServerInstant {
        self.canonical_exposure_at
    }

    #[must_use]
    pub const fn received_at(&self) -> ServerInstant {
        self.received_at
    }

    #[must_use]
    pub const fn timing_mode(&self) -> CountedExposureTimingMode {
        self.timing_mode
    }

    #[must_use]
    pub fn timing_rule_version(&self) -> &str {
        &self.timing_rule_version
    }
}

impl fmt::Debug for ExportedCountedExposure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedCountedExposure")
            .field("identifiers", &"REDACTED")
            .field("variant", &self.variant)
            .field("canonical_exposure_at", &self.canonical_exposure_at)
            .field("received_at", &self.received_at)
            .field("timing_mode", &self.timing_mode)
            .field("timing_rule_version", &self.timing_rule_version)
            .finish()
    }
}

/// One owner-linked first-LanguageSet completion projection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportedCompletionProjection {
    product_user_id: ProductUserId,
    language_set_id: LanguageSetId,
    source_event_id: ProfileCompletionSourceEventId,
    operation_id: ScreenOperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    accepted_at: ServerInstant,
    consumed_at: ServerInstant,
}

impl ExportedCompletionProjection {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        product_user_id: ProductUserId,
        language_set_id: LanguageSetId,
        source_event_id: ProfileCompletionSourceEventId,
        operation_id: ScreenOperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        accepted_at: ServerInstant,
        consumed_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            language_set_id,
            source_event_id,
            operation_id,
            onboarding_session_id,
            document_id,
            accepted_at,
            consumed_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn language_set_id(self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn source_event_id(self) -> ProfileCompletionSourceEventId {
        self.source_event_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn accepted_at(self) -> ServerInstant {
        self.accepted_at
    }

    #[must_use]
    pub const fn consumed_at(self) -> ServerInstant {
        self.consumed_at
    }
}

impl fmt::Debug for ExportedCompletionProjection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedCompletionProjection")
            .field("identifiers", &"REDACTED")
            .field("accepted_at", &self.accepted_at)
            .field("consumed_at", &self.consumed_at)
            .finish()
    }
}

/// One owner-linked onboarding audit fact. Allowlisted details only;
/// [`OnboardingAuditDetail`] cannot store an account binding.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedOnboardingAuditRecord {
    product_user_id: ProductUserId,
    occurred_at: ServerInstant,
    category: OnboardingAuditLabel,
    outcome: OnboardingAuditLabel,
    reason: OnboardingAuditLabel,
    document_id: Option<OnboardingAuditDocumentId>,
    correlation_id: Option<OnboardingAuditCorrelationId>,
    rule_version: OnboardingAuditVersion,
    details: Vec<OnboardingAuditDetail>,
}

impl ExportedOnboardingAuditRecord {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        occurred_at: ServerInstant,
        category: OnboardingAuditLabel,
        outcome: OnboardingAuditLabel,
        reason: OnboardingAuditLabel,
        document_id: Option<OnboardingAuditDocumentId>,
        correlation_id: Option<OnboardingAuditCorrelationId>,
        rule_version: OnboardingAuditVersion,
        details: Vec<OnboardingAuditDetail>,
    ) -> Self {
        Self {
            product_user_id,
            occurred_at,
            category,
            outcome,
            reason,
            document_id,
            correlation_id,
            rule_version,
            details,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub fn category(&self) -> &OnboardingAuditLabel {
        &self.category
    }

    #[must_use]
    pub fn outcome(&self) -> &OnboardingAuditLabel {
        &self.outcome
    }

    #[must_use]
    pub fn reason(&self) -> &OnboardingAuditLabel {
        &self.reason
    }

    #[must_use]
    pub const fn document_id(&self) -> Option<OnboardingAuditDocumentId> {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> Option<OnboardingAuditCorrelationId> {
        self.correlation_id
    }

    #[must_use]
    pub fn rule_version(&self) -> &OnboardingAuditVersion {
        &self.rule_version
    }

    #[must_use]
    pub fn details(&self) -> &[OnboardingAuditDetail] {
        &self.details
    }
}

impl fmt::Debug for ExportedOnboardingAuditRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedOnboardingAuditRecord")
            .field("identifiers", &"REDACTED")
            .field("occurred_at", &self.occurred_at)
            .field("category", &self.category)
            .field("outcome", &self.outcome)
            .field("reason", &self.reason)
            .field("rule_version", &self.rule_version)
            .field("details", &self.details)
            .finish()
    }
}

/// Personal-data contribution for exactly one owner.
///
/// Includes sessions, screen-document resolutions with copied issued
/// [`AccountBindingId`] only, sticky assignment, events, product facts, counted
/// exposure, completion projections, and that owner's audit records. HMAC keys,
/// timing-anchor tokens, digest material, and other users' data are excluded.
#[derive(Clone, PartialEq, Eq)]
pub struct OnboardingExportContribution {
    product_user_id: ProductUserId,
    sessions: Vec<ExportedOnboardingSession>,
    resolutions: Vec<ExportedScreenResolution>,
    assignment: Option<ExperimentAssignment>,
    events: Vec<ExportedOnboardingEvent>,
    product_facts: Vec<ExportedProductFact>,
    counted_exposure: Option<ExportedCountedExposure>,
    completions: Vec<ExportedCompletionProjection>,
    audit_records: Vec<ExportedOnboardingAuditRecord>,
}

impl OnboardingExportContribution {
    /// Assemble one owner contribution. The application service still fail-closes if any
    /// nested row names a different owner or an issued resolution lacks a copied binding.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        sessions: Vec<ExportedOnboardingSession>,
        resolutions: Vec<ExportedScreenResolution>,
        assignment: Option<ExperimentAssignment>,
        events: Vec<ExportedOnboardingEvent>,
        product_facts: Vec<ExportedProductFact>,
        counted_exposure: Option<ExportedCountedExposure>,
        completions: Vec<ExportedCompletionProjection>,
        audit_records: Vec<ExportedOnboardingAuditRecord>,
    ) -> Self {
        Self {
            product_user_id,
            sessions,
            resolutions,
            assignment,
            events,
            product_facts,
            counted_exposure,
            completions,
            audit_records,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub fn sessions(&self) -> &[ExportedOnboardingSession] {
        &self.sessions
    }

    #[must_use]
    pub fn resolutions(&self) -> &[ExportedScreenResolution] {
        &self.resolutions
    }

    #[must_use]
    pub const fn assignment(&self) -> Option<&ExperimentAssignment> {
        self.assignment.as_ref()
    }

    #[must_use]
    pub fn events(&self) -> &[ExportedOnboardingEvent] {
        &self.events
    }

    #[must_use]
    pub fn product_facts(&self) -> &[ExportedProductFact] {
        &self.product_facts
    }

    #[must_use]
    pub const fn counted_exposure(&self) -> Option<&ExportedCountedExposure> {
        self.counted_exposure.as_ref()
    }

    #[must_use]
    pub fn completions(&self) -> &[ExportedCompletionProjection] {
        &self.completions
    }

    #[must_use]
    pub fn audit_records(&self) -> &[ExportedOnboardingAuditRecord] {
        &self.audit_records
    }
}

impl fmt::Debug for OnboardingExportContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OnboardingExportContribution")
            .field("identifiers", &"REDACTED")
            .field("sessions", &self.sessions)
            .field("resolutions", &self.resolutions)
            .field("assignment", &self.assignment)
            .field("events", &self.events)
            .field("product_facts", &self.product_facts)
            .field("counted_exposure", &self.counted_exposure)
            .field("completions", &self.completions)
            .field("audit_records", &self.audit_records)
            .finish()
    }
}

/// Owner-scoped persistence failures. Credential-safe: no binding, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OnboardingExportRepositoryError {
    #[error("onboarding export repository is unavailable")]
    Unavailable,
    #[error("stored onboarding export state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that loads one owner's personal-data contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - return only that owner's sessions, resolutions, assignment, events, product
///   facts, counted exposure, completions, and audit rows;
/// - include copied [`AccountBindingId`] only on issued screen-document resolutions;
/// - omit binding on draft and compatibility-unavailable resolutions (none is stored);
/// - omit event HMAC, digest keys, and timing-anchor tokens;
/// - never use [`AccountBindingId`] as owner lookup authority;
/// - never log binding in export audit details.
#[async_trait]
pub trait OnboardingExportRepository: Send + Sync {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<OnboardingExportContribution, OnboardingExportRepositoryError>;
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExportContributionError {
    #[error("onboarding export is unavailable")]
    Unavailable,
    #[error("stored onboarding export state is invalid")]
    CorruptStoredState,
    #[error("onboarding export audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Reads the module-owned export contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct ExportContribution {
    repository: Arc<dyn OnboardingExportRepository>,
    audit_policy: OnboardingAuditPolicy,
}

impl ExportContribution {
    #[must_use]
    pub fn new(
        repository: Arc<dyn OnboardingExportRepository>,
        audit_policy: OnboardingAuditPolicy,
    ) -> Self {
        Self {
            repository,
            audit_policy,
        }
    }

    /// Load the personal-data contribution for one owner.
    ///
    /// An empty contribution is success: unknown owners are indistinguishable from
    /// owners with no stored rows (non-enumerating). Foreign owner IDs in the port
    /// result fail closed. Binding values in the contribution are never used to decide
    /// ownership. A successful load records an export action whose details cannot carry
    /// binding.
    pub async fn contribute(
        &self,
        command: ExportContributionCommand,
    ) -> Result<OnboardingExportContribution, ExportContributionError> {
        let contribution = self
            .repository
            .load_for_owner(command.product_user_id())
            .await
            .map_err(map_repository_error)?;
        assert_owner_scoped(command.product_user_id(), &contribution)?;
        self.audit_policy
            .record_export_action(
                command.product_user_id(),
                command.correlation_id(),
                OnboardingDataActionOutcome::Completed,
            )
            .await
            .map_err(map_audit_error)?;
        Ok(contribution)
    }
}

fn map_repository_error(error: OnboardingExportRepositoryError) -> ExportContributionError {
    match error {
        OnboardingExportRepositoryError::Unavailable => ExportContributionError::Unavailable,
        OnboardingExportRepositoryError::CorruptStoredState => {
            ExportContributionError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: OnboardingAuditError) -> ExportContributionError {
    match error {
        OnboardingAuditError::Unavailable => ExportContributionError::AuditPersistenceUnavailable,
        OnboardingAuditError::InvalidRecord => ExportContributionError::CorruptStoredState,
    }
}

fn assert_resolution_binding_invariant(
    resolution: &ExportedScreenResolution,
) -> Result<(), ExportContributionError> {
    match resolution.resolution_state() {
        ScreenResolutionState::Issued => {
            if resolution.account_binding_id().is_none() {
                return Err(ExportContributionError::CorruptStoredState);
            }
        }
        ScreenResolutionState::Draft | ScreenResolutionState::CompatibilityUnavailable => {
            if resolution.account_binding_id().is_some() {
                return Err(ExportContributionError::CorruptStoredState);
            }
        }
    }
    Ok(())
}

fn assert_owner_scoped(
    requested: ProductUserId,
    contribution: &OnboardingExportContribution,
) -> Result<(), ExportContributionError> {
    if contribution.product_user_id() != requested {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .sessions()
        .iter()
        .any(|session| session.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    for resolution in contribution.resolutions() {
        if resolution.product_user_id() != requested {
            return Err(ExportContributionError::CorruptStoredState);
        }
        assert_resolution_binding_invariant(resolution)?;
    }
    if contribution
        .assignment()
        .is_some_and(|assignment| assignment.product_user_id != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .events()
        .iter()
        .any(|event| event.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .product_facts()
        .iter()
        .any(|fact| fact.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .counted_exposure()
        .is_some_and(|exposure| exposure.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .completions()
        .iter()
        .any(|completion| completion.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .audit_records()
        .iter()
        .any(|record| record.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::super::ports::assignment_repository::{
        EligibilityPolicyVersion, ExperimentAssignmentBucket,
    };
    use super::super::ports::experiment_configuration_repository::{
        AssignmentRuleVersion, LanguageProfileOnboardingExperimentId,
        LanguageProfileOnboardingExperimentVersion,
    };
    use super::super::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
        OnboardingAuditDetailValue,
    };
    use super::*;

    const OWNER_SEED: u8 = 0x11;
    const OTHER_SEED: u8 = 0x99;
    const ISSUED_BINDING_SEED: u8 = 0x21;
    const OTHER_BINDING_SEED: u8 = 0x22;
    const CREATED_AT_MICROS: i64 = 1_700_000_000_000_000;

    #[derive(Clone)]
    struct FakeExportRepository {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<OnboardingExportContribution, OnboardingExportRepositoryError>,
    }

    #[async_trait]
    impl OnboardingExportRepository for FakeExportRepository {
        async fn load_for_owner(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<OnboardingExportContribution, OnboardingExportRepositoryError> {
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.result.clone()
        }
    }

    struct RecordingAudit {
        records: Arc<Mutex<Vec<AppendOnboardingAuditRecord>>>,
        result: Result<OnboardingAuditAppended, OnboardingAuditError>,
    }

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn owner_id() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(OWNER_SEED))
    }

    fn other_id() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(OTHER_SEED))
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("UUIDv4 binding")
    }

    fn correlation_id() -> OnboardingAuditCorrelationId {
        OnboardingAuditCorrelationId::from_bytes(uuid_bytes(0x31))
    }

    fn command() -> ExportContributionCommand {
        ExportContributionCommand::new(owner_id(), Some(correlation_id()))
    }

    fn created_at() -> ServerInstant {
        ServerInstant::from_unix_micros(CREATED_AT_MICROS)
    }

    fn capability_rule_version() -> CapabilityRuleVersion {
        CapabilityRuleVersion::try_new("capability-rule-v1").expect("capability rule")
    }

    fn session_for(product_user_id: ProductUserId) -> ExportedOnboardingSession {
        ExportedOnboardingSession::new(
            product_user_id,
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
            ExportedOnboardingSessionStatus::Open,
            created_at(),
            ServerInstant::from_unix_micros(CREATED_AT_MICROS + 1),
            None,
            None,
        )
    }

    fn issued_resolution_for(
        product_user_id: ProductUserId,
        account_binding_id: AccountBindingId,
    ) -> ExportedScreenResolution {
        ExportedScreenResolution::new(
            product_user_id,
            ScreenDocumentId::from_bytes(uuid_bytes(0x51)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenOperationId::from_bytes(uuid_bytes(0x52)),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
            ScreenResolutionState::Issued,
            Some(account_binding_id),
            capability_rule_version(),
            None,
            created_at(),
            Some(created_at()),
            Some(ServerInstant::from_unix_micros(CREATED_AT_MICROS + 2)),
        )
    }

    fn draft_resolution_for(product_user_id: ProductUserId) -> ExportedScreenResolution {
        ExportedScreenResolution::new(
            product_user_id,
            ScreenDocumentId::from_bytes(uuid_bytes(0x53)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenOperationId::from_bytes(uuid_bytes(0x54)),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
            ScreenResolutionState::Draft,
            None,
            capability_rule_version(),
            None,
            created_at(),
            None,
            None,
        )
    }

    fn compatibility_resolution_for(product_user_id: ProductUserId) -> ExportedScreenResolution {
        ExportedScreenResolution::new(
            product_user_id,
            ScreenDocumentId::from_bytes(uuid_bytes(0x55)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenOperationId::from_bytes(uuid_bytes(0x56)),
            ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
            ScreenResolutionState::CompatibilityUnavailable,
            None,
            capability_rule_version(),
            Some("capability_mismatch".to_owned()),
            created_at(),
            None,
            None,
        )
    }

    fn assignment_for(product_user_id: ProductUserId) -> ExperimentAssignment {
        ExperimentAssignment::new(
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x61)),
            product_user_id,
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            ExperimentAssignmentVariant::Compact,
            ExperimentAssignmentBucket::try_from_stored(42).expect("bucket"),
            AssignmentRuleVersion::try_from_stored("assignment-rule-v1").expect("assignment rule"),
            EligibilityPolicyVersion::try_from_stored("adult-confirmed-v1")
                .expect("eligibility policy"),
            created_at(),
        )
    }

    fn event_for(product_user_id: ProductUserId) -> ExportedOnboardingEvent {
        ExportedOnboardingEvent::new(
            product_user_id,
            IngestedOnboardingEventId::from_bytes(uuid_bytes(0x71)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x51)),
            "onboarding_started",
            OnboardingEventResultKind::Recorded,
            created_at(),
        )
    }

    fn product_fact_for(product_user_id: ProductUserId) -> ExportedProductFact {
        ExportedProductFact::new(
            product_user_id,
            ExportedProductFactId::from_bytes(uuid_bytes(0x72)),
            ExportedProductFactKind::Start,
            IngestedOnboardingEventId::from_bytes(uuid_bytes(0x71)),
            Some(OnboardingSessionId::from_bytes(uuid_bytes(0x41))),
            None,
            None,
            created_at(),
            created_at(),
            None,
        )
    }

    fn exposure_for(product_user_id: ProductUserId) -> ExportedCountedExposure {
        ExportedCountedExposure::new(
            product_user_id,
            ExportedCountedExposureId::from_bytes(uuid_bytes(0x73)),
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x61)),
            IngestedOnboardingEventId::from_bytes(uuid_bytes(0x74)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x51)),
            ExperimentAssignmentVariant::Compact,
            created_at(),
            created_at(),
            CountedExposureTimingMode::OnlineReceived,
            "timing-anchor-v1",
        )
    }

    fn completion_for(product_user_id: ProductUserId) -> ExportedCompletionProjection {
        ExportedCompletionProjection::new(
            product_user_id,
            LanguageSetId::from_bytes(uuid_bytes(0x75)),
            ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x76)),
            ScreenOperationId::from_bytes(uuid_bytes(0x52)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x51)),
            created_at(),
            ServerInstant::from_unix_micros(CREATED_AT_MICROS + 3),
        )
    }

    fn audit_for(product_user_id: ProductUserId) -> ExportedOnboardingAuditRecord {
        ExportedOnboardingAuditRecord::new(
            product_user_id,
            created_at(),
            OnboardingAuditLabel::new("assignment_decision".to_owned()).expect("category"),
            OnboardingAuditLabel::new("assigned".to_owned()).expect("outcome"),
            OnboardingAuditLabel::new("sticky_assignment".to_owned()).expect("reason"),
            Some(OnboardingAuditDocumentId::from_bytes(uuid_bytes(0x51))),
            Some(correlation_id()),
            OnboardingAuditVersion::new("onboarding-audit-v1".to_owned()).expect("version"),
            vec![OnboardingAuditDetail::AssignmentDecision(
                OnboardingAuditDetailValue::new("assigned".to_owned()).expect("detail"),
            )],
        )
    }

    fn contribution_for(product_user_id: ProductUserId) -> OnboardingExportContribution {
        OnboardingExportContribution::new(
            product_user_id,
            vec![session_for(product_user_id)],
            vec![
                issued_resolution_for(product_user_id, binding(ISSUED_BINDING_SEED)),
                draft_resolution_for(product_user_id),
                compatibility_resolution_for(product_user_id),
            ],
            Some(assignment_for(product_user_id)),
            vec![event_for(product_user_id)],
            vec![product_fact_for(product_user_id)],
            Some(exposure_for(product_user_id)),
            vec![completion_for(product_user_id)],
            vec![audit_for(product_user_id)],
        )
    }

    struct Harness {
        service: ExportContribution,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        audits: Arc<Mutex<Vec<AppendOnboardingAuditRecord>>>,
    }

    fn service(
        result: Result<OnboardingExportContribution, OnboardingExportRepositoryError>,
        audit_result: Result<OnboardingAuditAppended, OnboardingAuditError>,
    ) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeExportRepository {
            seen: Arc::clone(&seen),
            result,
        });
        let audit_policy = OnboardingAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::clone(&audits),
                result: audit_result,
            }),
            "onboarding-audit-v1",
        )
        .expect("audit policy");
        Harness {
            service: ExportContribution::new(repository, audit_policy),
            seen,
            audits,
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory export future unexpectedly pending"),
        }
    }

    #[test]
    fn contribute_loads_only_the_requested_owner_through_the_owner_scoped_port() {
        let expected = contribution_for(owner_id());
        let harness = service(Ok(expected.clone()), Ok(OnboardingAuditAppended));

        let contribution =
            ready(harness.service.contribute(command())).expect("owner contribution");

        assert_eq!(contribution, expected);
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
        assert_eq!(contribution.sessions().len(), 1);
        assert_eq!(contribution.resolutions().len(), 3);
        assert_eq!(
            contribution.resolutions()[0].account_binding_id(),
            Some(binding(ISSUED_BINDING_SEED))
        );
        assert_eq!(contribution.resolutions()[1].account_binding_id(), None);
        assert_eq!(contribution.resolutions()[2].account_binding_id(), None);
        assert_eq!(
            contribution.resolutions()[1].resolution_state(),
            ScreenResolutionState::Draft
        );
        assert_eq!(
            contribution.resolutions()[2].resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
        assert!(contribution.assignment().is_some());
        assert_eq!(contribution.events().len(), 1);
        assert_eq!(contribution.events()[0].event_type(), "onboarding_started");
        assert_eq!(contribution.product_facts().len(), 1);
        assert!(contribution.counted_exposure().is_some());
        assert_eq!(contribution.completions().len(), 1);
        assert_eq!(contribution.audit_records().len(), 1);
        assert_eq!(
            contribution.audit_records()[0].details()[0].key(),
            "assignment_decision"
        );

        let recorded = harness.audits.lock().expect("audits lock");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].category.as_str(), "data_export");
        assert_eq!(recorded[0].reason.as_str(), "owner_export");
        assert_eq!(recorded[0].outcome.as_str(), "completed");
        assert_eq!(recorded[0].product_user_id, Some(owner_id()));
        assert_eq!(recorded[0].correlation_id, Some(correlation_id()));
        assert_eq!(recorded[0].details.len(), 1);
        assert_eq!(recorded[0].details[0].key(), "retention_action");
        assert_eq!(recorded[0].details[0].value().as_str(), "export");
        assert!(recorded[0].details.iter().all(|detail| {
            detail.value().as_str() != binding(ISSUED_BINDING_SEED).to_canonical_uuid_text()
                && detail.value().as_str() != binding(OTHER_BINDING_SEED).to_canonical_uuid_text()
                && detail.key() != "account_binding_id"
        }));
    }

    #[test]
    fn unknown_owner_returns_an_empty_non_enumerating_contribution() {
        let empty = OnboardingExportContribution::new(
            owner_id(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
        );
        let harness = service(Ok(empty.clone()), Ok(OnboardingAuditAppended));

        let contribution =
            ready(harness.service.contribute(command())).expect("empty contribution");

        assert_eq!(contribution, empty);
        assert!(contribution.sessions().is_empty());
        assert!(contribution.resolutions().is_empty());
        assert!(contribution.assignment().is_none());
        assert!(contribution.events().is_empty());
        assert!(contribution.product_facts().is_empty());
        assert!(contribution.counted_exposure().is_none());
        assert!(contribution.completions().is_empty());
        assert!(contribution.audit_records().is_empty());
    }

    #[test]
    fn draft_and_compatibility_resolutions_have_no_binding_field_in_debug() {
        let draft = draft_resolution_for(owner_id());
        let compatibility = compatibility_resolution_for(owner_id());
        let rendered = format!("{draft:?} {compatibility:?}");

        assert_eq!(draft.account_binding_id(), None);
        assert_eq!(compatibility.account_binding_id(), None);
        assert!(!rendered.contains(&binding(ISSUED_BINDING_SEED).to_canonical_uuid_text()));
        assert!(!rendered.contains("AccountBindingId"));
        assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
    }

    #[test]
    fn issued_resolution_without_copied_binding_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![ExportedScreenResolution::new(
                owner_id(),
                ScreenDocumentId::from_bytes(uuid_bytes(0x51)),
                OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
                ScreenOperationId::from_bytes(uuid_bytes(0x52)),
                ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
                ScreenResolutionState::Issued,
                None,
                capability_rule_version(),
                None,
                created_at(),
                Some(created_at()),
                None,
            )],
            None,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn draft_resolution_with_copied_binding_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![ExportedScreenResolution::new(
                owner_id(),
                ScreenDocumentId::from_bytes(uuid_bytes(0x53)),
                OnboardingSessionId::from_bytes(uuid_bytes(0x41)),
                ScreenOperationId::from_bytes(uuid_bytes(0x54)),
                ScreenCorrelationId::from_bytes(uuid_bytes(0x42)),
                ScreenResolutionState::Draft,
                Some(binding(ISSUED_BINDING_SEED)),
                capability_rule_version(),
                None,
                created_at(),
                None,
                None,
            )],
            None,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_owner_on_contribution_header_fails_closed_without_audit() {
        let harness = service(
            Ok(contribution_for(other_id())),
            Ok(OnboardingAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn foreign_session_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(other_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_resolution_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                other_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_assignment_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(other_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_event_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(other_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_product_fact_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(other_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_exposure_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(other_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_completion_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(other_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_audit_row_fails_closed() {
        let mixed = OnboardingExportContribution::new(
            owner_id(),
            vec![session_for(owner_id())],
            vec![issued_resolution_for(
                owner_id(),
                binding(ISSUED_BINDING_SEED),
            )],
            Some(assignment_for(owner_id())),
            vec![event_for(owner_id())],
            vec![product_fact_for(owner_id())],
            Some(exposure_for(owner_id())),
            vec![completion_for(owner_id())],
            vec![audit_for(other_id())],
        );
        let harness = service(Ok(mixed), Ok(OnboardingAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn unavailable_repository_fails_closed_without_audit() {
        let harness = service(
            Err(OnboardingExportRepositoryError::Unavailable),
            Ok(OnboardingAuditAppended),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::Unavailable)
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn unavailable_export_audit_fails_closed_after_owner_scoped_load() {
        let harness = service(
            Ok(contribution_for(owner_id())),
            Err(OnboardingAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::AuditPersistenceUnavailable)
        );
    }

    #[test]
    fn debug_redacts_identifiers_binding_and_excludes_sqlx_hmac_and_tokens() {
        let contribution = contribution_for(owner_id());
        let issued_binding = binding(ISSUED_BINDING_SEED).to_canonical_uuid_text();
        let other_binding = binding(OTHER_BINDING_SEED).to_canonical_uuid_text();
        let rendered = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            command(),
            contribution,
            issued_resolution_for(owner_id(), binding(ISSUED_BINDING_SEED)),
            draft_resolution_for(owner_id()),
            event_for(owner_id()),
            audit_for(owner_id())
        );

        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(&issued_binding));
        assert!(!rendered.contains(&other_binding));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("hmac"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("timing_token"));
    }
}
