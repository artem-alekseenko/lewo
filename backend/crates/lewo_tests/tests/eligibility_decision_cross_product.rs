//! Phase 11 eligibility decision cross-product (AC-US1-004/005, RISK-019/020,
//! FM-DEPENDENCY-001, FM-EXP-006).
//!
//! Drives the real `ResolveProductUser` use case across the full product-access ×
//! required-consent cross-product and every adult experiment-eligibility state. The
//! production decision logic (not a duplicated test table) determines every outcome; the
//! test only declares the expected classification as data. The opaque policy principal is
//! provisioned through the real Phase 10 policy repository, while the mapping and tombstone
//! boundaries are exercised through in-test port doubles so the fail-closed access/consent
//! gate can be observed without persisting states the atomic mapping adapter would create.

use std::sync::Arc;
use std::sync::Mutex;

use anyhow::Result;
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use async_trait::async_trait;
use identity_access::application::ports::{
    AdultEligibilityDecision, AdultPolicyEvidence, AppendIdentityAuditRecord, ExternalIdentity,
    IdentityAudit, IdentityAuditAppended, IdentityAuditCorrelationId, IdentityAuditError,
    MappingCreateOutcome, MappingRepository, MappingRepositoryError, MappingResolution,
    MappingRuleVersion, PolicyLifecycle, PolicyPrincipalId, ProductAccessDecision,
    ProvisionPolicyPrincipalCommand, RequiredConsentDecision, TombstoneLookupResult,
    TombstoneRepository, TombstoneRepositoryError,
};
use identity_access::application::{
    AuthorizeActiveUser, IdentityAuditPolicy, MappingConflictAlert, ResolveProductUser,
    ResolveProductUserError,
};
use identity_access::domain::eligibility::{EligibilityDecisionKind, ExperimentEligibility};
use identity_access::phase10_test_support::SqlxPolicyRepository;
use lewo_tests::identity_phase11::{
    ComposedIdentityResolutionUnitOfWork, production_policy_provisioner,
};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use test_support::{FixedClock, IsolatedDatabase, PostgresTestEnv, runtime_settings_fixture};
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x3c; 16]);

/// Records every audit record emitted by the real use case for later inspection.
#[derive(Default)]
struct RecordingAudit {
    records: Mutex<Vec<AppendIdentityAuditRecord>>,
}

#[async_trait]
impl IdentityAudit for RecordingAudit {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        self.records.lock().expect("audit lock").push(record);
        Ok(IdentityAuditAppended)
    }
}

impl RecordingAudit {
    fn categories(&self) -> Vec<String> {
        self.records
            .lock()
            .expect("audit lock")
            .iter()
            .map(|record| record.category.as_str().to_owned())
            .collect()
    }
}

/// Deterministic mapping double that records how many product users it would create.
struct CountingMapping {
    creations: Mutex<u32>,
}

impl CountingMapping {
    fn new() -> Self {
        Self {
            creations: Mutex::new(0),
        }
    }

    fn creation_count(&self) -> u32 {
        *self.creations.lock().expect("creation lock")
    }
}

#[async_trait]
impl MappingRepository for CountingMapping {
    async fn find_by_policy_principal(
        &self,
        _policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError> {
        Ok(None)
    }

    async fn create_or_resolve(
        &self,
        _policy_principal_id: PolicyPrincipalId,
        _mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError> {
        let mut count = self.creations.lock().expect("creation lock");
        *count += 1;
        Ok(MappingResolution {
            product_user_id: ProductUserId::from_bytes([0x51; 16]),
            outcome: MappingCreateOutcome::Created,
        })
    }
}

/// Tombstone double that never blocks; the anti-rebinding path has its own suite.
struct NotBlockedTombstone;

#[async_trait]
impl TombstoneRepository for NotBlockedTombstone {
    async fn validate_active_key_coverage(&self) -> Result<(), TombstoneRepositoryError> {
        Ok(())
    }

    async fn create(
        &self,
        _external_identity: &ExternalIdentity,
    ) -> Result<identity_access::application::ports::TombstoneWriteResult, TombstoneRepositoryError>
    {
        unreachable!("resolution never writes tombstones")
    }

    async fn lookup(
        &self,
        _external_identity: &ExternalIdentity,
    ) -> Result<TombstoneLookupResult, TombstoneRepositoryError> {
        Ok(TombstoneLookupResult::NotBlocked)
    }
}

struct EligibilityHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    identity: PgPool,
    clock: Arc<FixedClock>,
}

impl EligibilityHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE identity_phase11_elig LOGIN PASSWORD 'synthetic_phase11_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_phase11_elig"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;
        admin.close().await;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_phase11_elig");
        let _ = identity_url.set_password(Some("synthetic_phase11_password"));
        let mut settings_source = runtime_settings_fixture();
        settings_source.insert(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            identity_url.to_string(),
        );
        let settings = RuntimeSettings::load(&settings_source)?;
        let pools = SchemaScopedPoolSet::from_settings(&settings)?;
        let identity = pools.identity_access.pool().clone();
        sqlx::query("SELECT 1").execute(&identity).await?;

        Ok(Self {
            _environment: environment,
            database,
            identity,
            clock: Arc::new(FixedClock::from_unix_micros(NOW_MICROS)),
        })
    }

    async fn provision(
        &self,
        subject: &str,
        access: ProductAccessDecision,
        consent: RequiredConsentDecision,
        adult: AdultEligibilityDecision,
    ) -> Result<ExternalIdentity> {
        let identity = external_identity(subject);
        let adult_evidence = match adult {
            AdultEligibilityDecision::Confirmed | AdultEligibilityDecision::Ineligible => {
                Some(AdultPolicyEvidence {
                    kind: "synthetic-attestation".to_owned(),
                    version: "synthetic-adult-v1".to_owned(),
                })
            }
            AdultEligibilityDecision::Unknown | AdultEligibilityDecision::Unavailable => None,
        };
        let provisioner = production_policy_provisioner(self.identity.clone(), self.clock.clone())?;
        provisioner
            .provision(ProvisionPolicyPrincipalCommand {
                external_identity: identity.clone(),
                source_version: "synthetic-source-v1".to_owned(),
                lifecycle: PolicyLifecycle::Active,
                product_access: access,
                required_consent: consent,
                adult_eligibility: adult,
                adult_evidence,
                policy_version: format!("synthetic-policy-{subject}"),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            })
            .await?;
        Ok(identity)
    }

    fn policy_repository(&self) -> Arc<SqlxPolicyRepository> {
        Arc::new(SqlxPolicyRepository::new(self.identity.clone()))
    }

    /// Wire the real use case with a fresh recorder and deterministic port doubles.
    fn resolver(
        &self,
    ) -> (
        ResolveProductUser,
        Arc<RecordingAudit>,
        Arc<CountingMapping>,
    ) {
        let recorder = Arc::new(RecordingAudit::default());
        let mapping = Arc::new(CountingMapping::new());
        let audit: Arc<dyn IdentityAudit> = recorder.clone();
        let audit_policy =
            IdentityAuditPolicy::new(audit.clone(), "synthetic_producer", "audit-rule-v1")
                .expect("audit policy");
        let unit_of_work = Arc::new(ComposedIdentityResolutionUnitOfWork::new(
            self.policy_repository(),
            mapping.clone(),
            Arc::new(NotBlockedTombstone),
            audit,
        ));
        let resolver = ResolveProductUser::new(
            unit_of_work,
            AuthorizeActiveUser::new(audit_policy.clone()),
            audit_policy.clone(),
            MappingConflictAlert::new(audit_policy),
            MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned()).expect("rule"),
        );
        (resolver, recorder, mapping)
    }

    async fn cleanup(self) -> Result<()> {
        self.identity.close().await;
        self.database.cleanup().await
    }
}

fn external_identity(subject: &str) -> ExternalIdentity {
    ExternalIdentity::synthetic_for_tests(
        "https://securetoken.google.com/lewo-phase11".to_owned(),
        subject.to_owned(),
    )
    .expect("bounded synthetic identity")
}

/// Expected public classification for one access/consent pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpectedGate {
    Eligible,
    Denied(ResolveProductUserError),
    Unavailable(EligibilityDecisionKind),
}

/// Authoritative 4×4 product-access × required-consent expectation table.
const ACCESS_CONSENT_EXPECTATIONS: [(
    ProductAccessDecision,
    RequiredConsentDecision,
    ExpectedGate,
); 16] = [
    (
        ProductAccessDecision::Allowed,
        RequiredConsentDecision::Satisfied,
        ExpectedGate::Eligible,
    ),
    (
        ProductAccessDecision::Allowed,
        RequiredConsentDecision::Unsatisfied,
        ExpectedGate::Denied(ResolveProductUserError::RequiredConsentUnsatisfied),
    ),
    (
        ProductAccessDecision::Allowed,
        RequiredConsentDecision::Unknown,
        ExpectedGate::Unavailable(EligibilityDecisionKind::RequiredConsent),
    ),
    (
        ProductAccessDecision::Allowed,
        RequiredConsentDecision::Unavailable,
        ExpectedGate::Unavailable(EligibilityDecisionKind::RequiredConsent),
    ),
    (
        ProductAccessDecision::Denied,
        RequiredConsentDecision::Satisfied,
        ExpectedGate::Denied(ResolveProductUserError::ProductAccessDenied),
    ),
    (
        ProductAccessDecision::Denied,
        RequiredConsentDecision::Unsatisfied,
        ExpectedGate::Denied(ResolveProductUserError::ProductAccessDenied),
    ),
    (
        ProductAccessDecision::Denied,
        RequiredConsentDecision::Unknown,
        ExpectedGate::Denied(ResolveProductUserError::ProductAccessDenied),
    ),
    (
        ProductAccessDecision::Denied,
        RequiredConsentDecision::Unavailable,
        ExpectedGate::Denied(ResolveProductUserError::ProductAccessDenied),
    ),
    (
        ProductAccessDecision::Unknown,
        RequiredConsentDecision::Satisfied,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unknown,
        RequiredConsentDecision::Unsatisfied,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unknown,
        RequiredConsentDecision::Unknown,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unknown,
        RequiredConsentDecision::Unavailable,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unavailable,
        RequiredConsentDecision::Satisfied,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unavailable,
        RequiredConsentDecision::Unsatisfied,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unavailable,
        RequiredConsentDecision::Unknown,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
    (
        ProductAccessDecision::Unavailable,
        RequiredConsentDecision::Unavailable,
        ExpectedGate::Unavailable(EligibilityDecisionKind::ProductAccess),
    ),
];

#[tokio::test]
async fn eligibility_access_and_consent_cross_product_is_fail_closed() -> Result<()> {
    let harness = EligibilityHarness::start("eligibility_cross_product").await?;

    for (access, consent, expected) in ACCESS_CONSENT_EXPECTATIONS {
        let subject = format!("elig-{}-{}", access.as_str(), consent.as_str());
        let identity = harness
            .provision(&subject, access, consent, AdultEligibilityDecision::Unknown)
            .await?;
        let (resolver, recorder, mapping) = harness.resolver();
        let outcome = resolver.resolve(&identity, Some(CORRELATION)).await;

        match expected {
            ExpectedGate::Eligible => {
                assert!(
                    outcome.is_ok(),
                    "allowed access with satisfied consent must resolve ({subject})"
                );
                assert_eq!(
                    mapping.creation_count(),
                    1,
                    "the only eligible combination provisions exactly one mapping ({subject})"
                );
                assert!(
                    recorder
                        .categories()
                        .iter()
                        .any(|c| c == "mapping_creation"),
                    "eligible resolution audits its first-access creation ({subject})"
                );
            }
            ExpectedGate::Denied(expected) => {
                assert_eq!(
                    outcome.expect_err("denied combination fails closed"),
                    expected,
                    "wrong denial classification ({subject})"
                );
                assert_eq!(
                    mapping.creation_count(),
                    0,
                    "a denied decision must never create a ProductUser ({subject})"
                );
                let expected_category = match expected {
                    ResolveProductUserError::ProductAccessDenied => "access_denied",
                    ResolveProductUserError::RequiredConsentUnsatisfied => "consent_denied",
                    other => unreachable!("unexpected denial {other:?}"),
                };
                assert!(
                    recorder.categories().iter().any(|c| c == expected_category),
                    "denied decision must be audited as {expected_category} ({subject})"
                );
            }
            ExpectedGate::Unavailable(kind) => {
                assert_eq!(
                    outcome.expect_err("unknown/unavailable decision fails closed"),
                    ResolveProductUserError::EligibilityUnavailable(kind),
                    "unknown/unavailable must fail closed on {kind:?} ({subject})"
                );
                assert_eq!(
                    mapping.creation_count(),
                    0,
                    "an unavailable decision must never create a ProductUser ({subject})"
                );
                let expected_category = match kind {
                    EligibilityDecisionKind::ProductAccess => "access_unknown",
                    EligibilityDecisionKind::RequiredConsent => "consent_unknown",
                };
                assert!(
                    recorder.categories().iter().any(|c| c == expected_category),
                    "unavailable decision must be audited as {expected_category} ({subject})"
                );
            }
        }
    }
    harness.cleanup().await
}

#[tokio::test]
async fn eligibility_missing_principal_fails_closed_as_unavailable() -> Result<()> {
    let harness = EligibilityHarness::start("eligibility_missing_principal").await?;
    // A never-provisioned identity is not a reliable "denied" decision; it fails closed.
    let identity = external_identity("elig-missing-principal");
    let (resolver, recorder, mapping) = harness.resolver();
    let outcome = resolver.resolve(&identity, Some(CORRELATION)).await;
    assert_eq!(
        outcome.expect_err("missing principal must fail closed"),
        ResolveProductUserError::EligibilityUnavailable(EligibilityDecisionKind::ProductAccess)
    );
    assert_eq!(mapping.creation_count(), 0);
    assert!(recorder.categories().iter().any(|c| c == "access_unknown"));
    harness.cleanup().await
}

#[tokio::test]
async fn eligibility_adult_states_route_guided_without_assignment() -> Result<()> {
    let harness = EligibilityHarness::start("eligibility_adult_states").await?;
    let cases = [
        (
            AdultEligibilityDecision::Confirmed,
            ExperimentEligibility::Assignable,
        ),
        (
            AdultEligibilityDecision::Ineligible,
            ExperimentEligibility::GuidedWithoutAssignment,
        ),
        (
            AdultEligibilityDecision::Unknown,
            ExperimentEligibility::GuidedWithoutAssignment,
        ),
        (
            AdultEligibilityDecision::Unavailable,
            ExperimentEligibility::GuidedWithoutAssignment,
        ),
    ];

    for (adult, expected) in cases {
        let subject = format!("elig-adult-{}", adult.as_str());
        let identity = harness
            .provision(
                &subject,
                ProductAccessDecision::Allowed,
                RequiredConsentDecision::Satisfied,
                adult,
            )
            .await?;
        let (resolver, _recorder, mapping) = harness.resolver();
        let resolved = resolver
            .resolve(&identity, Some(CORRELATION))
            .await
            .expect("allowed + satisfied always keeps onboarding available");
        assert_eq!(
            resolved.experiment_eligibility(),
            expected,
            "only a confirmed adult decision is assignable ({subject})"
        );
        // Onboarding remains available regardless of the adult routing decision.
        assert_eq!(
            mapping.creation_count(),
            1,
            "onboarding stays available ({subject})"
        );
    }
    harness.cleanup().await
}
