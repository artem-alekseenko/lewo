//! Owner-scoped language-profile export contribution (FR-SEC-006, ADR-0001, ADR-0007).
//!
//! `language_profile` exposes a bounded personal-data contribution for one authenticated
//! [`ProductUserId`]. Persistence stays behind an owner-scoped port: this layer never
//! issues SQL, imports SQLx, or reads another owner's rows. Lookup authority is
//! [`ProductUserId`] only; [`AccountBindingId`] is personal data on the profile head and
//! still-existing full `profile_operations` rows, never an owner key. Operation tombstones
//! contribute no binding because none is stored. Binding MUST NOT appear in export audit
//! details.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::audit_policy::{ProfileAuditPolicy, ProfileDataActionOutcome};
use super::authorize_profile_operation::{
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use super::compact_operations::OperationTombstoneContribution;
use super::ports::profile_audit::{
    ProfileAuditCorrelationId, ProfileAuditDetail, ProfileAuditError, ProfileAuditLabel,
    ProfileAuditOperationId, ProfileAuditVersion,
};
use super::read_language_profile::LanguageSetId;
use crate::domain::catalogue::{CatalogueVersion, LanguageOptionId};
use crate::domain::language_set::LanguageSetVersion;

/// Owner-authenticated export request. Lookup authority is [`ProductUserId`] only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportContributionCommand {
    product_user_id: ProductUserId,
    correlation_id: Option<ProfileAuditCorrelationId>,
}

impl ExportContributionCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        correlation_id: Option<ProfileAuditCorrelationId>,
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
    pub const fn correlation_id(self) -> Option<ProfileAuditCorrelationId> {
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

/// Owner profile-head mapping included as personal data.
///
/// [`AccountBindingId`] is the stable server-issued mapping for this head. It is never
/// used as lookup or authorization authority.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportedProfileHead {
    product_user_id: ProductUserId,
    account_binding_id: AccountBindingId,
    active_language_set_id: Option<LanguageSetId>,
    active_version: u64,
    updated_at: ServerInstant,
}

impl ExportedProfileHead {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        account_binding_id: AccountBindingId,
        active_language_set_id: Option<LanguageSetId>,
        active_version: u64,
        updated_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            account_binding_id,
            active_language_set_id,
            active_version,
            updated_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn active_language_set_id(self) -> Option<LanguageSetId> {
        self.active_language_set_id
    }

    #[must_use]
    pub const fn active_version(self) -> u64 {
        self.active_version
    }

    #[must_use]
    pub const fn updated_at(self) -> ServerInstant {
        self.updated_at
    }
}

impl fmt::Debug for ExportedProfileHead {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedProfileHead")
            .field("identifiers", &"REDACTED")
            .field("active_version", &self.active_version)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// One immutable accepted `LanguageSet` version owned by the exporting user.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedLanguageSet {
    product_user_id: ProductUserId,
    language_set_id: LanguageSetId,
    version: LanguageSetVersion,
    accepted_catalogue_version: CatalogueVersion,
    normalization_rule_version: String,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
    accepted_operation_id: ProfileOperationId,
    created_at: ServerInstant,
}

impl ExportedLanguageSet {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        language_set_id: LanguageSetId,
        version: LanguageSetVersion,
        accepted_catalogue_version: CatalogueVersion,
        normalization_rule_version: String,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: Vec<LanguageOptionId>,
        accepted_operation_id: ProfileOperationId,
        created_at: ServerInstant,
    ) -> Self {
        Self {
            product_user_id,
            language_set_id,
            version,
            accepted_catalogue_version,
            normalization_rule_version,
            native_option_id,
            learning_option_id,
            target_option_ids,
            accepted_operation_id,
            created_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn language_set_id(&self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn version(&self) -> LanguageSetVersion {
        self.version
    }

    #[must_use]
    pub const fn accepted_catalogue_version(&self) -> CatalogueVersion {
        self.accepted_catalogue_version
    }

    #[must_use]
    pub fn normalization_rule_version(&self) -> &str {
        &self.normalization_rule_version
    }

    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }

    #[must_use]
    pub const fn accepted_operation_id(&self) -> ProfileOperationId {
        self.accepted_operation_id
    }

    #[must_use]
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }
}

impl fmt::Debug for ExportedLanguageSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedLanguageSet")
            .field("identifiers", &"REDACTED")
            .field("version", &self.version)
            .field(
                "accepted_catalogue_version",
                &self.accepted_catalogue_version,
            )
            .field(
                "normalization_rule_version",
                &self.normalization_rule_version,
            )
            .field("language_options", &"REDACTED")
            .field("target_count", &self.target_option_ids.len())
            .field("created_at", &self.created_at)
            .finish()
    }
}

/// Still-existing full `profile_operations` row. Copied [`AccountBindingId`] is personal
/// data. Digest, key ID, HMAC, and raw mutation payload cannot be represented here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportedFullProfileOperation {
    product_user_id: ProductUserId,
    operation_id: ProfileOperationId,
    account_binding_id: AccountBindingId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    correlation_id: ProfileCorrelationId,
    authorized_at: ServerInstant,
    expires_at: ServerInstant,
    completed_at: Option<ServerInstant>,
}

impl ExportedFullProfileOperation {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        product_user_id: ProductUserId,
        operation_id: ProfileOperationId,
        account_binding_id: AccountBindingId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        correlation_id: ProfileCorrelationId,
        authorized_at: ServerInstant,
        expires_at: ServerInstant,
        completed_at: Option<ServerInstant>,
    ) -> Self {
        Self {
            product_user_id,
            operation_id,
            account_binding_id,
            onboarding_session_id,
            document_id,
            correlation_id,
            authorized_at,
            expires_at,
            completed_at,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ProfileOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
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
    pub const fn correlation_id(self) -> ProfileCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn authorized_at(self) -> ServerInstant {
        self.authorized_at
    }

    #[must_use]
    pub const fn expires_at(self) -> ServerInstant {
        self.expires_at
    }

    #[must_use]
    pub const fn completed_at(self) -> Option<ServerInstant> {
        self.completed_at
    }
}

impl fmt::Debug for ExportedFullProfileOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedFullProfileOperation")
            .field("identifiers", &"REDACTED")
            .field("authorized_at", &self.authorized_at)
            .field("expires_at", &self.expires_at)
            .field("completed_at", &self.completed_at)
            .finish()
    }
}

/// One owner-linked profile audit fact. Allowlisted details only; [`ProfileAuditDetail`]
/// cannot store an account binding, selected language, or raw mutation body.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedProfileAuditRecord {
    product_user_id: ProductUserId,
    occurred_at: ServerInstant,
    category: ProfileAuditLabel,
    outcome: ProfileAuditLabel,
    reason: ProfileAuditLabel,
    operation_id: Option<ProfileAuditOperationId>,
    correlation_id: Option<ProfileAuditCorrelationId>,
    rule_version: ProfileAuditVersion,
    details: Vec<ProfileAuditDetail>,
}

impl ExportedProfileAuditRecord {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        occurred_at: ServerInstant,
        category: ProfileAuditLabel,
        outcome: ProfileAuditLabel,
        reason: ProfileAuditLabel,
        operation_id: Option<ProfileAuditOperationId>,
        correlation_id: Option<ProfileAuditCorrelationId>,
        rule_version: ProfileAuditVersion,
        details: Vec<ProfileAuditDetail>,
    ) -> Self {
        Self {
            product_user_id,
            occurred_at,
            category,
            outcome,
            reason,
            operation_id,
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
    pub fn category(&self) -> &ProfileAuditLabel {
        &self.category
    }

    #[must_use]
    pub fn outcome(&self) -> &ProfileAuditLabel {
        &self.outcome
    }

    #[must_use]
    pub fn reason(&self) -> &ProfileAuditLabel {
        &self.reason
    }

    #[must_use]
    pub const fn operation_id(&self) -> Option<ProfileAuditOperationId> {
        self.operation_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> Option<ProfileAuditCorrelationId> {
        self.correlation_id
    }

    #[must_use]
    pub fn rule_version(&self) -> &ProfileAuditVersion {
        &self.rule_version
    }

    #[must_use]
    pub fn details(&self) -> &[ProfileAuditDetail] {
        &self.details
    }
}

impl fmt::Debug for ExportedProfileAuditRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedProfileAuditRecord")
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
/// Includes the profile-head [`AccountBindingId`] mapping, LanguageSet history, copied
/// bindings from still-existing full operations, binding-free tombstones, and that
/// owner's audit records. Digest keys, HMAC material, and other users' data are excluded.
#[derive(Clone, PartialEq, Eq)]
pub struct LanguageProfileExportContribution {
    product_user_id: ProductUserId,
    profile_head: Option<ExportedProfileHead>,
    language_sets: Vec<ExportedLanguageSet>,
    full_operations: Vec<ExportedFullProfileOperation>,
    tombstones: Vec<OperationTombstoneContribution>,
    audit_records: Vec<ExportedProfileAuditRecord>,
}

impl LanguageProfileExportContribution {
    /// Assemble one owner contribution. The application service still fail-closes if any
    /// nested row names a different owner.
    #[must_use]
    pub fn new(
        product_user_id: ProductUserId,
        profile_head: Option<ExportedProfileHead>,
        language_sets: Vec<ExportedLanguageSet>,
        full_operations: Vec<ExportedFullProfileOperation>,
        tombstones: Vec<OperationTombstoneContribution>,
        audit_records: Vec<ExportedProfileAuditRecord>,
    ) -> Self {
        Self {
            product_user_id,
            profile_head,
            language_sets,
            full_operations,
            tombstones,
            audit_records,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn profile_head(&self) -> Option<&ExportedProfileHead> {
        self.profile_head.as_ref()
    }

    #[must_use]
    pub fn language_sets(&self) -> &[ExportedLanguageSet] {
        &self.language_sets
    }

    #[must_use]
    pub fn full_operations(&self) -> &[ExportedFullProfileOperation] {
        &self.full_operations
    }

    #[must_use]
    pub fn tombstones(&self) -> &[OperationTombstoneContribution] {
        &self.tombstones
    }

    #[must_use]
    pub fn audit_records(&self) -> &[ExportedProfileAuditRecord] {
        &self.audit_records
    }
}

impl fmt::Debug for LanguageProfileExportContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LanguageProfileExportContribution")
            .field("identifiers", &"REDACTED")
            .field("profile_head", &self.profile_head)
            .field("language_sets", &self.language_sets)
            .field("full_operations", &self.full_operations)
            .field("tombstones", &self.tombstones)
            .field("audit_records", &self.audit_records)
            .finish()
    }
}

/// Owner-scoped persistence failures. Credential-safe: no binding, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LanguageProfileExportRepositoryError {
    #[error("language profile export repository is unavailable")]
    Unavailable,
    #[error("stored language profile export state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that loads one owner's personal-data contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - return only that owner's profile head, LanguageSet history, full operations,
///   tombstones, and audit rows;
/// - include the profile-head [`AccountBindingId`] mapping and copied bindings from
///   still-existing full `profile_operations` rows as personal data;
/// - omit binding on tombstones (none is stored) and omit digest/key/HMAC material;
/// - never use [`AccountBindingId`] as owner lookup authority;
/// - never log binding in export audit details.
#[async_trait]
pub trait LanguageProfileExportRepository: Send + Sync {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError>;
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExportContributionError {
    #[error("language profile export is unavailable")]
    Unavailable,
    #[error("stored language profile export state is invalid")]
    CorruptStoredState,
    #[error("language profile export audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Reads the module-owned export contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct ExportContribution {
    repository: Arc<dyn LanguageProfileExportRepository>,
    audit_policy: ProfileAuditPolicy,
}

impl ExportContribution {
    #[must_use]
    pub fn new(
        repository: Arc<dyn LanguageProfileExportRepository>,
        audit_policy: ProfileAuditPolicy,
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
    ) -> Result<LanguageProfileExportContribution, ExportContributionError> {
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
                ProfileDataActionOutcome::Completed,
            )
            .await
            .map_err(map_audit_error)?;
        Ok(contribution)
    }
}

fn map_repository_error(error: LanguageProfileExportRepositoryError) -> ExportContributionError {
    match error {
        LanguageProfileExportRepositoryError::Unavailable => ExportContributionError::Unavailable,
        LanguageProfileExportRepositoryError::CorruptStoredState => {
            ExportContributionError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: ProfileAuditError) -> ExportContributionError {
    match error {
        ProfileAuditError::Unavailable => ExportContributionError::AuditPersistenceUnavailable,
        ProfileAuditError::InvalidRecord => ExportContributionError::CorruptStoredState,
    }
}

fn assert_owner_scoped(
    requested: ProductUserId,
    contribution: &LanguageProfileExportContribution,
) -> Result<(), ExportContributionError> {
    if contribution.product_user_id() != requested {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .profile_head()
        .is_some_and(|head| head.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .language_sets()
        .iter()
        .any(|language_set| language_set.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .full_operations()
        .iter()
        .any(|operation| operation.product_user_id() != requested)
    {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .tombstones()
        .iter()
        .any(|tombstone| tombstone.product_user_id() != requested)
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

    use super::super::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditDetailValue,
    };
    use super::*;

    const OWNER_SEED: u8 = 0x11;
    const OTHER_SEED: u8 = 0x99;
    const HEAD_BINDING_SEED: u8 = 0x21;
    const OPERATION_BINDING_SEED: u8 = 0x22;
    const CREATED_AT_MICROS: i64 = 1_700_000_000_000_000;
    const NATIVE_OPTION: &str = "11111111-1111-4111-8111-111111111101";
    const LEARNING_OPTION: &str = "11111111-1111-4111-8111-111111111102";
    const TARGET_OPTION: &str = "11111111-1111-4111-8111-111111111103";

    #[derive(Clone)]
    struct FakeExportRepository {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileExportRepository for FakeExportRepository {
        async fn load_for_owner(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError>
        {
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.result.clone()
        }
    }

    struct RecordingAudit {
        records: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        result: Result<ProfileAuditAppended, ProfileAuditError>,
    }

    #[async_trait]
    impl ProfileAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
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

    fn correlation_id() -> ProfileAuditCorrelationId {
        ProfileAuditCorrelationId::from_bytes(uuid_bytes(0x31))
    }

    fn command() -> ExportContributionCommand {
        ExportContributionCommand::new(owner_id(), Some(correlation_id()))
    }

    fn created_at() -> ServerInstant {
        ServerInstant::from_unix_micros(CREATED_AT_MICROS)
    }

    fn option_id(value: &str) -> LanguageOptionId {
        LanguageOptionId::parse(value).expect("language option")
    }

    fn head_for(
        product_user_id: ProductUserId,
        account_binding_id: AccountBindingId,
    ) -> ExportedProfileHead {
        ExportedProfileHead::new(
            product_user_id,
            account_binding_id,
            Some(LanguageSetId::from_bytes(uuid_bytes(0x41))),
            1,
            created_at(),
        )
    }

    fn language_set_for(product_user_id: ProductUserId) -> ExportedLanguageSet {
        ExportedLanguageSet::new(
            product_user_id,
            LanguageSetId::from_bytes(uuid_bytes(0x41)),
            LanguageSetVersion::new(1).expect("version"),
            CatalogueVersion::new(7).expect("catalogue"),
            "language-set-normalization-v1".to_owned(),
            option_id(NATIVE_OPTION),
            option_id(LEARNING_OPTION),
            vec![option_id(TARGET_OPTION)],
            ProfileOperationId::from_bytes(uuid_bytes(0x51)),
            created_at(),
        )
    }

    fn full_operation_for(
        product_user_id: ProductUserId,
        account_binding_id: AccountBindingId,
    ) -> ExportedFullProfileOperation {
        ExportedFullProfileOperation::new(
            product_user_id,
            ProfileOperationId::from_bytes(uuid_bytes(0x51)),
            account_binding_id,
            OnboardingSessionId::from_bytes(uuid_bytes(0x52)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x53)),
            ProfileCorrelationId::from_bytes(uuid_bytes(0x54)),
            created_at(),
            ServerInstant::from_unix_micros(CREATED_AT_MICROS + 1),
            Some(ServerInstant::from_unix_micros(CREATED_AT_MICROS + 2)),
        )
    }

    fn tombstone_for(product_user_id: ProductUserId) -> OperationTombstoneContribution {
        OperationTombstoneContribution::new(
            product_user_id,
            ProfileOperationId::from_bytes(uuid_bytes(0x61)),
            ServerInstant::from_unix_micros(CREATED_AT_MICROS - 1),
        )
    }

    fn audit_for(product_user_id: ProductUserId) -> ExportedProfileAuditRecord {
        ExportedProfileAuditRecord::new(
            product_user_id,
            created_at(),
            ProfileAuditLabel::new("profile_change".to_owned()).expect("category"),
            ProfileAuditLabel::new("accepted".to_owned()).expect("outcome"),
            ProfileAuditLabel::new("profile_mutated".to_owned()).expect("reason"),
            Some(ProfileAuditOperationId::from_bytes(uuid_bytes(0x51))),
            Some(correlation_id()),
            ProfileAuditVersion::new("profile-audit-v1".to_owned()).expect("version"),
            vec![ProfileAuditDetail::MutationResult(
                ProfileAuditDetailValue::new("changed".to_owned()).expect("detail"),
            )],
        )
    }

    struct Harness {
        service: ExportContribution,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
    }

    fn contribution_for(product_user_id: ProductUserId) -> LanguageProfileExportContribution {
        let head_binding = binding(HEAD_BINDING_SEED);
        LanguageProfileExportContribution::new(
            product_user_id,
            Some(head_for(product_user_id, head_binding)),
            vec![language_set_for(product_user_id)],
            vec![full_operation_for(product_user_id, head_binding)],
            vec![tombstone_for(product_user_id)],
            vec![audit_for(product_user_id)],
        )
    }

    fn service(
        result: Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError>,
        audit_result: Result<ProfileAuditAppended, ProfileAuditError>,
    ) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeExportRepository {
            seen: Arc::clone(&seen),
            result,
        });
        let audit_policy = ProfileAuditPolicy::new(
            Arc::new(RecordingAudit {
                records: Arc::clone(&audits),
                result: audit_result,
            }),
            "profile-audit-v1",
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
        let harness = service(Ok(expected.clone()), Ok(ProfileAuditAppended));

        let contribution =
            ready(harness.service.contribute(command())).expect("owner contribution");

        assert_eq!(contribution, expected);
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
        let head = contribution.profile_head().expect("profile head");
        assert_eq!(head.account_binding_id(), binding(HEAD_BINDING_SEED));
        assert_eq!(contribution.language_sets().len(), 1);
        assert_eq!(
            contribution.language_sets()[0].native_option_id(),
            option_id(NATIVE_OPTION)
        );
        assert_eq!(contribution.full_operations().len(), 1);
        assert_eq!(
            contribution.full_operations()[0].account_binding_id(),
            binding(HEAD_BINDING_SEED)
        );
        assert_eq!(contribution.tombstones().len(), 1);
        assert_eq!(contribution.audit_records().len(), 1);
        assert_eq!(
            contribution.audit_records()[0].details()[0].key(),
            "mutation_result"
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
            detail.value().as_str() != binding(HEAD_BINDING_SEED).to_canonical_uuid_text()
                && detail.value().as_str()
                    != binding(OPERATION_BINDING_SEED).to_canonical_uuid_text()
        }));
    }

    #[test]
    fn unknown_owner_returns_an_empty_non_enumerating_contribution() {
        let empty = LanguageProfileExportContribution::new(
            owner_id(),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let harness = service(Ok(empty.clone()), Ok(ProfileAuditAppended));

        let contribution =
            ready(harness.service.contribute(command())).expect("empty contribution");

        assert_eq!(contribution, empty);
        assert!(contribution.profile_head().is_none());
        assert!(contribution.language_sets().is_empty());
        assert!(contribution.full_operations().is_empty());
        assert!(contribution.tombstones().is_empty());
        assert!(contribution.audit_records().is_empty());
    }

    #[test]
    fn copied_operation_binding_is_exported_even_when_it_diverges_from_the_head() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(owner_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(owner_id())],
            vec![full_operation_for(
                owner_id(),
                binding(OPERATION_BINDING_SEED),
            )],
            vec![tombstone_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed.clone()), Ok(ProfileAuditAppended));

        let contribution =
            ready(harness.service.contribute(command())).expect("divergent bindings");

        assert_eq!(contribution, mixed);
        assert_ne!(
            contribution
                .profile_head()
                .expect("head")
                .account_binding_id(),
            contribution.full_operations()[0].account_binding_id()
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [owner_id()]
        );
    }

    #[test]
    fn tombstones_have_no_binding_field_and_are_still_owner_scoped() {
        let tombstone = tombstone_for(owner_id());
        let rendered = format!("{tombstone:?}");

        assert!(!rendered.to_ascii_lowercase().contains("account_binding"));
        assert!(!rendered.contains("AccountBindingId"));
        assert!(!rendered.contains(&binding(HEAD_BINDING_SEED).to_canonical_uuid_text()));
        assert_eq!(tombstone.product_user_id(), owner_id());
    }

    #[test]
    fn foreign_owner_on_contribution_header_fails_closed_without_audit() {
        let harness = service(Ok(contribution_for(other_id())), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn foreign_profile_head_fails_closed() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(other_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(owner_id())],
            vec![full_operation_for(owner_id(), binding(HEAD_BINDING_SEED))],
            vec![tombstone_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_language_set_fails_closed() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(owner_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(other_id())],
            vec![full_operation_for(owner_id(), binding(HEAD_BINDING_SEED))],
            vec![tombstone_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_full_operation_fails_closed() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(owner_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(owner_id())],
            vec![full_operation_for(other_id(), binding(HEAD_BINDING_SEED))],
            vec![tombstone_for(owner_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_tombstone_fails_closed() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(owner_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(owner_id())],
            vec![full_operation_for(owner_id(), binding(HEAD_BINDING_SEED))],
            vec![tombstone_for(other_id())],
            vec![audit_for(owner_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_audit_row_fails_closed() {
        let mixed = LanguageProfileExportContribution::new(
            owner_id(),
            Some(head_for(owner_id(), binding(HEAD_BINDING_SEED))),
            vec![language_set_for(owner_id())],
            vec![full_operation_for(owner_id(), binding(HEAD_BINDING_SEED))],
            vec![tombstone_for(owner_id())],
            vec![audit_for(other_id())],
        );
        let harness = service(Ok(mixed), Ok(ProfileAuditAppended));

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn unavailable_repository_fails_closed_without_audit() {
        let harness = service(
            Err(LanguageProfileExportRepositoryError::Unavailable),
            Ok(ProfileAuditAppended),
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
            Err(ProfileAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.contribute(command())),
            Err(ExportContributionError::AuditPersistenceUnavailable)
        );
    }

    #[test]
    fn debug_redacts_identifiers_binding_language_options_and_excludes_sqlx() {
        let contribution = contribution_for(owner_id());
        let head_binding = binding(HEAD_BINDING_SEED).to_canonical_uuid_text();
        let operation_binding = binding(OPERATION_BINDING_SEED).to_canonical_uuid_text();
        let rendered = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            command(),
            contribution,
            head_for(owner_id(), binding(HEAD_BINDING_SEED)),
            language_set_for(owner_id()),
            full_operation_for(owner_id(), binding(HEAD_BINDING_SEED)),
            audit_for(owner_id())
        );

        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(&head_binding));
        assert!(!rendered.contains(&operation_binding));
        assert!(!rendered.contains(NATIVE_OPTION));
        assert!(!rendered.contains(LEARNING_OPTION));
        assert!(!rendered.contains(TARGET_OPTION));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("hmac"));
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
    }
}
