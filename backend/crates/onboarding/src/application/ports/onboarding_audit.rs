//! Append-only onboarding audit application port.
//!
//! This boundary owns the write command for screen/experiment safety audit facts
//! (FR-SEC-004, ADR-0001, data-model `onboarding.onboarding_audit_records`). Audit
//! application policy, SQLx persistence, and production flow wiring remain deferred.
//!
//! The surface carries only bounded, provider-neutral values and deliberately has no
//! `AccountBindingId`, selected-language value, bearer token, raw external subject,
//! trust material, or persistence framework type.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

const MAX_AUDIT_LABEL_CHARS: usize = 64;
const MAX_AUDIT_VERSION_CHARS: usize = 128;
const MAX_AUDIT_DETAIL_VALUE_CHARS: usize = 128;

/// Fixed-bound audit label used for category, outcome, and reason.
#[derive(Clone, PartialEq, Eq)]
pub struct OnboardingAuditLabel(Box<str>);

impl OnboardingAuditLabel {
    pub fn new(value: String) -> Result<Self, OnboardingAuditError> {
        validate_text(&value, MAX_AUDIT_LABEL_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for OnboardingAuditLabel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditLabel(BOUNDED)")
    }
}

/// Fixed-bound rule version carried by an audit fact.
#[derive(Clone, PartialEq, Eq)]
pub struct OnboardingAuditVersion(Box<str>);

impl OnboardingAuditVersion {
    pub fn new(value: String) -> Result<Self, OnboardingAuditError> {
        validate_text(&value, MAX_AUDIT_VERSION_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for OnboardingAuditVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditVersion(BOUNDED)")
    }
}

/// Fixed-bound value for an allowlisted onboarding audit detail.
#[derive(Clone, PartialEq, Eq)]
pub struct OnboardingAuditDetailValue(Box<str>);

impl OnboardingAuditDetailValue {
    pub fn new(value: String) -> Result<Self, OnboardingAuditError> {
        validate_text(&value, MAX_AUDIT_DETAIL_VALUE_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for OnboardingAuditDetailValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditDetailValue(BOUNDED)")
    }
}

/// Opaque issued-document identifier used only for audit association.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OnboardingAuditDocumentId([u8; 16]);

impl OnboardingAuditDocumentId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for OnboardingAuditDocumentId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditDocumentId(REDACTED)")
    }
}

/// Opaque assignment identifier used only for audit association.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OnboardingAuditAssignmentId([u8; 16]);

impl OnboardingAuditAssignmentId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for OnboardingAuditAssignmentId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditAssignmentId(REDACTED)")
    }
}

/// Opaque correlation identifier; never a metric label or ordinary log field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OnboardingAuditCorrelationId([u8; 16]);

impl OnboardingAuditCorrelationId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for OnboardingAuditCorrelationId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OnboardingAuditCorrelationId(REDACTED)")
    }
}

/// Closed set of non-language metadata keys admitted to onboarding audit details.
///
/// The application audit policy owns the value vocabulary and must not encode selected
/// language values, an account binding, tokens, raw subjects, or trust material in these
/// bounded strings. The port and a later adapter enforce only the closed key set, fixed
/// bounds, uniqueness, and serialized size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnboardingAuditDetail {
    ErrorCode(OnboardingAuditDetailValue),
    FallbackKind(OnboardingAuditDetailValue),
    AssignmentDecision(OnboardingAuditDetailValue),
    TimingMode(OnboardingAuditDetailValue),
    TimingRuleVersion(OnboardingAuditDetailValue),
    EventResult(OnboardingAuditDetailValue),
    ExperimentDecision(OnboardingAuditDetailValue),
    ExperimentVersion(OnboardingAuditDetailValue),
    RetentionAction(OnboardingAuditDetailValue),
}

impl OnboardingAuditDetail {
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::ErrorCode(_) => "error_code",
            Self::FallbackKind(_) => "fallback_kind",
            Self::AssignmentDecision(_) => "assignment_decision",
            Self::TimingMode(_) => "timing_mode",
            Self::TimingRuleVersion(_) => "timing_rule_version",
            Self::EventResult(_) => "event_result",
            Self::ExperimentDecision(_) => "experiment_decision",
            Self::ExperimentVersion(_) => "experiment_version",
            Self::RetentionAction(_) => "retention_action",
        }
    }

    #[must_use]
    pub fn value(&self) -> &OnboardingAuditDetailValue {
        match self {
            Self::ErrorCode(value)
            | Self::FallbackKind(value)
            | Self::AssignmentDecision(value)
            | Self::TimingMode(value)
            | Self::TimingRuleVersion(value)
            | Self::EventResult(value)
            | Self::ExperimentDecision(value)
            | Self::ExperimentVersion(value)
            | Self::RetentionAction(value) => value,
        }
    }
}

/// Append-only onboarding audit write command.
///
/// `audit_id` and `occurred_at` are server-generated persistence concerns and are not
/// accepted from callers. Identifiers are access-controlled association keys, never
/// metric labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendOnboardingAuditRecord {
    pub category: OnboardingAuditLabel,
    pub outcome: OnboardingAuditLabel,
    pub reason: OnboardingAuditLabel,
    pub product_user_id: Option<ProductUserId>,
    pub document_id: Option<OnboardingAuditDocumentId>,
    pub assignment_id: Option<OnboardingAuditAssignmentId>,
    pub correlation_id: Option<OnboardingAuditCorrelationId>,
    pub rule_version: OnboardingAuditVersion,
    pub details: Vec<OnboardingAuditDetail>,
}

/// Successful append result with no persistence identifier exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnboardingAuditAppended;

/// Bounded onboarding audit failures with no storage or owner details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OnboardingAuditError {
    #[error("onboarding audit record is invalid")]
    InvalidRecord,
    #[error("onboarding audit repository unavailable")]
    Unavailable,
}

/// Append-only onboarding audit writer owned by the `onboarding` module.
#[async_trait]
pub trait OnboardingAudit: Send + Sync {
    async fn append(
        &self,
        record: AppendOnboardingAuditRecord,
    ) -> Result<OnboardingAuditAppended, OnboardingAuditError>;
}

fn validate_text(value: &str, max_chars: usize) -> Result<(), OnboardingAuditError> {
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(OnboardingAuditError::InvalidRecord);
    }
    Ok(())
}
