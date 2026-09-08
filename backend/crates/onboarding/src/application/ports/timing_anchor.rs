//! Application issuance port for assigned-delivery timing anchors (ADR-0005).
//!
//! Composition issues an HS256 timing anchor only after sticky assignment. The
//! port contains application and domain types only; key rings, JWS encoding, and
//! HMAC secrets remain adapter concerns (ADR-0001, RV-SEC-007).

use std::fmt;

use shared_kernel::{AccountBindingId, ServerInstant};
use thiserror::Error;

use super::assignment_repository::{ExperimentAssignmentId, ExperimentAssignmentVariant};
use super::experiment_configuration_repository::{
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
};
use crate::domain::screen_document::{
    CorrelationId, OnboardingSessionId, SchemaVersion, ScreenDocumentId,
};

/// Assigned-delivery issuance inputs. Assignment identity and variant are required.
#[derive(Clone, PartialEq, Eq)]
pub struct IssueTimingAnchorCommand {
    document_id: ScreenDocumentId,
    account_binding_id: AccountBindingId,
    session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
    experiment_id: LanguageProfileOnboardingExperimentId,
    experiment_version: LanguageProfileOnboardingExperimentVersion,
    document_issued_at: ServerInstant,
    document_expires_at: ServerInstant,
    schema_version: SchemaVersion,
    allowlist_version: u32,
}

impl IssueTimingAnchorCommand {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        session_id: OnboardingSessionId,
        correlation_id: CorrelationId,
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        document_issued_at: ServerInstant,
        document_expires_at: ServerInstant,
        schema_version: SchemaVersion,
        allowlist_version: u32,
    ) -> Self {
        Self {
            document_id,
            account_binding_id,
            session_id,
            correlation_id,
            assignment_id,
            variant,
            experiment_id,
            experiment_version,
            document_issued_at,
            document_expires_at,
            schema_version,
            allowlist_version,
        }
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
    pub const fn session_id(&self) -> OnboardingSessionId {
        self.session_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn assignment_id(&self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub const fn variant(&self) -> ExperimentAssignmentVariant {
        self.variant
    }

    #[must_use]
    pub const fn experiment_id(&self) -> LanguageProfileOnboardingExperimentId {
        self.experiment_id
    }

    #[must_use]
    pub const fn experiment_version(&self) -> LanguageProfileOnboardingExperimentVersion {
        self.experiment_version
    }

    #[must_use]
    pub const fn document_issued_at(&self) -> ServerInstant {
        self.document_issued_at
    }

    #[must_use]
    pub const fn document_expires_at(&self) -> ServerInstant {
        self.document_expires_at
    }

    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn allowlist_version(&self) -> u32 {
        self.allowlist_version
    }
}

impl fmt::Debug for IssueTimingAnchorCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssueTimingAnchorCommand")
            .field("document_id", &self.document_id)
            .field("account_binding_id", &"REDACTED")
            .field("session_id", &self.session_id)
            .field("correlation_id", &self.correlation_id)
            .field("assignment_id", &self.assignment_id)
            .field("variant", &self.variant)
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("document_issued_at", &self.document_issued_at)
            .field("document_expires_at", &self.document_expires_at)
            .field("schema_version", &self.schema_version)
            .field("allowlist_version", &self.allowlist_version)
            .finish()
    }
}

/// TypeSpec `TimingAnchor` fields returned to composition. Token bytes are never in Debug.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedScreenTimingAnchor {
    token: Box<str>,
    anchor_id: [u8; 16],
    anchored_at: ServerInstant,
    expires_at: ServerInstant,
    key_id: Box<str>,
}

impl IssuedScreenTimingAnchor {
    #[must_use]
    pub fn new(
        token: impl Into<Box<str>>,
        anchor_id: [u8; 16],
        anchored_at: ServerInstant,
        expires_at: ServerInstant,
        key_id: impl Into<Box<str>>,
    ) -> Self {
        Self {
            token: token.into(),
            anchor_id,
            anchored_at,
            expires_at,
            key_id: key_id.into(),
        }
    }

    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    #[must_use]
    pub const fn anchor_id(&self) -> [u8; 16] {
        self.anchor_id
    }

    #[must_use]
    pub const fn anchored_at(&self) -> ServerInstant {
        self.anchored_at
    }

    #[must_use]
    pub const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }

    #[must_use]
    pub fn key_id(&self) -> &str {
        &self.key_id
    }
}

impl fmt::Debug for IssuedScreenTimingAnchor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedScreenTimingAnchor")
            .field("token", &"REDACTED")
            .field("anchor_id", &"REDACTED")
            .field("anchored_at", &self.anchored_at)
            .field("expires_at", &self.expires_at)
            .field("key_id", &"REDACTED")
            .finish()
    }
}

/// Fail-closed issuance failure. Key material and token bytes are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IssueTimingAnchorError {
    #[error("timing-anchor issuance is unavailable")]
    Unavailable,
}

/// Issues compact HS256 timing anchors for assigned ScreenDocument delivery only.
pub trait TimingAnchorIssuer: Send + Sync {
    /// Issue a bound timing anchor. Callers must not request an anchor for guided delivery.
    fn issue(
        &self,
        command: &IssueTimingAnchorCommand,
    ) -> Result<IssuedScreenTimingAnchor, IssueTimingAnchorError>;
}

/// Expected bindings for exposure-event verification. Composition supplies the
/// issued document's server-known values; client event fields are never authority
/// for `AccountBindingId` (ADR-0007).
#[derive(Clone, PartialEq, Eq)]
pub struct VerifyTimingAnchorCommand {
    token: Box<str>,
    document_id: ScreenDocumentId,
    account_binding_id: AccountBindingId,
    session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
    assignment_id: ExperimentAssignmentId,
    variant: ExperimentAssignmentVariant,
    document_expires_at: ServerInstant,
    schema_version: SchemaVersion,
    allowlist_version: u32,
}

impl VerifyTimingAnchorCommand {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        token: impl Into<Box<str>>,
        document_id: ScreenDocumentId,
        account_binding_id: AccountBindingId,
        session_id: OnboardingSessionId,
        correlation_id: CorrelationId,
        assignment_id: ExperimentAssignmentId,
        variant: ExperimentAssignmentVariant,
        document_expires_at: ServerInstant,
        schema_version: SchemaVersion,
        allowlist_version: u32,
    ) -> Self {
        Self {
            token: token.into(),
            document_id,
            account_binding_id,
            session_id,
            correlation_id,
            assignment_id,
            variant,
            document_expires_at,
            schema_version,
            allowlist_version,
        }
    }

    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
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
    pub const fn session_id(&self) -> OnboardingSessionId {
        self.session_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn assignment_id(&self) -> ExperimentAssignmentId {
        self.assignment_id
    }

    #[must_use]
    pub const fn variant(&self) -> ExperimentAssignmentVariant {
        self.variant
    }

    #[must_use]
    pub const fn document_expires_at(&self) -> ServerInstant {
        self.document_expires_at
    }

    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn allowlist_version(&self) -> u32 {
        self.allowlist_version
    }
}

impl fmt::Debug for VerifyTimingAnchorCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifyTimingAnchorCommand")
            .field("token", &"REDACTED")
            .field("document_id", &self.document_id)
            .field("account_binding_id", &"REDACTED")
            .field("session_id", &self.session_id)
            .field("correlation_id", &self.correlation_id)
            .field("assignment_id", &self.assignment_id)
            .field("variant", &self.variant)
            .field("document_expires_at", &self.document_expires_at)
            .field("schema_version", &self.schema_version)
            .field("allowlist_version", &self.allowlist_version)
            .finish()
    }
}

/// Cryptographic verification outcome. Timing-window classification uses these facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingAnchorVerifyOutcome {
    /// Signature, purpose, key, and bindings matched. Timing fields feed classification.
    Verified {
        anchor_id: [u8; 16],
        anchored_at: ServerInstant,
        document_expires_at: ServerInstant,
        evidence_deadline: ServerInstant,
    },
    /// Client evidence failed closed as diagnostic-only (FR-EXP-010).
    Diagnostic { reason: TimingAnchorDiagnostic },
}

/// Bounded verification failures mapped to TypeSpec `DiagnosticOnlyReason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingAnchorDiagnostic {
    AnchorInvalid,
    AnchorExpired,
    AnchorBindingMismatch,
}

impl TimingAnchorDiagnostic {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AnchorInvalid => "anchor_invalid",
            Self::AnchorExpired => "anchor_expired",
            Self::AnchorBindingMismatch => "anchor_binding_mismatch",
        }
    }
}

/// Fail-closed verifier unavailability. Token bytes are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum VerifyTimingAnchorError {
    #[error("timing-anchor verification is unavailable")]
    Unavailable,
}

/// Verifies compact HS256 timing anchors for exposure ingestion.
pub trait TimingAnchorVerifier: Send + Sync {
    /// Verify algorithm, type, issuer, audience, purpose, key, and bindings.
    fn verify(
        &self,
        command: &VerifyTimingAnchorCommand,
    ) -> Result<TimingAnchorVerifyOutcome, VerifyTimingAnchorError>;
}

/// Issuer that never produces an anchor. Guided-only tests use this so composition
/// never imports infrastructure crypto.
#[derive(Debug, Default, Clone, Copy)]
pub struct RejectingTimingAnchorIssuer;

impl TimingAnchorIssuer for RejectingTimingAnchorIssuer {
    fn issue(
        &self,
        _command: &IssueTimingAnchorCommand,
    ) -> Result<IssuedScreenTimingAnchor, IssueTimingAnchorError> {
        Err(IssueTimingAnchorError::Unavailable)
    }
}
