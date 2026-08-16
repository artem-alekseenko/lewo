//! Append-only profile audit application port.
//!
//! Audit policy and persistence belong to separate application and infrastructure
//! adapters. This boundary carries only bounded, provider-neutral values and deliberately
//! has no `AccountBindingId`, selected-language value, raw mutation body, or persistence
//! framework type in its surface.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

const MAX_AUDIT_LABEL_CHARS: usize = 64;
const MAX_AUDIT_VERSION_CHARS: usize = 128;
const MAX_AUDIT_DETAIL_VALUE_CHARS: usize = 128;

/// Fixed-bound audit label used for category, outcome, and reason.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileAuditLabel(Box<str>);

impl ProfileAuditLabel {
    pub fn new(value: String) -> Result<Self, ProfileAuditError> {
        validate_text(&value, MAX_AUDIT_LABEL_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for ProfileAuditLabel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ProfileAuditLabel(BOUNDED)")
    }
}

/// Fixed-bound rule version carried by an audit fact.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileAuditVersion(Box<str>);

impl ProfileAuditVersion {
    pub fn new(value: String) -> Result<Self, ProfileAuditError> {
        validate_text(&value, MAX_AUDIT_VERSION_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for ProfileAuditVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ProfileAuditVersion(BOUNDED)")
    }
}

/// Fixed-bound value for an allowlisted profile audit detail.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileAuditDetailValue(Box<str>);

impl ProfileAuditDetailValue {
    pub fn new(value: String) -> Result<Self, ProfileAuditError> {
        validate_text(&value, MAX_AUDIT_DETAIL_VALUE_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for ProfileAuditDetailValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ProfileAuditDetailValue(BOUNDED)")
    }
}

/// Opaque client-generated operation identifier used only for audit association.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileAuditOperationId([u8; 16]);

impl ProfileAuditOperationId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for ProfileAuditOperationId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ProfileAuditOperationId(REDACTED)")
    }
}

/// Opaque correlation identifier; never a metric label or ordinary log field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileAuditCorrelationId([u8; 16]);

impl ProfileAuditCorrelationId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for ProfileAuditCorrelationId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ProfileAuditCorrelationId(REDACTED)")
    }
}

/// Closed set of non-language metadata keys admitted to profile audit details.
///
/// The application audit policy owns the value vocabulary and must not encode selected
/// language values, a raw mutation body, or an account binding in these bounded strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileAuditDetail {
    OperationState(ProfileAuditDetailValue),
    MutationResult(ProfileAuditDetailValue),
    ErrorCode(ProfileAuditDetailValue),
    ObservedVersion(ProfileAuditDetailValue),
    CurrentVersion(ProfileAuditDetailValue),
    ResultingVersion(ProfileAuditDetailValue),
    CatalogueVersion(ProfileAuditDetailValue),
    NormalizationRuleVersion(ProfileAuditDetailValue),
    RetentionAction(ProfileAuditDetailValue),
}

impl ProfileAuditDetail {
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::OperationState(_) => "operation_state",
            Self::MutationResult(_) => "mutation_result",
            Self::ErrorCode(_) => "error_code",
            Self::ObservedVersion(_) => "observed_version",
            Self::CurrentVersion(_) => "current_version",
            Self::ResultingVersion(_) => "resulting_version",
            Self::CatalogueVersion(_) => "catalogue_version",
            Self::NormalizationRuleVersion(_) => "normalization_rule_version",
            Self::RetentionAction(_) => "retention_action",
        }
    }

    #[must_use]
    pub fn value(&self) -> &ProfileAuditDetailValue {
        match self {
            Self::OperationState(value)
            | Self::MutationResult(value)
            | Self::ErrorCode(value)
            | Self::ObservedVersion(value)
            | Self::CurrentVersion(value)
            | Self::ResultingVersion(value)
            | Self::CatalogueVersion(value)
            | Self::NormalizationRuleVersion(value)
            | Self::RetentionAction(value) => value,
        }
    }
}

/// Append-only profile audit write command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendProfileAuditRecord {
    pub category: ProfileAuditLabel,
    pub outcome: ProfileAuditLabel,
    pub reason: ProfileAuditLabel,
    pub product_user_id: Option<ProductUserId>,
    pub operation_id: Option<ProfileAuditOperationId>,
    pub correlation_id: Option<ProfileAuditCorrelationId>,
    pub rule_version: ProfileAuditVersion,
    pub details: Vec<ProfileAuditDetail>,
}

/// Successful append result with no persistence identifier exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileAuditAppended;

/// Bounded profile audit failures with no storage or owner details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileAuditError {
    #[error("profile audit record is invalid")]
    InvalidRecord,
    #[error("profile audit repository unavailable")]
    Unavailable,
}

/// Append-only profile audit writer owned by the `language_profile` module.
#[async_trait]
pub trait ProfileAudit: Send + Sync {
    async fn append(
        &self,
        record: AppendProfileAuditRecord,
    ) -> Result<ProfileAuditAppended, ProfileAuditError>;
}

fn validate_text(value: &str, max_chars: usize) -> Result<(), ProfileAuditError> {
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(ProfileAuditError::InvalidRecord);
    }
    Ok(())
}
