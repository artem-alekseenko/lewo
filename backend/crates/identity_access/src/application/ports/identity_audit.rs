//! Append-only identity audit application port.

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use thiserror::Error;

const MAX_AUDIT_LABEL_CHARS: usize = 64;
const MAX_AUDIT_VERSION_CHARS: usize = 128;
const MAX_AUDIT_DETAIL_VALUE_CHARS: usize = 128;

/// Fixed-bound audit label used for category, outcome, reason, and actor.
#[derive(Clone, PartialEq, Eq)]
pub struct IdentityAuditLabel(Box<str>);

impl IdentityAuditLabel {
    pub fn new(value: String) -> Result<Self, IdentityAuditError> {
        validate_text(&value, MAX_AUDIT_LABEL_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for IdentityAuditLabel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("IdentityAuditLabel(BOUNDED)")
    }
}

/// Fixed-bound rule version carried by an audit fact.
#[derive(Clone, PartialEq, Eq)]
pub struct IdentityAuditVersion(Box<str>);

impl IdentityAuditVersion {
    pub fn new(value: String) -> Result<Self, IdentityAuditError> {
        validate_text(&value, MAX_AUDIT_VERSION_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for IdentityAuditVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("IdentityAuditVersion(BOUNDED)")
    }
}

/// Fixed-bound value for an allowlisted audit-detail variant.
#[derive(Clone, PartialEq, Eq)]
pub struct IdentityAuditDetailValue(Box<str>);

impl IdentityAuditDetailValue {
    pub fn new(value: String) -> Result<Self, IdentityAuditError> {
        validate_text(&value, MAX_AUDIT_DETAIL_VALUE_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for IdentityAuditDetailValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("IdentityAuditDetailValue(BOUNDED)")
    }
}

/// Opaque correlation identifier; never a metric label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityAuditCorrelationId(pub [u8; 16]);

/// Typed allowlist of detail fields defined by the identity data model.
///
/// Values remain bounded strings because provenance/rule versions are external
/// vocabularies. Raw-subject exclusion is therefore enforced by the allowlisted
/// audit policy introduced in T085; this Phase 10 port and its adapter enforce
/// only the closed key set, fixed bounds, uniqueness, and serialized size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityAuditDetail {
    SourceVersion(IdentityAuditDetailValue),
    PolicyVersion(IdentityAuditDetailValue),
    Lifecycle(IdentityAuditDetailValue),
    ProductAccess(IdentityAuditDetailValue),
    RequiredConsent(IdentityAuditDetailValue),
    AdultEligibility(IdentityAuditDetailValue),
    MappingRuleVersion(IdentityAuditDetailValue),
}

impl IdentityAuditDetail {
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::SourceVersion(_) => "source_version",
            Self::PolicyVersion(_) => "policy_version",
            Self::Lifecycle(_) => "lifecycle",
            Self::ProductAccess(_) => "product_access",
            Self::RequiredConsent(_) => "required_consent",
            Self::AdultEligibility(_) => "adult_eligibility",
            Self::MappingRuleVersion(_) => "mapping_rule_version",
        }
    }

    #[must_use]
    pub fn value(&self) -> &IdentityAuditDetailValue {
        match self {
            Self::SourceVersion(value)
            | Self::PolicyVersion(value)
            | Self::Lifecycle(value)
            | Self::ProductAccess(value)
            | Self::RequiredConsent(value)
            | Self::AdultEligibility(value)
            | Self::MappingRuleVersion(value) => value,
        }
    }
}

/// Append-only audit write command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendIdentityAuditRecord {
    pub category: IdentityAuditLabel,
    pub outcome: IdentityAuditLabel,
    pub reason: IdentityAuditLabel,
    pub product_user_id: Option<ProductUserId>,
    pub correlation_id: Option<IdentityAuditCorrelationId>,
    pub actor_kind: IdentityAuditLabel,
    pub rule_version: IdentityAuditVersion,
    pub details: Vec<IdentityAuditDetail>,
}

/// Successful append result with no persistence identifiers exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityAuditAppended;

/// Bounded audit failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityAuditError {
    #[error("identity audit record is invalid")]
    InvalidRecord,
    #[error("identity audit repository unavailable")]
    Unavailable,
}

/// Append-only identity audit writer.
#[async_trait]
pub trait IdentityAudit: Send + Sync {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError>;
}

fn validate_text(value: &str, max_chars: usize) -> Result<(), IdentityAuditError> {
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(IdentityAuditError::InvalidRecord);
    }
    Ok(())
}
