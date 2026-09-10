//! Central profile audit policy (FR-SEC-004, FR-SEC-005).
//!
//! This module translates profile application decisions into bounded audit records. It
//! deliberately accepts only typed outcomes, numeric versions, opaque audit identifiers,
//! and [`LanguageSet`] metadata. Selected language values, raw mutation bodies,
//! `AccountBindingId`, bearer tokens, external subjects, and trust material cannot enter
//! the policy API.

use std::sync::Arc;

use shared_kernel::ProductUserId;

use crate::domain::language_set::{LanguageSet, LanguageSetVersion};

use super::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditCorrelationId, ProfileAuditDetail,
    ProfileAuditDetailValue, ProfileAuditError, ProfileAuditLabel, ProfileAuditOperationId,
    ProfileAuditVersion,
};

const CATEGORY_OPERATION_AUTHORIZATION: &str = "operation_authorization";
const CATEGORY_PROFILE_CHANGE: &str = "profile_change";
const CATEGORY_OWNERSHIP_DENIAL: &str = "ownership_denial";
const CATEGORY_OPERATION_ID_CONFLICT: &str = "operation_id_conflict";
const CATEGORY_OPERATION_EXPIRY: &str = "operation_expiry";
const CATEGORY_PROFILE_INTEGRITY: &str = "profile_integrity";
const CATEGORY_OPERATION_COMPACTION: &str = "operation_compaction";
const CATEGORY_DATA_EXPORT: &str = "data_export";
const CATEGORY_DATA_DELETION: &str = "data_deletion";

const OUTCOME_CREATED: &str = "created";
const OUTCOME_EXISTING: &str = "existing";
const OUTCOME_ACCEPTED: &str = "accepted";
const OUTCOME_UNCHANGED: &str = "unchanged";
const OUTCOME_REJECTED: &str = "rejected";
const OUTCOME_EXPIRED: &str = "expired";
const OUTCOME_REUSED: &str = "reused";
const OUTCOME_VERSION_CONFLICT: &str = "version_conflict";

const REASON_OPERATION_AUTHORIZED: &str = "operation_authorized";
const REASON_OPERATION_ALREADY_AUTHORIZED: &str = "operation_already_authorized";
const REASON_PROFILE_MUTATED: &str = "profile_mutated";
const REASON_PROFILE_UNCHANGED: &str = "profile_unchanged";
const REASON_VALIDATION_FAILED: &str = "validation_failed";
const REASON_RESOURCE_NOT_FOUND: &str = "resource_not_found";
const REASON_ACCOUNT_ACCESS_UNAVAILABLE: &str = "account_access_unavailable";
const REASON_OPERATION_EXPIRED: &str = "operation_expired";
const REASON_OPERATION_IDENTIFIER_REUSED: &str = "operation_identifier_reused";
const REASON_LANGUAGE_SET_VERSION_CONFLICT: &str = "language_set_version_conflict";
const REASON_RETENTION_POLICY: &str = "retention_policy";
const REASON_OWNER_EXPORT: &str = "owner_export";
const REASON_OWNER_DELETION: &str = "owner_deletion";

/// Whether authorization created a new operation or returned the existing authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOperationAuthorization {
    Created,
    Existing,
}

impl ProfileOperationAuthorization {
    const fn outcome(self) -> &'static str {
        match self {
            Self::Created => OUTCOME_CREATED,
            Self::Existing => OUTCOME_EXISTING,
        }
    }

    const fn reason(self) -> &'static str {
        match self {
            Self::Created => REASON_OPERATION_AUTHORIZED,
            Self::Existing => REASON_OPERATION_ALREADY_AUTHORIZED,
        }
    }
}

/// Closed set of bounded mutation rejection codes admitted to profile audit details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileMutationRejection {
    NativeLanguageRequired,
    LearningLanguageRequired,
    NativeLanguageIsTarget,
    TargetLanguageRequired,
    TargetLanguageLimitExceeded,
    DuplicateTargetLanguage,
    UnsupportedLanguage,
    WritingSystemRequired,
    InputLimitExceeded,
    OwnershipDenied,
    IntegrityUnavailable,
}

impl ProfileMutationRejection {
    /// Stable bounded error code; never includes a selected language value.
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
            Self::InputLimitExceeded => "input_limit_exceeded",
            Self::OwnershipDenied => REASON_RESOURCE_NOT_FOUND,
            Self::IntegrityUnavailable => REASON_ACCOUNT_ACCESS_UNAVAILABLE,
        }
    }

    const fn category(self) -> &'static str {
        match self {
            Self::OwnershipDenied => CATEGORY_OWNERSHIP_DENIAL,
            Self::IntegrityUnavailable => CATEGORY_PROFILE_INTEGRITY,
            _ => CATEGORY_PROFILE_CHANGE,
        }
    }

    const fn reason(self) -> &'static str {
        match self {
            Self::OwnershipDenied => REASON_RESOURCE_NOT_FOUND,
            Self::IntegrityUnavailable => REASON_ACCOUNT_ACCESS_UNAVAILABLE,
            _ => REASON_VALIDATION_FAILED,
        }
    }
}

/// Result of an idempotent operation-compaction attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileCompactionOutcome {
    Compacted,
    AlreadyCompacted,
    NotYetEligible,
}

impl ProfileCompactionOutcome {
    /// Stable bounded outcome value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compacted => "compacted",
            Self::AlreadyCompacted => "already_compacted",
            Self::NotYetEligible => "not_yet_eligible",
        }
    }
}

/// Bounded result of an owner export or deletion contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileDataActionOutcome {
    Completed,
    AlreadyApplied,
    Failed,
}

impl ProfileDataActionOutcome {
    /// Stable bounded outcome value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::AlreadyApplied => "already_applied",
            Self::Failed => "failed",
        }
    }
}

/// Central translator from profile decisions to redaction-safe audit records.
#[derive(Clone)]
pub struct ProfileAuditPolicy {
    audit: Arc<dyn ProfileAudit>,
    rule_version: ProfileAuditVersion,
}

impl ProfileAuditPolicy {
    /// Build a policy bound to one append-only audit writer and audit-rule version.
    pub fn new(
        audit: Arc<dyn ProfileAudit>,
        rule_version: &str,
    ) -> Result<Self, ProfileAuditError> {
        Ok(Self {
            audit,
            rule_version: ProfileAuditVersion::new(rule_version.to_owned())?,
        })
    }

    /// Record creation or exact reuse of a profile-operation authorization.
    pub async fn record_operation_authorized(
        &self,
        authorization: ProfileOperationAuthorization,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_operation_authorized_record(
            authorization,
            product_user_id,
            operation_id,
            correlation_id,
        )?)
        .await
    }

    /// Build an authorization audit record for use by a caller-owned transaction.
    pub fn build_operation_authorized_record(
        &self,
        authorization: ProfileOperationAuthorization,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let details = vec![detail(ProfileAuditDetail::OperationState, "authorized")?];
        self.build_record(
            CATEGORY_OPERATION_AUTHORIZATION,
            authorization.outcome(),
            authorization.reason(),
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record an accepted changed mutation without exposing its selected languages.
    pub async fn record_mutation_accepted(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        resulting_set: &LanguageSet,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_accepted_record(
            product_user_id,
            operation_id,
            correlation_id,
            observed_version,
            resulting_set,
        )?)
        .await
    }

    /// Build an accepted mutation record for atomic persistence with the profile change.
    pub fn build_mutation_accepted_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        resulting_set: &LanguageSet,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let mut details = vec![detail(ProfileAuditDetail::MutationResult, "changed")?];
        push_optional_version(
            &mut details,
            observed_version,
            ProfileAuditDetail::ObservedVersion,
        )?;
        details.extend([
            detail(
                ProfileAuditDetail::ResultingVersion,
                &resulting_set.version().get().to_string(),
            )?,
            detail(
                ProfileAuditDetail::CatalogueVersion,
                &resulting_set.catalogue_version().get().to_string(),
            )?,
            detail(
                ProfileAuditDetail::NormalizationRuleVersion,
                resulting_set.normalization_rule_version(),
            )?,
        ]);
        self.build_record(
            CATEGORY_PROFILE_CHANGE,
            OUTCOME_ACCEPTED,
            REASON_PROFILE_MUTATED,
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record a semantically unchanged mutation.
    pub async fn record_mutation_unchanged(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        current_set: &LanguageSet,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_unchanged_record(
            product_user_id,
            operation_id,
            correlation_id,
            observed_version,
            current_set,
        )?)
        .await
    }

    /// Build an unchanged mutation record for atomic persistence with its terminal result.
    pub fn build_mutation_unchanged_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        current_set: &LanguageSet,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let mut details = vec![detail(
            ProfileAuditDetail::MutationResult,
            OUTCOME_UNCHANGED,
        )?];
        push_optional_version(
            &mut details,
            observed_version,
            ProfileAuditDetail::ObservedVersion,
        )?;
        details.extend([
            detail(
                ProfileAuditDetail::CurrentVersion,
                &current_set.version().get().to_string(),
            )?,
            detail(
                ProfileAuditDetail::ResultingVersion,
                &current_set.version().get().to_string(),
            )?,
            detail(
                ProfileAuditDetail::CatalogueVersion,
                &current_set.catalogue_version().get().to_string(),
            )?,
            detail(
                ProfileAuditDetail::NormalizationRuleVersion,
                current_set.normalization_rule_version(),
            )?,
        ]);
        self.build_record(
            CATEGORY_PROFILE_CHANGE,
            OUTCOME_UNCHANGED,
            REASON_PROFILE_UNCHANGED,
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record a typed mutation rejection.
    pub async fn record_mutation_rejected(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        rejection: ProfileMutationRejection,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_rejected_record(
            product_user_id,
            operation_id,
            correlation_id,
            rejection,
        )?)
        .await
    }

    /// Build a rejected mutation record using only a closed error-code vocabulary.
    pub fn build_mutation_rejected_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        rejection: ProfileMutationRejection,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let details = vec![
            detail(ProfileAuditDetail::MutationResult, OUTCOME_REJECTED)?,
            detail(ProfileAuditDetail::ErrorCode, rejection.as_str())?,
        ];
        self.build_record(
            rejection.category(),
            OUTCOME_REJECTED,
            rejection.reason(),
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record an operation-expired mutation outcome.
    pub async fn record_mutation_expired(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_expired_record(
            product_user_id,
            operation_id,
            correlation_id,
        )?)
        .await
    }

    /// Build an operation-expired mutation audit record.
    pub fn build_mutation_expired_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        self.build_terminal_error_record(
            CATEGORY_OPERATION_EXPIRY,
            OUTCOME_EXPIRED,
            REASON_OPERATION_EXPIRED,
            product_user_id,
            operation_id,
            correlation_id,
        )
    }

    /// Record changed-payload reuse of an operation identifier.
    pub async fn record_mutation_reused(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_reused_record(
            product_user_id,
            operation_id,
            correlation_id,
        )?)
        .await
    }

    /// Build an operation-identifier-reused audit record.
    pub fn build_mutation_reused_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        self.build_terminal_error_record(
            CATEGORY_OPERATION_ID_CONFLICT,
            OUTCOME_REUSED,
            REASON_OPERATION_IDENTIFIER_REUSED,
            product_user_id,
            operation_id,
            correlation_id,
        )
    }

    /// Record a stale observed-version conflict.
    pub async fn record_mutation_version_conflict(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        current_version: Option<LanguageSetVersion>,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_mutation_version_conflict_record(
            product_user_id,
            operation_id,
            correlation_id,
            observed_version,
            current_version,
        )?)
        .await
    }

    /// Build a terminal language-set-version-conflict audit record.
    ///
    /// `current_version` is omitted when there is no active LanguageSet (version-zero head).
    pub fn build_mutation_version_conflict_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        observed_version: Option<LanguageSetVersion>,
        current_version: Option<LanguageSetVersion>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let mut details = vec![
            detail(ProfileAuditDetail::MutationResult, OUTCOME_VERSION_CONFLICT)?,
            detail(
                ProfileAuditDetail::ErrorCode,
                REASON_LANGUAGE_SET_VERSION_CONFLICT,
            )?,
        ];
        push_optional_version(
            &mut details,
            current_version,
            ProfileAuditDetail::CurrentVersion,
        )?;
        push_optional_version(
            &mut details,
            observed_version,
            ProfileAuditDetail::ObservedVersion,
        )?;
        self.build_record(
            CATEGORY_PROFILE_CHANGE,
            OUTCOME_VERSION_CONFLICT,
            REASON_LANGUAGE_SET_VERSION_CONFLICT,
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record the bounded result of an operation-compaction attempt.
    pub async fn record_operation_compaction(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileCompactionOutcome,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_operation_compaction_record(
            product_user_id,
            operation_id,
            correlation_id,
            outcome,
        )?)
        .await
    }

    /// Build a compaction record without any copied account binding or payload metadata.
    pub fn build_operation_compaction_record(
        &self,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileCompactionOutcome,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let details = vec![detail(
            ProfileAuditDetail::RetentionAction,
            "compact_operation",
        )?];
        self.build_record(
            CATEGORY_OPERATION_COMPACTION,
            outcome.as_str(),
            REASON_RETENTION_POLICY,
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    /// Record an owner-scoped export contribution action.
    pub async fn record_export_action(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileDataActionOutcome,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_export_action_record(
            product_user_id,
            correlation_id,
            outcome,
        )?)
        .await
    }

    /// Build an export action record with no exported values in its details.
    pub fn build_export_action_record(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileDataActionOutcome,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        self.build_data_action_record(
            CATEGORY_DATA_EXPORT,
            REASON_OWNER_EXPORT,
            "export",
            product_user_id,
            correlation_id,
            outcome,
        )
    }

    /// Record an owner-scoped deletion/de-identification contribution action.
    pub async fn record_deletion_action(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileDataActionOutcome,
    ) -> Result<(), ProfileAuditError> {
        self.append_record(self.build_deletion_action_record(
            product_user_id,
            correlation_id,
            outcome,
        )?)
        .await
    }

    /// Build a deletion action record with no deleted values in its details.
    pub fn build_deletion_action_record(
        &self,
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileDataActionOutcome,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        self.build_data_action_record(
            CATEGORY_DATA_DELETION,
            REASON_OWNER_DELETION,
            "delete_or_deidentify",
            product_user_id,
            correlation_id,
            outcome,
        )
    }

    async fn append_record(
        &self,
        record: AppendProfileAuditRecord,
    ) -> Result<(), ProfileAuditError> {
        self.audit.append(record).await.map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_terminal_error_record(
        &self,
        category: &str,
        outcome: &str,
        reason: &str,
        product_user_id: ProductUserId,
        operation_id: ProfileAuditOperationId,
        correlation_id: Option<ProfileAuditCorrelationId>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let details = vec![
            detail(ProfileAuditDetail::MutationResult, outcome)?,
            detail(ProfileAuditDetail::ErrorCode, reason)?,
        ];
        self.build_record(
            category,
            outcome,
            reason,
            Some(product_user_id),
            Some(operation_id),
            correlation_id,
            details,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_data_action_record(
        &self,
        category: &str,
        reason: &str,
        action: &str,
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
        outcome: ProfileDataActionOutcome,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        let details = vec![detail(ProfileAuditDetail::RetentionAction, action)?];
        self.build_record(
            category,
            outcome.as_str(),
            reason,
            Some(product_user_id),
            None,
            correlation_id,
            details,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_record(
        &self,
        category: &str,
        outcome: &str,
        reason: &str,
        product_user_id: Option<ProductUserId>,
        operation_id: Option<ProfileAuditOperationId>,
        correlation_id: Option<ProfileAuditCorrelationId>,
        details: Vec<ProfileAuditDetail>,
    ) -> Result<AppendProfileAuditRecord, ProfileAuditError> {
        Ok(AppendProfileAuditRecord {
            category: ProfileAuditLabel::new(category.to_owned())?,
            outcome: ProfileAuditLabel::new(outcome.to_owned())?,
            reason: ProfileAuditLabel::new(reason.to_owned())?,
            product_user_id,
            operation_id,
            correlation_id,
            rule_version: self.rule_version.clone(),
            details,
        })
    }
}

fn detail(
    constructor: fn(ProfileAuditDetailValue) -> ProfileAuditDetail,
    value: &str,
) -> Result<ProfileAuditDetail, ProfileAuditError> {
    Ok(constructor(ProfileAuditDetailValue::new(value.to_owned())?))
}

fn push_optional_version(
    details: &mut Vec<ProfileAuditDetail>,
    version: Option<LanguageSetVersion>,
    constructor: fn(ProfileAuditDetailValue) -> ProfileAuditDetail,
) -> Result<(), ProfileAuditError> {
    if let Some(version) = version {
        details.push(detail(constructor, &version.get().to_string())?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::ports::profile_audit::ProfileAuditAppended;
    use super::*;
    use crate::domain::catalogue::{CatalogueInput, LanguageOptionId, LanguageOptionInput};
    use crate::domain::language_set::LanguageSet;

    struct UnusedAudit;

    #[async_trait::async_trait]
    impl ProfileAudit for UnusedAudit {
        async fn append(
            &self,
            _record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
            Ok(ProfileAuditAppended)
        }
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn policy() -> ProfileAuditPolicy {
        ProfileAuditPolicy::new(Arc::new(UnusedAudit), "profile-audit-v1").expect("valid policy")
    }

    fn ids() -> (
        ProductUserId,
        ProfileAuditOperationId,
        ProfileAuditCorrelationId,
    ) {
        (
            ProductUserId::from_bytes(uuid_bytes(0x11)),
            ProfileAuditOperationId::from_bytes(uuid_bytes(0x12)),
            ProfileAuditCorrelationId::from_bytes(uuid_bytes(0x13)),
        )
    }

    fn option(id: &str, language: &str) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: id.to_owned(),
            language_subtag: language.to_owned(),
            script_subtag: None,
            region_subtag: None,
            bcp47_tag: language.to_owned(),
            direction: "ltr".to_owned(),
            native_supported: true,
            learning_supported: true,
            target_supported: true,
            requires_script_selection: false,
            localized_name_key: format!("language.{language}"),
            autonym_nfc: language.to_owned(),
        }
    }

    fn language_set() -> LanguageSet {
        let catalogue = CatalogueInput {
            schema_version: 1,
            catalogue_version: 7,
            content_digest: String::new(),
            options: vec![
                option("11111111-1111-4111-8111-111111111101", "en"),
                option("11111111-1111-4111-8111-111111111102", "ru"),
                option("11111111-1111-4111-8111-111111111103", "de"),
            ],
        }
        .with_recomputed_digest()
        .and_then(crate::domain::catalogue::ValidatedCatalogue::try_from_input)
        .expect("valid catalogue");
        LanguageSet::try_accept(
            LanguageSetVersion::new(2).expect("positive version"),
            &catalogue,
            LanguageOptionId::parse("11111111-1111-4111-8111-111111111101").expect("native id"),
            LanguageOptionId::parse("11111111-1111-4111-8111-111111111102").expect("learning id"),
            [LanguageOptionId::parse("11111111-1111-4111-8111-111111111103").expect("target id")],
        )
        .expect("valid language set")
    }

    fn detail_pairs(record: &AppendProfileAuditRecord) -> Vec<(&str, &str)> {
        record
            .details
            .iter()
            .map(|item| (item.key(), item.value().as_str()))
            .collect()
    }

    #[test]
    fn profile_audit_policy_builds_authorization_and_all_terminal_operation_outcomes() {
        let policy = policy();
        let (owner, operation, correlation) = ids();
        let authorization = policy
            .build_operation_authorized_record(
                ProfileOperationAuthorization::Created,
                owner,
                operation,
                Some(correlation),
            )
            .expect("authorization record");
        assert_eq!(authorization.category.as_str(), "operation_authorization");
        assert_eq!(authorization.outcome.as_str(), "created");

        let expired = policy
            .build_mutation_expired_record(owner, operation, Some(correlation))
            .expect("expired record");
        assert_eq!(expired.outcome.as_str(), "expired");
        assert_eq!(expired.reason.as_str(), "operation_expired");

        let reused = policy
            .build_mutation_reused_record(owner, operation, Some(correlation))
            .expect("reuse record");
        assert_eq!(reused.category.as_str(), "operation_id_conflict");
        assert_eq!(reused.reason.as_str(), "operation_identifier_reused");

        let conflict = policy
            .build_mutation_version_conflict_record(
                owner,
                operation,
                Some(correlation),
                Some(LanguageSetVersion::new(1).expect("version")),
                Some(LanguageSetVersion::new(2).expect("version")),
            )
            .expect("version-conflict record");
        assert_eq!(conflict.outcome.as_str(), "version_conflict");
        assert_eq!(
            detail_pairs(&conflict),
            vec![
                ("mutation_result", "version_conflict"),
                ("error_code", "language_set_version_conflict"),
                ("current_version", "2"),
                ("observed_version", "1"),
            ]
        );

        let absent_current = policy
            .build_mutation_version_conflict_record(
                owner,
                operation,
                Some(correlation),
                Some(LanguageSetVersion::new(1).expect("version")),
                None,
            )
            .expect("version-zero conflict record");
        assert_eq!(
            detail_pairs(&absent_current),
            vec![
                ("mutation_result", "version_conflict"),
                ("error_code", "language_set_version_conflict"),
                ("observed_version", "1"),
            ]
        );
    }

    #[test]
    fn profile_audit_policy_accepted_and_unchanged_records_include_only_safe_metadata() {
        let policy = policy();
        let (owner, operation, correlation) = ids();
        let set = language_set();
        let accepted = policy
            .build_mutation_accepted_record(owner, operation, Some(correlation), None, &set)
            .expect("accepted record");
        assert_eq!(accepted.outcome.as_str(), "accepted");
        assert_eq!(
            detail_pairs(&accepted),
            vec![
                ("mutation_result", "changed"),
                ("resulting_version", "2"),
                ("catalogue_version", "7"),
                (
                    "normalization_rule_version",
                    "language-set-normalization-v1",
                ),
            ]
        );

        let unchanged = policy
            .build_mutation_unchanged_record(
                owner,
                operation,
                Some(correlation),
                Some(LanguageSetVersion::new(2).expect("version")),
                &set,
            )
            .expect("unchanged record");
        let values = detail_pairs(&unchanged);
        assert_eq!(unchanged.outcome.as_str(), "unchanged");
        assert!(values.contains(&("current_version", "2")));
        assert!(values.contains(&("resulting_version", "2")));
        assert!(
            values
                .iter()
                .all(|(_, value)| !matches!(*value, "en" | "ru" | "de"))
        );
    }

    #[test]
    fn profile_audit_policy_rejections_use_a_closed_redaction_safe_vocabulary() {
        let policy = policy();
        let (owner, operation, correlation) = ids();
        let cases = [
            ProfileMutationRejection::NativeLanguageRequired,
            ProfileMutationRejection::LearningLanguageRequired,
            ProfileMutationRejection::NativeLanguageIsTarget,
            ProfileMutationRejection::TargetLanguageRequired,
            ProfileMutationRejection::TargetLanguageLimitExceeded,
            ProfileMutationRejection::DuplicateTargetLanguage,
            ProfileMutationRejection::UnsupportedLanguage,
            ProfileMutationRejection::WritingSystemRequired,
            ProfileMutationRejection::InputLimitExceeded,
            ProfileMutationRejection::OwnershipDenied,
            ProfileMutationRejection::IntegrityUnavailable,
        ];
        for rejection in cases {
            let record = policy
                .build_mutation_rejected_record(owner, operation, Some(correlation), rejection)
                .expect("rejection record");
            assert_eq!(record.outcome.as_str(), "rejected");
            assert_eq!(
                detail_pairs(&record),
                vec![
                    ("mutation_result", "rejected"),
                    ("error_code", rejection.as_str()),
                ]
            );
        }
    }

    #[test]
    fn profile_audit_policy_compaction_export_and_deletion_never_carry_binding_or_payload() {
        let policy = policy();
        let (owner, operation, correlation) = ids();
        let records = [
            policy
                .build_operation_compaction_record(
                    owner,
                    operation,
                    Some(correlation),
                    ProfileCompactionOutcome::Compacted,
                )
                .expect("compaction record"),
            policy
                .build_export_action_record(
                    owner,
                    Some(correlation),
                    ProfileDataActionOutcome::Completed,
                )
                .expect("export record"),
            policy
                .build_deletion_action_record(
                    owner,
                    Some(correlation),
                    ProfileDataActionOutcome::Completed,
                )
                .expect("deletion record"),
            policy
                .build_deletion_action_record(
                    owner,
                    Some(correlation),
                    ProfileDataActionOutcome::AlreadyApplied,
                )
                .expect("already-applied deletion record"),
        ];
        assert_eq!(records[0].category.as_str(), "operation_compaction");
        assert_eq!(records[1].category.as_str(), "data_export");
        assert_eq!(records[2].category.as_str(), "data_deletion");
        assert_eq!(records[3].outcome.as_str(), "already_applied");
        assert_eq!(
            ProfileDataActionOutcome::AlreadyApplied.as_str(),
            "already_applied"
        );
        for record in records {
            assert_eq!(record.details.len(), 1);
            assert_eq!(record.details[0].key(), "retention_action");
        }
    }

    #[test]
    fn profile_audit_policy_rejects_invalid_rule_version() {
        assert!(matches!(
            ProfileAuditPolicy::new(Arc::new(UnusedAudit), ""),
            Err(ProfileAuditError::InvalidRecord)
        ));
    }
}
