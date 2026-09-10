//! Central identity audit policy (FR-SEC-004, FR-SEC-005, FR-OBS-004).
//!
//! This is the single place that translates identity application decisions into bounded,
//! redaction-safe audit records written through the [`IdentityAudit`] port. Use cases never
//! assemble audit records or category/reason strings themselves; they call one of the
//! methods below. Only the port's allowlisted detail vocabulary is used, so a raw external
//! subject, issuer, bearer token, trust material, or competing `ProductUser` identifier can
//! never enter an audit event. Mapping-conflict evidence deliberately carries no details:
//! it records only the bounded conflict classification (as the reason) and the request
//! correlation identifier so operators can see that a conflict occurred without being able
//! to reconstruct the conflicting identities.

use std::sync::Arc;
#[cfg(feature = "phase10-test-support")]
use std::sync::Mutex;

use shared_kernel::ProductUserId;

use crate::domain::eligibility::{ProductAccessDecision, RequiredConsentDecision};
use crate::domain::mapping_conflict::MappingConflict;
use crate::domain::product_user::{LifecycleAuthorization, PolicyLifecycle};

use super::ports::identity_audit::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditCorrelationId, IdentityAuditDetail,
    IdentityAuditDetailValue, IdentityAuditError, IdentityAuditLabel, IdentityAuditVersion,
};
use super::ports::mapping_repository::MappingRuleVersion;
use super::ports::provision_policy_principal::{
    AdultEligibilityDecision, ProvisionPolicyPrincipalResult,
};

// Bounded, stable audit categories. Distinct values preserve the difference between a
// security-relevant conflict, a normal denial, an unknown dependency decision, a lifecycle
// denial, an explicit non-rebinding deletion instruction, an owner deletion contribution,
// and a policy-principal provisioning change.
const CATEGORY_MAPPING_CONFLICT: &str = "mapping_conflict";
const CATEGORY_MAPPING_CREATION: &str = "mapping_creation";
const CATEGORY_ACCESS_DENIED: &str = "access_denied";
const CATEGORY_ACCESS_UNKNOWN: &str = "access_unknown";
const CATEGORY_CONSENT_DENIED: &str = "consent_denied";
const CATEGORY_CONSENT_UNKNOWN: &str = "consent_unknown";
const CATEGORY_LIFECYCLE_DENIED: &str = "lifecycle_denied";
const CATEGORY_DELETION_INSTRUCTION: &str = "deletion_instruction";
const CATEGORY_DATA_DELETION: &str = "data_deletion";
const CATEGORY_POLICY_PROVISIONING: &str = "policy_provisioning";

const OUTCOME_DENIED: &str = "denied";
const OUTCOME_UNAVAILABLE: &str = "unavailable";
const OUTCOME_CREATED: &str = "created";
const OUTCOME_UPDATED: &str = "updated";
const OUTCOME_COMPLETED: &str = "completed";
const OUTCOME_ALREADY_APPLIED: &str = "already_applied";

const REASON_FIRST_ACCESS: &str = "first_access";
const REASON_PRODUCT_ACCESS: &str = "product_access";
const REASON_REQUIRED_CONSENT: &str = "required_consent";
const REASON_NON_REBINDING_BLOCK: &str = "non_rebinding_block";
const REASON_OWNER_DELETION: &str = "owner_deletion";
const REASON_PROVISIONED: &str = "provisioned";

/// Bounded result of an owner deletion contribution (FR-SEC-007).
///
/// Details carry only the persisted denying lifecycle when known. No mapping, subject,
/// token, digest, `ProductUserId`, or other personal values can be represented here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityDeletionActionOutcome {
    Completed,
    AlreadyApplied,
}

impl IdentityDeletionActionOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => OUTCOME_COMPLETED,
            Self::AlreadyApplied => OUTCOME_ALREADY_APPLIED,
        }
    }
}

/// Snapshot of the bounded policy attributes recorded for a provisioning change.
///
/// Only bounded enum values and provenance/rule version strings are carried; no raw
/// upstream policy payload, external subject, or trust material is included.
#[derive(Debug, Clone)]
pub struct PolicyProvisioningAudit {
    pub result: ProvisionPolicyPrincipalResult,
    pub lifecycle: PolicyLifecycle,
    pub product_access: ProductAccessDecision,
    pub required_consent: RequiredConsentDecision,
    pub adult_eligibility: AdultEligibilityDecision,
    pub source_version: String,
    pub policy_version: String,
}

/// Test-only forced failure for one audit-record build (`phase10-test-support` only).
///
/// Unavailable in normal production builds. Does not expose arbitrary audit builders.
#[cfg(feature = "phase10-test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForcedAuditBuildFailure {
    DeletionInstruction,
    MappingCreated,
    OwnerDeletion,
}

/// Central translator from identity decisions to safe audit records.
#[derive(Clone)]
pub struct IdentityAuditPolicy {
    audit: Arc<dyn IdentityAudit>,
    actor_kind: IdentityAuditLabel,
    rule_version: IdentityAuditVersion,
    #[cfg(feature = "phase10-test-support")]
    forced_build_failure: Arc<Mutex<Option<ForcedAuditBuildFailure>>>,
}

impl IdentityAuditPolicy {
    /// Build a policy bound to one audit writer, actor kind, and audit rule version.
    pub fn new(
        audit: Arc<dyn IdentityAudit>,
        actor_kind: &str,
        rule_version: &str,
    ) -> Result<Self, IdentityAuditError> {
        Ok(Self {
            audit,
            actor_kind: IdentityAuditLabel::new(actor_kind.to_owned())?,
            rule_version: IdentityAuditVersion::new(rule_version.to_owned())?,
            #[cfg(feature = "phase10-test-support")]
            forced_build_failure: Arc::new(Mutex::new(None)),
        })
    }

    /// Force the next matching audit-record build to fail closed (`phase10-test-support`).
    #[cfg(feature = "phase10-test-support")]
    pub fn force_next_audit_build_failure(&self, failure: ForcedAuditBuildFailure) {
        *self
            .forced_build_failure
            .lock()
            .expect("forced audit build failure lock") = Some(failure);
    }

    #[cfg(feature = "phase10-test-support")]
    fn consume_forced_build_failure(
        &self,
        expected: ForcedAuditBuildFailure,
    ) -> Result<(), IdentityAuditError> {
        let mut guard = self
            .forced_build_failure
            .lock()
            .expect("forced audit build failure lock");
        if *guard == Some(expected) {
            *guard = None;
            return Err(IdentityAuditError::InvalidRecord);
        }
        Ok(())
    }

    /// Record a security-relevant identity-mapping conflict.
    ///
    /// The bounded conflict classification is the audit reason; no competing mapping
    /// identifiers or identity material are recorded. Owned exclusively by the
    /// mapping-conflict alert path so a conflict produces exactly one record per attempt.
    pub async fn record_mapping_conflict(
        &self,
        conflict: MappingConflict,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        self.append(
            CATEGORY_MAPPING_CONFLICT,
            OUTCOME_DENIED,
            conflict.kind().as_str(),
            None,
            correlation_id,
            Vec::new(),
        )
        .await
    }

    /// Record the atomic first-access creation of one product user and mapping.
    pub async fn record_mapping_created(
        &self,
        product_user_id: ProductUserId,
        mapping_rule_version: &MappingRuleVersion,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::MappingRuleVersion(IdentityAuditDetailValue::new(
            mapping_rule_version.as_str().to_owned(),
        )?);
        self.append(
            CATEGORY_MAPPING_CREATION,
            OUTCOME_CREATED,
            REASON_FIRST_ACCESS,
            Some(product_user_id),
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record an explicit product-access denial (`identity_not_mappable`).
    pub async fn record_access_denied(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
            ProductAccessDecision::Denied.as_str().to_owned(),
        )?);
        self.append(
            CATEGORY_ACCESS_DENIED,
            OUTCOME_DENIED,
            REASON_PRODUCT_ACCESS,
            None,
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record an unknown or unavailable product-access dependency decision (fail closed).
    pub async fn record_access_unknown(
        &self,
        decision: ProductAccessDecision,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
            decision.as_str().to_owned(),
        )?);
        self.append(
            CATEGORY_ACCESS_UNKNOWN,
            OUTCOME_UNAVAILABLE,
            REASON_PRODUCT_ACCESS,
            None,
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record an unsatisfied required-consent denial (`consent_required`).
    pub async fn record_consent_denied(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
            RequiredConsentDecision::Unsatisfied.as_str().to_owned(),
        )?);
        self.append(
            CATEGORY_CONSENT_DENIED,
            OUTCOME_DENIED,
            REASON_REQUIRED_CONSENT,
            None,
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record an unknown or unavailable required-consent dependency decision.
    pub async fn record_consent_unknown(
        &self,
        decision: RequiredConsentDecision,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
            decision.as_str().to_owned(),
        )?);
        self.append(
            CATEGORY_CONSENT_UNKNOWN,
            OUTCOME_UNAVAILABLE,
            REASON_REQUIRED_CONSENT,
            None,
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record a lifecycle denial for a disabled or deleted account (FR-AUTH-008).
    ///
    /// The persisted lifecycle string is recorded so operators can distinguish a disabled
    /// account from an in-progress or completed deletion; no other account metadata leaks.
    pub async fn record_lifecycle_denial(
        &self,
        lifecycle: PolicyLifecycle,
        authorization: LifecycleAuthorization,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let detail = IdentityAuditDetail::Lifecycle(IdentityAuditDetailValue::new(
            lifecycle.as_str().to_owned(),
        )?);
        let reason = match authorization {
            LifecycleAuthorization::Disabled => "disabled",
            LifecycleAuthorization::Deleted => "deleted",
            LifecycleAuthorization::Active => "active",
        };
        self.append(
            CATEGORY_LIFECYCLE_DENIED,
            OUTCOME_DENIED,
            reason,
            product_user_id,
            correlation_id,
            vec![detail],
        )
        .await
    }

    /// Record an owner-scoped deletion contribution (immediate denial + cleanup).
    ///
    /// The completion fact is unlinkable from [`ProductUserId`]: the audit write omits
    /// `identity_audit_records.product_user_id` so it cannot recreate an owner link after
    /// cleanup (FR-SEC-007, data-model identity_audit_records). The allowlisted lifecycle
    /// detail is the only optional payload. Binding, raw subject, token, and digest values
    /// cannot be supplied.
    pub async fn record_deletion_action(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
        outcome: IdentityDeletionActionOutcome,
        lifecycle: Option<PolicyLifecycle>,
    ) -> Result<(), IdentityAuditError> {
        let record = self.build_deletion_action_record(correlation_id, outcome, lifecycle)?;
        self.append_record(record).await
    }

    /// Record a non-rebinding block for a previously deleted external identity.
    pub async fn record_deletion_instruction(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        self.append(
            CATEGORY_DELETION_INSTRUCTION,
            OUTCOME_DENIED,
            REASON_NON_REBINDING_BLOCK,
            None,
            correlation_id,
            Vec::new(),
        )
        .await
    }

    /// Record a policy-principal provisioning change (creation or update only).
    pub async fn record_policy_provisioning(
        &self,
        event: &PolicyProvisioningAudit,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), IdentityAuditError> {
        let outcome = match event.result {
            ProvisionPolicyPrincipalResult::Created => OUTCOME_CREATED,
            ProvisionPolicyPrincipalResult::Updated => OUTCOME_UPDATED,
            // An idempotent no-op provisioning is not a change and is not audited.
            ProvisionPolicyPrincipalResult::Unchanged => return Ok(()),
        };
        let details = vec![
            IdentityAuditDetail::SourceVersion(IdentityAuditDetailValue::new(
                event.source_version.clone(),
            )?),
            IdentityAuditDetail::PolicyVersion(IdentityAuditDetailValue::new(
                event.policy_version.clone(),
            )?),
            IdentityAuditDetail::Lifecycle(IdentityAuditDetailValue::new(
                event.lifecycle.as_str().to_owned(),
            )?),
            IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
                event.product_access.as_str().to_owned(),
            )?),
            IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
                event.required_consent.as_str().to_owned(),
            )?),
            IdentityAuditDetail::AdultEligibility(IdentityAuditDetailValue::new(
                event.adult_eligibility.as_str().to_owned(),
            )?),
        ];
        self.append(
            CATEGORY_POLICY_PROVISIONING,
            outcome,
            REASON_PROVISIONED,
            None,
            correlation_id,
            details,
        )
        .await
    }

    async fn append(
        &self,
        category: &str,
        outcome: &str,
        reason: &str,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
        details: Vec<IdentityAuditDetail>,
    ) -> Result<(), IdentityAuditError> {
        let record = Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            category,
            outcome,
            reason,
            product_user_id,
            correlation_id,
            details,
        )?;
        self.audit.append(record).await.map(|_| ())
    }

    /// Persist one append-only audit record built by a typed builder.
    ///
    /// Crate-private so production callers outside this application module cannot bypass
    /// typed builders and append arbitrary categories, reasons, outcomes, or details.
    pub(crate) async fn append_record(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<(), IdentityAuditError> {
        self.audit.append(record).await.map(|_| ())
    }

    /// Build one append-only audit record without persisting it.
    ///
    /// Transactional use cases collect records and commit them through the unit-of-work port.
    pub fn build_mapping_conflict_record(
        &self,
        conflict: MappingConflict,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_MAPPING_CONFLICT,
            OUTCOME_DENIED,
            conflict.kind().as_str(),
            None,
            correlation_id,
            Vec::new(),
        )
    }

    pub fn build_mapping_created_record(
        &self,
        product_user_id: ProductUserId,
        mapping_rule_version: &MappingRuleVersion,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        #[cfg(feature = "phase10-test-support")]
        self.consume_forced_build_failure(ForcedAuditBuildFailure::MappingCreated)?;
        let detail = IdentityAuditDetail::MappingRuleVersion(IdentityAuditDetailValue::new(
            mapping_rule_version.as_str().to_owned(),
        )?);
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_MAPPING_CREATION,
            OUTCOME_CREATED,
            REASON_FIRST_ACCESS,
            Some(product_user_id),
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_access_denied_record(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        let detail = IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
            ProductAccessDecision::Denied.as_str().to_owned(),
        )?);
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_ACCESS_DENIED,
            OUTCOME_DENIED,
            REASON_PRODUCT_ACCESS,
            None,
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_access_unknown_record(
        &self,
        decision: ProductAccessDecision,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        let detail = IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
            decision.as_str().to_owned(),
        )?);
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_ACCESS_UNKNOWN,
            OUTCOME_UNAVAILABLE,
            REASON_PRODUCT_ACCESS,
            None,
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_consent_denied_record(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        let detail = IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
            RequiredConsentDecision::Unsatisfied.as_str().to_owned(),
        )?);
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_CONSENT_DENIED,
            OUTCOME_DENIED,
            REASON_REQUIRED_CONSENT,
            None,
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_consent_unknown_record(
        &self,
        decision: RequiredConsentDecision,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        let detail = IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
            decision.as_str().to_owned(),
        )?);
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_CONSENT_UNKNOWN,
            OUTCOME_UNAVAILABLE,
            REASON_REQUIRED_CONSENT,
            None,
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_lifecycle_denial_record(
        &self,
        lifecycle: PolicyLifecycle,
        authorization: LifecycleAuthorization,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        let detail = IdentityAuditDetail::Lifecycle(IdentityAuditDetailValue::new(
            lifecycle.as_str().to_owned(),
        )?);
        let reason = match authorization {
            LifecycleAuthorization::Disabled => "disabled",
            LifecycleAuthorization::Deleted => "deleted",
            LifecycleAuthorization::Active => "active",
        };
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_LIFECYCLE_DENIED,
            OUTCOME_DENIED,
            reason,
            product_user_id,
            correlation_id,
            vec![detail],
        )
    }

    pub fn build_deletion_action_record(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
        outcome: IdentityDeletionActionOutcome,
        lifecycle: Option<PolicyLifecycle>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        #[cfg(feature = "phase10-test-support")]
        self.consume_forced_build_failure(ForcedAuditBuildFailure::OwnerDeletion)?;
        let details = match lifecycle {
            Some(lifecycle) => vec![IdentityAuditDetail::Lifecycle(
                IdentityAuditDetailValue::new(lifecycle.as_str().to_owned())?,
            )],
            None => Vec::new(),
        };
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_DATA_DELETION,
            outcome.as_str(),
            REASON_OWNER_DELETION,
            None,
            correlation_id,
            details,
        )
    }

    pub fn build_deletion_instruction_record(
        &self,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        #[cfg(feature = "phase10-test-support")]
        self.consume_forced_build_failure(ForcedAuditBuildFailure::DeletionInstruction)?;
        Self::build_record(
            &self.actor_kind,
            &self.rule_version,
            CATEGORY_DELETION_INSTRUCTION,
            OUTCOME_DENIED,
            REASON_NON_REBINDING_BLOCK,
            None,
            correlation_id,
            Vec::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_record(
        actor_kind: &IdentityAuditLabel,
        rule_version: &IdentityAuditVersion,
        category: &str,
        outcome: &str,
        reason: &str,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
        details: Vec<IdentityAuditDetail>,
    ) -> Result<AppendIdentityAuditRecord, IdentityAuditError> {
        Ok(AppendIdentityAuditRecord {
            category: IdentityAuditLabel::new(category.to_owned())?,
            outcome: IdentityAuditLabel::new(outcome.to_owned())?,
            reason: IdentityAuditLabel::new(reason.to_owned())?,
            product_user_id,
            correlation_id,
            actor_kind: actor_kind.clone(),
            rule_version: rule_version.clone(),
            details,
        })
    }

    pub fn actor_kind(&self) -> &IdentityAuditLabel {
        &self.actor_kind
    }

    pub fn rule_version(&self) -> &IdentityAuditVersion {
        &self.rule_version
    }

    pub fn build_policy_provisioning_record(
        &self,
        event: &PolicyProvisioningAudit,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<Option<AppendIdentityAuditRecord>, IdentityAuditError> {
        build_provisioning_audit_record(
            event,
            self.actor_kind.clone(),
            self.rule_version.clone(),
            correlation_id,
        )
    }
}

/// Build one provisioning audit record from bounded attributes and audit metadata.
pub fn build_provisioning_audit_record(
    event: &PolicyProvisioningAudit,
    actor_kind: IdentityAuditLabel,
    rule_version: IdentityAuditVersion,
    correlation_id: Option<IdentityAuditCorrelationId>,
) -> Result<Option<AppendIdentityAuditRecord>, IdentityAuditError> {
    let outcome = match event.result {
        ProvisionPolicyPrincipalResult::Created => OUTCOME_CREATED,
        ProvisionPolicyPrincipalResult::Updated => OUTCOME_UPDATED,
        ProvisionPolicyPrincipalResult::Unchanged => return Ok(None),
    };
    let details = vec![
        IdentityAuditDetail::SourceVersion(IdentityAuditDetailValue::new(
            event.source_version.clone(),
        )?),
        IdentityAuditDetail::PolicyVersion(IdentityAuditDetailValue::new(
            event.policy_version.clone(),
        )?),
        IdentityAuditDetail::Lifecycle(IdentityAuditDetailValue::new(
            event.lifecycle.as_str().to_owned(),
        )?),
        IdentityAuditDetail::ProductAccess(IdentityAuditDetailValue::new(
            event.product_access.as_str().to_owned(),
        )?),
        IdentityAuditDetail::RequiredConsent(IdentityAuditDetailValue::new(
            event.required_consent.as_str().to_owned(),
        )?),
        IdentityAuditDetail::AdultEligibility(IdentityAuditDetailValue::new(
            event.adult_eligibility.as_str().to_owned(),
        )?),
    ];
    Ok(Some(AppendIdentityAuditRecord {
        category: IdentityAuditLabel::new(CATEGORY_POLICY_PROVISIONING.to_owned())?,
        outcome: IdentityAuditLabel::new(outcome.to_owned())?,
        reason: IdentityAuditLabel::new(REASON_PROVISIONED.to_owned())?,
        product_user_id: None,
        correlation_id,
        actor_kind,
        rule_version,
        details,
    }))
}
