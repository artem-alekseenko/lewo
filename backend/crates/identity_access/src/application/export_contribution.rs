//! Owner-scoped identity export contribution (FR-SEC-006, RISK-012, ADR-0001).
//!
//! `identity_access` exposes a bounded personal-data contribution for one authenticated
//! [`ProductUserId`]. Persistence stays behind an owner-scoped port: this layer never
//! issues SQL, imports SQLx, or reads another owner's rows. Authentication secrets,
//! trust material, and deleted-identity tombstones are excluded. Tombstones have no
//! `ProductUserId` and exist only as anti-rebinding integrity state (T074); they cannot
//! be owner-looked-up and MUST NOT appear in this contribution.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

use super::ports::identity_audit::{
    IdentityAuditCorrelationId, IdentityAuditDetail, IdentityAuditLabel, IdentityAuditVersion,
};
use super::ports::mapping_repository::MappingRuleVersion;
use super::ports::provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, PolicyLifecycle, ProductAccessDecision,
    RequiredConsentDecision,
};
use crate::domain::external_identity::ExternalIdentity;

/// Opaque identity of one stored mapping row. Never used as authorization authority.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct IdentityMappingId([u8; 16]);

impl IdentityMappingId {
    /// Restore the identifier bytes supplied by a trusted persistence adapter.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Exact stored UUID bytes.
    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for IdentityMappingId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IdentityMappingId(OPAQUE)")
    }
}

/// Owner-authenticated export request. Lookup authority is [`ProductUserId`] only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExportContributionCommand {
    product_user_id: ProductUserId,
}

impl ExportContributionCommand {
    #[must_use]
    pub const fn new(product_user_id: ProductUserId) -> Self {
        Self { product_user_id }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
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

/// Bounded policy snapshot included as identity-mapping metadata.
///
/// Adult evidence carries only kind/version labels. Raw IdP claims, bearer tokens, and
/// digest/key material cannot be represented here.
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedAccountPolicy {
    lifecycle: PolicyLifecycle,
    product_access: ProductAccessDecision,
    required_consent: RequiredConsentDecision,
    adult_eligibility: AdultEligibilityDecision,
    adult_evidence: Option<AdultPolicyEvidence>,
    source_version: String,
    policy_version: String,
    decided_at: ServerInstant,
    valid_until: ServerInstant,
}

impl ExportedAccountPolicy {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        lifecycle: PolicyLifecycle,
        product_access: ProductAccessDecision,
        required_consent: RequiredConsentDecision,
        adult_eligibility: AdultEligibilityDecision,
        adult_evidence: Option<AdultPolicyEvidence>,
        source_version: String,
        policy_version: String,
        decided_at: ServerInstant,
        valid_until: ServerInstant,
    ) -> Self {
        Self {
            lifecycle,
            product_access,
            required_consent,
            adult_eligibility,
            adult_evidence,
            source_version,
            policy_version,
            decided_at,
            valid_until,
        }
    }

    #[must_use]
    pub const fn lifecycle(&self) -> PolicyLifecycle {
        self.lifecycle
    }

    #[must_use]
    pub const fn product_access(&self) -> ProductAccessDecision {
        self.product_access
    }

    #[must_use]
    pub const fn required_consent(&self) -> RequiredConsentDecision {
        self.required_consent
    }

    #[must_use]
    pub const fn adult_eligibility(&self) -> AdultEligibilityDecision {
        self.adult_eligibility
    }

    #[must_use]
    pub fn adult_evidence(&self) -> Option<&AdultPolicyEvidence> {
        self.adult_evidence.as_ref()
    }

    #[must_use]
    pub fn source_version(&self) -> &str {
        &self.source_version
    }

    #[must_use]
    pub fn policy_version(&self) -> &str {
        &self.policy_version
    }

    #[must_use]
    pub const fn decided_at(&self) -> ServerInstant {
        self.decided_at
    }

    #[must_use]
    pub const fn valid_until(&self) -> ServerInstant {
        self.valid_until
    }
}

impl fmt::Debug for ExportedAccountPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedAccountPolicy")
            .field("lifecycle", &self.lifecycle)
            .field("product_access", &self.product_access)
            .field("required_consent", &self.required_consent)
            .field("adult_eligibility", &self.adult_eligibility)
            .field("adult_evidence", &self.adult_evidence)
            .field("source_version", &self.source_version)
            .field("policy_version", &self.policy_version)
            .field("decided_at", &self.decided_at)
            .field("valid_until", &self.valid_until)
            .finish()
    }
}

/// One owner-owned identity mapping and its linked policy metadata.
///
/// The exact issuer/subject pair is the owner's personal mapping identity (FR-SEC-006).
/// Debug redacts it so ordinary logs cannot leak the subject (FR-SEC-005).
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedIdentityMapping {
    product_user_id: ProductUserId,
    mapping_id: IdentityMappingId,
    created_at: ServerInstant,
    mapping_rule_version: MappingRuleVersion,
    external_identity: ExternalIdentity,
    policy: ExportedAccountPolicy,
}

impl ExportedIdentityMapping {
    #[must_use]
    pub fn new(
        product_user_id: ProductUserId,
        mapping_id: IdentityMappingId,
        created_at: ServerInstant,
        mapping_rule_version: MappingRuleVersion,
        external_identity: ExternalIdentity,
        policy: ExportedAccountPolicy,
    ) -> Self {
        Self {
            product_user_id,
            mapping_id,
            created_at,
            mapping_rule_version,
            external_identity,
            policy,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn mapping_id(&self) -> IdentityMappingId {
        self.mapping_id
    }

    #[must_use]
    pub const fn created_at(&self) -> ServerInstant {
        self.created_at
    }

    #[must_use]
    pub fn mapping_rule_version(&self) -> &MappingRuleVersion {
        &self.mapping_rule_version
    }

    #[must_use]
    pub fn external_identity(&self) -> &ExternalIdentity {
        &self.external_identity
    }

    #[must_use]
    pub fn policy(&self) -> &ExportedAccountPolicy {
        &self.policy
    }
}

impl fmt::Debug for ExportedIdentityMapping {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedIdentityMapping")
            .field("identifiers", &"REDACTED")
            .field("created_at", &self.created_at)
            .field("mapping_rule_version", &self.mapping_rule_version)
            .field("external_identity", &self.external_identity)
            .field("policy", &self.policy)
            .finish()
    }
}

/// One owner-linked identity audit fact. Allowlisted details only; no token, raw
/// subject, or trust material can be stored in [`IdentityAuditDetail`].
#[derive(Clone, PartialEq, Eq)]
pub struct ExportedIdentityAuditRecord {
    product_user_id: ProductUserId,
    occurred_at: ServerInstant,
    category: IdentityAuditLabel,
    outcome: IdentityAuditLabel,
    reason: IdentityAuditLabel,
    correlation_id: Option<IdentityAuditCorrelationId>,
    actor_kind: IdentityAuditLabel,
    rule_version: IdentityAuditVersion,
    details: Vec<IdentityAuditDetail>,
}

impl ExportedIdentityAuditRecord {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        product_user_id: ProductUserId,
        occurred_at: ServerInstant,
        category: IdentityAuditLabel,
        outcome: IdentityAuditLabel,
        reason: IdentityAuditLabel,
        correlation_id: Option<IdentityAuditCorrelationId>,
        actor_kind: IdentityAuditLabel,
        rule_version: IdentityAuditVersion,
        details: Vec<IdentityAuditDetail>,
    ) -> Self {
        Self {
            product_user_id,
            occurred_at,
            category,
            outcome,
            reason,
            correlation_id,
            actor_kind,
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
    pub fn category(&self) -> &IdentityAuditLabel {
        &self.category
    }

    #[must_use]
    pub fn outcome(&self) -> &IdentityAuditLabel {
        &self.outcome
    }

    #[must_use]
    pub fn reason(&self) -> &IdentityAuditLabel {
        &self.reason
    }

    #[must_use]
    pub const fn correlation_id(&self) -> Option<IdentityAuditCorrelationId> {
        self.correlation_id
    }

    #[must_use]
    pub fn actor_kind(&self) -> &IdentityAuditLabel {
        &self.actor_kind
    }

    #[must_use]
    pub fn rule_version(&self) -> &IdentityAuditVersion {
        &self.rule_version
    }

    #[must_use]
    pub fn details(&self) -> &[IdentityAuditDetail] {
        &self.details
    }
}

impl fmt::Debug for ExportedIdentityAuditRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportedIdentityAuditRecord")
            .field("identifiers", &"REDACTED")
            .field("occurred_at", &self.occurred_at)
            .field("category", &self.category)
            .field("outcome", &self.outcome)
            .field("reason", &self.reason)
            .field("actor_kind", &self.actor_kind)
            .field("rule_version", &self.rule_version)
            .field("details", &self.details)
            .finish()
    }
}

/// Personal-data contribution for exactly one owner.
///
/// Includes identity-mapping metadata and that owner's audit records. Excludes
/// authentication secrets, trust material, other users' data, and deleted-identity
/// tombstones (no owner key; not part of this port).
#[derive(Clone, PartialEq, Eq)]
pub struct IdentityExportContribution {
    product_user_id: ProductUserId,
    product_user_created_at: Option<ServerInstant>,
    mappings: Vec<ExportedIdentityMapping>,
    audit_records: Vec<ExportedIdentityAuditRecord>,
}

impl IdentityExportContribution {
    /// Assemble one owner contribution. The application service still fail-closes if any
    /// nested row names a different owner.
    #[must_use]
    pub fn new(
        product_user_id: ProductUserId,
        product_user_created_at: Option<ServerInstant>,
        mappings: Vec<ExportedIdentityMapping>,
        audit_records: Vec<ExportedIdentityAuditRecord>,
    ) -> Self {
        Self {
            product_user_id,
            product_user_created_at,
            mappings,
            audit_records,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn product_user_created_at(&self) -> Option<ServerInstant> {
        self.product_user_created_at
    }

    #[must_use]
    pub fn mappings(&self) -> &[ExportedIdentityMapping] {
        &self.mappings
    }

    #[must_use]
    pub fn audit_records(&self) -> &[ExportedIdentityAuditRecord] {
        &self.audit_records
    }
}

impl fmt::Debug for IdentityExportContribution {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IdentityExportContribution")
            .field("identifiers", &"REDACTED")
            .field("product_user_created_at", &self.product_user_created_at)
            .field("mappings", &self.mappings)
            .field("audit_records", &self.audit_records)
            .finish()
    }
}

/// Owner-scoped persistence failures. Credential-safe: no subject, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IdentityExportRepositoryError {
    #[error("identity export repository is unavailable")]
    Unavailable,
    #[error("stored identity export state is invalid")]
    CorruptStoredState,
}

/// Application-owned port that loads one owner's personal-data contribution.
///
/// Implementations MUST:
/// - look up solely by the supplied [`ProductUserId`];
/// - return only that owner's product-user, mapping/policy, and audit rows;
/// - omit authentication secrets, trust material, digest keys, and deleted-identity
///   tombstones;
/// - never use an external subject, issuer, or binding as owner lookup authority.
#[async_trait]
pub trait IdentityExportRepository: Send + Sync {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<IdentityExportContribution, IdentityExportRepositoryError>;
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExportContributionError {
    #[error("identity export is unavailable")]
    Unavailable,
    #[error("stored identity export state is invalid")]
    CorruptStoredState,
}

/// Reads the module-owned export contribution through owner-scoped ports only.
#[derive(Clone)]
pub struct ExportContribution {
    repository: Arc<dyn IdentityExportRepository>,
}

impl ExportContribution {
    #[must_use]
    pub fn new(repository: Arc<dyn IdentityExportRepository>) -> Self {
        Self { repository }
    }

    /// Load the personal-data contribution for one owner.
    ///
    /// An empty contribution is success: unknown owners are indistinguishable from
    /// owners with no stored rows (non-enumerating). Foreign owner IDs in the port
    /// result fail closed.
    pub async fn contribute(
        &self,
        command: ExportContributionCommand,
    ) -> Result<IdentityExportContribution, ExportContributionError> {
        let contribution = self
            .repository
            .load_for_owner(command.product_user_id())
            .await
            .map_err(map_repository_error)?;
        assert_owner_scoped(command.product_user_id(), &contribution)?;
        Ok(contribution)
    }
}

fn map_repository_error(error: IdentityExportRepositoryError) -> ExportContributionError {
    match error {
        IdentityExportRepositoryError::Unavailable => ExportContributionError::Unavailable,
        IdentityExportRepositoryError::CorruptStoredState => {
            ExportContributionError::CorruptStoredState
        }
    }
}

fn assert_owner_scoped(
    requested: ProductUserId,
    contribution: &IdentityExportContribution,
) -> Result<(), ExportContributionError> {
    if contribution.product_user_id() != requested {
        return Err(ExportContributionError::CorruptStoredState);
    }
    if contribution
        .mappings()
        .iter()
        .any(|mapping| mapping.product_user_id() != requested)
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

    use super::*;
    use crate::application::ports::identity_audit::{
        IdentityAuditCorrelationId, IdentityAuditDetail, IdentityAuditDetailValue,
        IdentityAuditLabel, IdentityAuditVersion,
    };
    use crate::domain::external_identity::ExternalIdentity;

    const OWNER_SEED: u8 = 0x11;
    const OTHER_SEED: u8 = 0x99;
    const CREATED_AT_MICROS: i64 = 1_700_000_000_000_000;
    const SUBJECT: &str = "leaked-subject-xyz";
    const ISSUER: &str = "https://issuer.example/leaked";

    #[derive(Clone)]
    struct FakeExportRepository {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<IdentityExportContribution, IdentityExportRepositoryError>,
    }

    #[async_trait]
    impl IdentityExportRepository for FakeExportRepository {
        async fn load_for_owner(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<IdentityExportContribution, IdentityExportRepositoryError> {
            self.seen.lock().expect("seen lock").push(product_user_id);
            self.result.clone()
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

    fn command() -> ExportContributionCommand {
        ExportContributionCommand::new(owner_id())
    }

    fn created_at() -> ServerInstant {
        ServerInstant::from_unix_micros(CREATED_AT_MICROS)
    }

    fn mapping_rule_version() -> MappingRuleVersion {
        MappingRuleVersion::new("mapping-v1".to_owned()).expect("mapping rule version")
    }

    fn external_identity() -> ExternalIdentity {
        ExternalIdentity::from_verified(ISSUER.to_owned(), SUBJECT.to_owned())
            .expect("verified identity")
    }

    fn policy() -> ExportedAccountPolicy {
        ExportedAccountPolicy::new(
            PolicyLifecycle::Active,
            ProductAccessDecision::Allowed,
            RequiredConsentDecision::Satisfied,
            AdultEligibilityDecision::Confirmed,
            Some(AdultPolicyEvidence {
                kind: "internal_verified_age".to_owned(),
                version: "age-v1".to_owned(),
            }),
            "source-v1".to_owned(),
            "policy-v1".to_owned(),
            created_at(),
            ServerInstant::from_unix_micros(CREATED_AT_MICROS + 1),
        )
    }

    fn mapping_for(product_user_id: ProductUserId) -> ExportedIdentityMapping {
        ExportedIdentityMapping::new(
            product_user_id,
            IdentityMappingId::from_bytes(uuid_bytes(0x21)),
            created_at(),
            mapping_rule_version(),
            external_identity(),
            policy(),
        )
    }

    fn audit_for(product_user_id: ProductUserId) -> ExportedIdentityAuditRecord {
        ExportedIdentityAuditRecord::new(
            product_user_id,
            created_at(),
            IdentityAuditLabel::new("mapping_creation".to_owned()).expect("category"),
            IdentityAuditLabel::new("created".to_owned()).expect("outcome"),
            IdentityAuditLabel::new("first_access".to_owned()).expect("reason"),
            Some(IdentityAuditCorrelationId(uuid_bytes(0x31))),
            IdentityAuditLabel::new("system".to_owned()).expect("actor"),
            IdentityAuditVersion::new("identity-audit-v1".to_owned()).expect("version"),
            vec![IdentityAuditDetail::MappingRuleVersion(
                IdentityAuditDetailValue::new("mapping-v1".to_owned()).expect("detail"),
            )],
        )
    }

    fn contribution_for(product_user_id: ProductUserId) -> IdentityExportContribution {
        IdentityExportContribution::new(
            product_user_id,
            Some(created_at()),
            vec![mapping_for(product_user_id)],
            vec![audit_for(product_user_id)],
        )
    }

    fn service(
        result: Result<IdentityExportContribution, IdentityExportRepositoryError>,
    ) -> (ExportContribution, Arc<Mutex<Vec<ProductUserId>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(FakeExportRepository {
            seen: Arc::clone(&seen),
            result,
        });
        (ExportContribution::new(repository), seen)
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
        let (service, seen) = service(Ok(expected.clone()));

        let contribution = ready(service.contribute(command())).expect("owner contribution");

        assert_eq!(contribution, expected);
        assert_eq!(seen.lock().expect("seen lock").as_slice(), [owner_id()]);
        assert_eq!(contribution.product_user_id(), owner_id());
        assert_eq!(contribution.product_user_created_at(), Some(created_at()));
        assert_eq!(contribution.mappings().len(), 1);
        assert_eq!(
            contribution.mappings()[0]
                .external_identity()
                .subject()
                .as_str(),
            SUBJECT
        );
        assert_eq!(contribution.audit_records().len(), 1);
        assert_eq!(
            contribution.audit_records()[0].category().as_str(),
            "mapping_creation"
        );
        assert_eq!(
            contribution.audit_records()[0].details()[0]
                .value()
                .as_str(),
            "mapping-v1"
        );
    }

    #[test]
    fn unknown_owner_returns_an_empty_non_enumerating_contribution() {
        let empty = IdentityExportContribution::new(owner_id(), None, Vec::new(), Vec::new());
        let (service, _) = service(Ok(empty.clone()));

        let contribution = ready(service.contribute(command())).expect("empty contribution");

        assert_eq!(contribution, empty);
        assert!(contribution.mappings().is_empty());
        assert!(contribution.audit_records().is_empty());
        assert_eq!(contribution.product_user_created_at(), None);
    }

    #[test]
    fn foreign_owner_on_contribution_header_fails_closed() {
        let (service, _) = service(Ok(contribution_for(other_id())));

        assert_eq!(
            ready(service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_mapping_row_fails_closed() {
        let mixed = IdentityExportContribution::new(
            owner_id(),
            Some(created_at()),
            vec![mapping_for(other_id())],
            vec![audit_for(owner_id())],
        );
        let (service, _) = service(Ok(mixed));

        assert_eq!(
            ready(service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn foreign_audit_row_fails_closed() {
        let mixed = IdentityExportContribution::new(
            owner_id(),
            Some(created_at()),
            vec![mapping_for(owner_id())],
            vec![audit_for(other_id())],
        );
        let (service, _) = service(Ok(mixed));

        assert_eq!(
            ready(service.contribute(command())),
            Err(ExportContributionError::CorruptStoredState)
        );
    }

    #[test]
    fn unavailable_repository_fails_closed() {
        let (service, seen) = service(Err(IdentityExportRepositoryError::Unavailable));

        assert_eq!(
            ready(service.contribute(command())),
            Err(ExportContributionError::Unavailable)
        );
        assert_eq!(seen.lock().expect("seen lock").as_slice(), [owner_id()]);
    }

    #[test]
    fn debug_redacts_identifiers_and_excludes_secrets_trust_material_and_tombstones() {
        let contribution = contribution_for(owner_id());
        let rendered = format!(
            "{:?} {:?} {:?} {:?}",
            command(),
            contribution,
            mapping_for(owner_id()),
            audit_for(owner_id())
        );

        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(SUBJECT));
        assert!(!rendered.contains(ISSUER));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("bearer"));
        assert!(!rendered.contains("token"));
        assert!(!rendered.contains("digest"));
        assert!(!rendered.contains("tombstone"));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("secret"));
    }
}
