//! Phase 10 policy-principal provisioning and identity persistence acceptance.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use async_trait::async_trait;
use identity_access::application::ports::{
    AdultEligibilityDecision, AdultPolicyEvidence, AppendIdentityAuditRecord, ExternalIdentity,
    ExternalTokenVerifier, IdentityAudit, IdentityAuditDetail, IdentityAuditDetailValue,
    IdentityAuditLabel, IdentityAuditVersion, MappingCreateOutcome, MappingRepository,
    MappingRuleVersion, PolicyLifecycle, PolicyRepository, ProductAccessDecision,
    ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult,
    RequiredConsentDecision, SecretBearerToken,
};
use identity_access::application::{IdentityAuditPolicy, PolicyPrincipalProvisioner};
use identity_access::interface::firebase_verifier::test_support::{
    CertificateHttpResponse, CertificateHttpSource, CertificateHttpSourceError,
    FixedCertificateRefreshJitter, build_firebase_verifier_with_dependencies,
};
use identity_access::interface::firebase_verifier::{
    FIREBASE_CERTIFICATES_URL, FirebaseVerifierSettings,
};
use identity_access::phase10_test_support::{
    SqlxIdentityAuditRepository, SqlxMappingRepository, SqlxPolicyProvisioningTransaction,
    SqlxPolicyRepository,
};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde::Deserialize;
use serde_json::{Value, json};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use test_support::architecture::{find_repo_root, scan_application_file};
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture,
};
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const TEST_PRIVATE_KEY: &str =
    include_str!("../../../dependency-probes/fixtures/jwt/private_pkcs8.pem");
const TEST_CERTIFICATE: &str = include_str!("../../../dependency-probes/fixtures/jwt/cert.pem");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PolicyFixtureManifest {
    fixture_family: String,
    clock_unix_micros: i64,
    valid: Vec<String>,
    invalid: Vec<String>,
    identity_only: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PolicyFixture {
    fixture_id: String,
    issuer: String,
    subject: String,
    source_version: String,
    lifecycle: String,
    product_access: String,
    required_consent: String,
    adult_eligibility: String,
    adult_evidence: Option<AdultEvidenceFixture>,
    policy_version: String,
    decided_at_micros: i64,
    valid_until_micros: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct AdultEvidenceFixture {
    kind: String,
    version: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityOnlyFixture {
    fixture_id: String,
    project_id: String,
    issuer: String,
    subject: String,
}

struct IdentityDatabase {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity: PgPool,
}

impl IdentityDatabase {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE identity_phase10 LOGIN PASSWORD 'synthetic_phase10_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_phase10"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_phase10");
        let _ = identity_url.set_password(Some("synthetic_phase10_password"));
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
            admin,
            identity,
        })
    }

    async fn count(&self, table: &str) -> Result<i64> {
        let statement = format!("SELECT COUNT(*)::bigint FROM identity_access.{table}");
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(statement))
            .fetch_one(&self.admin)
            .await?)
    }

    async fn cleanup(self) -> Result<()> {
        self.identity.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

fn load_manifest() -> Result<PolicyFixtureManifest> {
    FixtureLoader::from_repo_root()?
        .read_json(lewo_test_fixtures_root(), "policy_principals/manifest.json")
        .map_err(Into::into)
}

fn load_policy_fixture(relative: &str) -> Result<PolicyFixture> {
    FixtureLoader::from_repo_root()?
        .read_json(
            lewo_test_fixtures_root(),
            &format!("policy_principals/{relative}"),
        )
        .map_err(Into::into)
}

fn identity_from_fixture(fixture: &PolicyFixture) -> ExternalIdentity {
    ExternalIdentity::synthetic_for_tests(fixture.issuer.clone(), fixture.subject.clone())
        .expect("bounded synthetic fixture")
}

fn identity(issuer: &str, subject: &str) -> ExternalIdentity {
    ExternalIdentity::synthetic_for_tests(issuer.to_owned(), subject.to_owned())
        .expect("bounded synthetic identity")
}

fn command_from_fixture(fixture: &PolicyFixture) -> ProvisionPolicyPrincipalCommand {
    ProvisionPolicyPrincipalCommand {
        external_identity: identity_from_fixture(fixture),
        source_version: fixture.source_version.clone(),
        lifecycle: parse_lifecycle(&fixture.lifecycle),
        product_access: parse_product_access(&fixture.product_access),
        required_consent: parse_consent(&fixture.required_consent),
        adult_eligibility: parse_adult(&fixture.adult_eligibility),
        adult_evidence: fixture
            .adult_evidence
            .as_ref()
            .map(|evidence| AdultPolicyEvidence {
                kind: evidence.kind.clone(),
                version: evidence.version.clone(),
            }),
        policy_version: fixture.policy_version.clone(),
        decided_at: ServerInstant::from_unix_micros(fixture.decided_at_micros),
        valid_until: ServerInstant::from_unix_micros(fixture.valid_until_micros),
    }
}

fn parse_lifecycle(value: &str) -> PolicyLifecycle {
    match value {
        "active" => PolicyLifecycle::Active,
        "disabled" => PolicyLifecycle::Disabled,
        "deletion_pending" => PolicyLifecycle::DeletionPending,
        "deleted" => PolicyLifecycle::Deleted,
        _ => panic!("unsupported synthetic lifecycle"),
    }
}

fn parse_product_access(value: &str) -> ProductAccessDecision {
    match value {
        "allowed" => ProductAccessDecision::Allowed,
        "denied" => ProductAccessDecision::Denied,
        "unknown" => ProductAccessDecision::Unknown,
        "unavailable" => ProductAccessDecision::Unavailable,
        _ => panic!("unsupported synthetic product access"),
    }
}

fn parse_consent(value: &str) -> RequiredConsentDecision {
    match value {
        "satisfied" => RequiredConsentDecision::Satisfied,
        "unsatisfied" => RequiredConsentDecision::Unsatisfied,
        "unknown" => RequiredConsentDecision::Unknown,
        "unavailable" => RequiredConsentDecision::Unavailable,
        _ => panic!("unsupported synthetic consent"),
    }
}

fn parse_adult(value: &str) -> AdultEligibilityDecision {
    match value {
        "confirmed" => AdultEligibilityDecision::Confirmed,
        "ineligible" => AdultEligibilityDecision::Ineligible,
        "unknown" => AdultEligibilityDecision::Unknown,
        "unavailable" => AdultEligibilityDecision::Unavailable,
        _ => panic!("unsupported synthetic adult state"),
    }
}

fn make_provisioner(
    pool: &PgPool,
) -> (
    Arc<SqlxPolicyRepository>,
    PolicyPrincipalProvisioner,
    Arc<FixedClock>,
) {
    let repository = Arc::new(SqlxPolicyRepository::new(pool.clone()));
    let clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
    let provisioner = PolicyPrincipalProvisioner::new(
        Arc::new(SqlxPolicyProvisioningTransaction::new(
            pool.clone(),
            clock.clone(),
        )),
        clock.clone(),
        IdentityAuditPolicy::new(
            Arc::new(SqlxIdentityAuditRepository::new(
                pool.clone(),
                clock.clone(),
            )),
            "synthetic_producer",
            "audit-rule-v1",
        )
        .expect("audit policy"),
    );
    (repository, provisioner, clock)
}

#[tokio::test]
async fn identity_policy_principal_valid_states_persist_exactly_without_positive_inference()
-> Result<()> {
    let database = IdentityDatabase::start("identity_policy_states").await?;
    let manifest = load_manifest()?;
    assert_eq!(manifest.fixture_family, "policy_principals");
    assert_eq!(manifest.clock_unix_micros, NOW_MICROS);
    assert_eq!(manifest.valid.len(), 13);
    let (repository, provisioner, _) = make_provisioner(&database.identity);

    for relative in &manifest.valid {
        let fixture = load_policy_fixture(relative)?;
        assert!(
            fixture.fixture_id.starts_with("policy-"),
            "fixture IDs must be stable and synthetic"
        );
        let command = command_from_fixture(&fixture);
        assert_eq!(
            provisioner.provision(command).await?,
            ProvisionPolicyPrincipalResult::Created
        );
        let snapshot = repository
            .find_by_external_identity(&identity_from_fixture(&fixture))
            .await?
            .expect("explicitly provisioned principal");
        assert_eq!(snapshot.source_version, fixture.source_version);
        assert_eq!(snapshot.lifecycle, parse_lifecycle(&fixture.lifecycle));
        assert_eq!(
            snapshot.product_access,
            parse_product_access(&fixture.product_access)
        );
        assert_eq!(
            snapshot.required_consent,
            parse_consent(&fixture.required_consent)
        );
        assert_eq!(
            snapshot.adult_eligibility,
            parse_adult(&fixture.adult_eligibility)
        );
        assert_eq!(snapshot.policy_version, fixture.policy_version);
        assert_eq!(
            snapshot.adult_evidence.is_some(),
            fixture.adult_evidence.is_some()
        );
        assert_eq!(
            snapshot.product_access.is_reliably_allowed(),
            fixture.product_access == "allowed"
        );
        assert_eq!(
            snapshot.required_consent.is_reliably_satisfied(),
            fixture.required_consent == "satisfied"
        );
    }

    let idempotent = load_policy_fixture("valid/allowed_satisfied.json")?;
    assert_eq!(
        provisioner
            .provision(command_from_fixture(&idempotent))
            .await?,
        ProvisionPolicyPrincipalResult::Unchanged
    );
    assert_eq!(database.count("policy_principals").await?, 13);
    assert_eq!(database.count("account_policy_states").await?, 13);
    assert_eq!(database.count("product_users").await?, 0);
    assert_eq!(database.count("external_identity_mappings").await?, 0);
    database.cleanup().await
}

#[tokio::test]
async fn identity_policy_principal_missing_stale_ambiguous_and_conflicting_evidence_fails_closed()
-> Result<()> {
    let database = IdentityDatabase::start("identity_policy_invalid").await?;
    let manifest = load_manifest()?;
    let (_, provisioner, _) = make_provisioner(&database.identity);
    let expected = [
        ProvisionPolicyPrincipalError::StaleEvidence,
        ProvisionPolicyPrincipalError::AmbiguousEvidence,
        ProvisionPolicyPrincipalError::ConflictingEvidence,
        ProvisionPolicyPrincipalError::MissingData,
    ];
    assert_eq!(manifest.invalid.len(), expected.len());
    for (relative, expected) in manifest.invalid.iter().zip(expected) {
        let fixture = load_policy_fixture(relative)?;
        assert_eq!(
            provisioner
                .provision(command_from_fixture(&fixture))
                .await
                .expect_err("invalid evidence must fail closed"),
            expected,
            "{}",
            fixture.fixture_id
        );
    }
    assert_eq!(database.count("policy_principals").await?, 0);
    assert_eq!(database.count("account_policy_states").await?, 0);

    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;
    provisioner
        .provision(command_from_fixture(&fixture))
        .await?;
    let mut conflicting = command_from_fixture(&fixture);
    conflicting.product_access = ProductAccessDecision::Denied;
    assert_eq!(
        provisioner
            .provision(conflicting)
            .await
            .expect_err("same policy version cannot silently change evidence"),
        ProvisionPolicyPrincipalError::PersistenceConflict
    );
    let stored: String = sqlx::query_scalar(
        "SELECT product_access
           FROM identity_access.account_policy_states",
    )
    .fetch_one(&database.admin)
    .await?;
    assert_eq!(stored, "allowed");
    database.cleanup().await
}

#[tokio::test]
async fn identity_policy_update_versions_follow_decision_not_provenance_assumptions() -> Result<()>
{
    let database = IdentityDatabase::start("identity_policy_updates").await?;
    let (_, provisioner, _) = make_provisioner(&database.identity);
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;

    let mut same_source = command_from_fixture(&fixture);
    same_source.external_identity = identity(
        fixture.issuer.as_str(),
        "synthetic-policy-update-same-source",
    );
    same_source.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 10_000_000);
    provisioner.provision(same_source.clone()).await?;
    let mut newer_policy = same_source;
    newer_policy.policy_version = "synthetic-policy-v2".to_owned();
    newer_policy.product_access = ProductAccessDecision::Denied;
    newer_policy.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 9_000_000);
    assert_eq!(
        provisioner.provision(newer_policy).await?,
        ProvisionPolicyPrincipalResult::Updated,
        "same source_version may produce a newer policy decision"
    );

    let mut same_policy = command_from_fixture(&fixture);
    same_policy.external_identity = identity(
        fixture.issuer.as_str(),
        "synthetic-policy-update-same-policy",
    );
    same_policy.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 10_000_000);
    provisioner.provision(same_policy.clone()).await?;
    let mut changed_under_same_policy = same_policy;
    changed_under_same_policy.source_version = "synthetic-source-v2".to_owned();
    changed_under_same_policy.required_consent = RequiredConsentDecision::Unsatisfied;
    changed_under_same_policy.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 9_000_000);
    assert_eq!(
        provisioner.provision(changed_under_same_policy).await,
        Err(ProvisionPolicyPrincipalError::PersistenceConflict),
        "a new source_version cannot silently replace changed content under one policy_version"
    );

    let mut stale = command_from_fixture(&fixture);
    stale.external_identity = identity(
        fixture.issuer.as_str(),
        "synthetic-policy-update-stale-decision",
    );
    stale.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 10_000_000);
    provisioner.provision(stale.clone()).await?;
    let mut different_policy_with_stale_time = stale;
    different_policy_with_stale_time.policy_version = "synthetic-policy-v2".to_owned();
    different_policy_with_stale_time.product_access = ProductAccessDecision::Denied;
    assert_eq!(
        provisioner
            .provision(different_policy_with_stale_time.clone())
            .await,
        Err(ProvisionPolicyPrincipalError::PersistenceConflict),
        "a different policy_version cannot reuse decided_at for changed state"
    );
    different_policy_with_stale_time.decided_at =
        ServerInstant::from_unix_micros(NOW_MICROS - 11_000_000);
    assert_eq!(
        provisioner
            .provision(different_policy_with_stale_time)
            .await,
        Err(ProvisionPolicyPrincipalError::PersistenceConflict),
        "a different policy_version cannot move decided_at backward"
    );

    let mut replay = command_from_fixture(&fixture);
    replay.external_identity = identity(fixture.issuer.as_str(), "synthetic-policy-update-replay");
    replay.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 10_000_000);
    assert_eq!(
        provisioner.provision(replay.clone()).await?,
        ProvisionPolicyPrincipalResult::Created
    );
    assert_eq!(
        provisioner.provision(replay).await?,
        ProvisionPolicyPrincipalResult::Unchanged,
        "an exact replay of the full state is idempotent"
    );
    database.cleanup().await
}

#[test]
fn identity_policy_lifecycle_transition_matrix_is_explicit_and_fail_closed() {
    let states = [
        PolicyLifecycle::Active,
        PolicyLifecycle::Disabled,
        PolicyLifecycle::DeletionPending,
        PolicyLifecycle::Deleted,
    ];
    let expected = [
        [true, true, true, true],
        [false, true, true, true],
        [false, false, true, true],
        [false, false, false, true],
    ];
    for (from_index, from) in states.iter().copied().enumerate() {
        for (to_index, to) in states.iter().copied().enumerate() {
            assert_eq!(
                from.transition_to(to).is_some(),
                expected[from_index][to_index],
                "unexpected lifecycle transition {from:?} -> {to:?}"
            );
        }
    }
}

#[tokio::test]
async fn identity_policy_deleted_lifecycle_cannot_reactivate() -> Result<()> {
    let database = IdentityDatabase::start("identity_policy_lifecycle").await?;
    let (_, provisioner, _) = make_provisioner(&database.identity);
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;
    let mut active = command_from_fixture(&fixture);
    active.external_identity = identity(
        fixture.issuer.as_str(),
        "synthetic-policy-lifecycle-terminal",
    );
    active.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 3_000_000);
    provisioner.provision(active.clone()).await?;

    let mut deleted = active.clone();
    deleted.lifecycle = PolicyLifecycle::Deleted;
    deleted.policy_version = "synthetic-policy-v2".to_owned();
    deleted.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 2_000_000);
    assert_eq!(
        provisioner.provision(deleted.clone()).await?,
        ProvisionPolicyPrincipalResult::Updated
    );

    let mut reactivated = deleted;
    reactivated.lifecycle = PolicyLifecycle::Active;
    reactivated.policy_version = "synthetic-policy-v3".to_owned();
    reactivated.decided_at = ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000);
    assert_eq!(
        provisioner.provision(reactivated).await,
        Err(ProvisionPolicyPrincipalError::PersistenceConflict),
        "the authoritative documents define no deleted-to-active restoration path"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_policy_write_is_atomic_errors_are_redacted_and_capability_is_schema_scoped()
-> Result<()> {
    let database = IdentityDatabase::start("identity_policy_atomic").await?;
    sqlx::raw_sql(
        "CREATE FUNCTION identity_access.reject_phase10_atomic_fixture()
         RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           IF NEW.policy_version = 'synthetic-atomic-failure' THEN
             RAISE EXCEPTION 'synthetic state insert failure';
           END IF;
           RETURN NEW;
         END $$;
         CREATE TRIGGER reject_phase10_atomic_fixture
         BEFORE INSERT ON identity_access.account_policy_states
         FOR EACH ROW EXECUTE FUNCTION identity_access.reject_phase10_atomic_fixture();",
    )
    .execute(&database.admin)
    .await?;

    let (_, provisioner, clock) = make_provisioner(&database.identity);
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;
    let mut command = command_from_fixture(&fixture);
    command.policy_version = "synthetic-atomic-failure".to_owned();
    let raw_subject = fixture.subject.clone();
    let error = provisioner
        .provision(command)
        .await
        .expect_err("triggered state insert failure");
    assert_eq!(error, ProvisionPolicyPrincipalError::RepositoryUnavailable);
    let rendered = format!("{error:?} {error}");
    for forbidden in [
        raw_subject.as_str(),
        "INSERT INTO",
        "SELECT ",
        "postgres://",
        "synthetic_phase10_password",
    ] {
        assert!(!rendered.contains(forbidden));
    }
    assert_eq!(database.count("policy_principals").await?, 0);
    assert_eq!(database.count("account_policy_states").await?, 0);

    let cross_schema = sqlx::query("SELECT COUNT(*) FROM language_profile.language_profiles")
        .execute(&database.identity)
        .await;
    assert!(
        cross_schema.is_err(),
        "identity role must not read profile schema"
    );

    let audit = SqlxIdentityAuditRepository::new(database.identity.clone(), clock);
    audit
        .append(AppendIdentityAuditRecord {
            category: IdentityAuditLabel::new("policy_provision".to_owned())?,
            outcome: IdentityAuditLabel::new("rejected".to_owned())?,
            reason: IdentityAuditLabel::new("invalid_evidence".to_owned())?,
            product_user_id: Some(ProductUserId::from_bytes([0x11; 16])),
            correlation_id: None,
            actor_kind: IdentityAuditLabel::new("synthetic_producer".to_owned())?,
            rule_version: IdentityAuditVersion::new("audit-rule-v1".to_owned())?,
            details: vec![IdentityAuditDetail::PolicyVersion(
                IdentityAuditDetailValue::new("synthetic-policy-v1".to_owned())?,
            )],
        })
        .await?;
    let occurred_at: i64 = sqlx::query_scalar(
        "SELECT (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint
           FROM identity_access.identity_audit_records",
    )
    .fetch_one(&database.admin)
    .await?;
    assert_eq!(occurred_at, NOW_MICROS);
    assert!(
        sqlx::query("UPDATE identity_access.identity_audit_records SET outcome = 'changed'")
            .execute(&database.identity)
            .await
            .is_err(),
        "runtime identity role and adapter are append-only"
    );

    let repo = find_repo_root()?;
    let service_path =
        repo.join("backend/crates/identity_access/src/application/provision_policy_principal.rs");
    let violations = scan_application_file(&repo, &service_path)?;
    assert!(
        violations.is_empty(),
        "application service must contain no SQL/SQLx/infrastructure dependency: {violations:?}"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_mapping_concurrency_losers_return_one_authoritative_winner_without_orphans()
-> Result<()> {
    let database = IdentityDatabase::start("identity_mapping_race").await?;
    let (policy_repository, provisioner, clock) = make_provisioner(&database.identity);
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;
    provisioner
        .provision(command_from_fixture(&fixture))
        .await?;
    let principal = policy_repository
        .find_by_external_identity(&identity_from_fixture(&fixture))
        .await?
        .expect("policy principal")
        .policy_principal_id;

    let mapping_repository = Arc::new(SqlxMappingRepository::new(database.identity.clone(), clock));
    let rule = MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned())?;
    let mut tasks = Vec::new();
    for _ in 0..25 {
        let repository = mapping_repository.clone();
        let rule = rule.clone();
        tasks.push(tokio::spawn(async move {
            repository.create_or_resolve(principal, &rule).await
        }));
    }
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await??);
    }
    let winner = results[0].product_user_id;
    assert!(
        results
            .iter()
            .all(|result| result.product_user_id == winner)
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result.outcome == MappingCreateOutcome::Created)
            .count(),
        1
    );
    assert!(
        results
            .iter()
            .any(|result| result.outcome == MappingCreateOutcome::AuthoritativeWinner)
    );
    assert_eq!(database.count("product_users").await?, 1);
    assert_eq!(database.count("external_identity_mappings").await?, 1);
    database.cleanup().await
}

#[derive(Debug)]
struct StaticCertificates {
    body: Vec<u8>,
}

#[async_trait]
impl CertificateHttpSource for StaticCertificates {
    async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError> {
        Ok(CertificateHttpResponse::new(
            200,
            Some("public, max-age=3600".to_owned()),
            Some("0".to_owned()),
            self.body.clone(),
        ))
    }
}

#[tokio::test]
async fn identity_bare_verified_firebase_identity_creates_no_policy_or_positive_state() -> Result<()>
{
    let database = IdentityDatabase::start("identity_bare_firebase").await?;
    let manifest = load_manifest()?;
    assert_eq!(manifest.identity_only.len(), 1);
    let fixture: IdentityOnlyFixture = FixtureLoader::from_repo_root()?.read_json(
        lewo_test_fixtures_root(),
        &format!("policy_principals/{}", manifest.identity_only[0]),
    )?;
    assert_eq!(fixture.fixture_id, "bare-verified-firebase-identity");

    let certificates = BTreeMap::from([("synthetic-key".to_owned(), TEST_CERTIFICATE)]);
    let source = Arc::new(StaticCertificates {
        body: serde_json::to_vec(&certificates)?,
    });
    let clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
    let settings = FirebaseVerifierSettings::new(
        fixture.project_id.clone(),
        fixture.issuer.clone(),
        FIREBASE_CERTIFICATES_URL.to_owned(),
    )?;
    let verifier = build_firebase_verifier_with_dependencies(
        settings,
        source,
        clock,
        Arc::new(FixedCertificateRefreshJitter::new(0)?),
    )?;
    let claims: Value = json!({
        "iss": fixture.issuer,
        "aud": fixture.project_id,
        "sub": fixture.subject,
        "exp": NOW_MICROS / 1_000_000 + 3600,
        "iat": NOW_MICROS / 1_000_000,
        "auth_time": NOW_MICROS / 1_000_000 - 30
    });
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("synthetic-key".to_owned());
    let token = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY.as_bytes())?,
    )?;
    let principal = verifier.verify(&SecretBearerToken::new(token)?).await?;
    assert_eq!(
        principal.external_identity().issuer().as_str(),
        claims["iss"].as_str().expect("issuer")
    );
    assert_eq!(
        principal.external_identity().subject().as_str(),
        claims["sub"].as_str().expect("subject")
    );

    assert_eq!(database.count("policy_principals").await?, 0);
    assert_eq!(database.count("account_policy_states").await?, 0);
    assert_eq!(database.count("product_users").await?, 0);
    assert_eq!(database.count("external_identity_mappings").await?, 0);
    let positive_states: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM identity_access.account_policy_states
          WHERE product_access = 'allowed' OR required_consent = 'satisfied'",
    )
    .fetch_one(&database.admin)
    .await?;
    assert_eq!(positive_states, 0);
    database.cleanup().await
}

#[tokio::test]
async fn identity_policy_provisioning_change_is_audited_through_the_real_flow() -> Result<()> {
    let database = IdentityDatabase::start("identity_policy_audit").await?;
    let clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
    let audit: Arc<dyn IdentityAudit> = Arc::new(SqlxIdentityAuditRepository::new(
        database.identity.clone(),
        clock.clone(),
    ));
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("audit policy");
    let provisioner = PolicyPrincipalProvisioner::new(
        Arc::new(SqlxPolicyProvisioningTransaction::new(
            database.identity.clone(),
            clock.clone(),
        )),
        clock,
        audit_policy,
    );
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;

    assert_eq!(
        provisioner
            .provision(command_from_fixture(&fixture))
            .await?,
        ProvisionPolicyPrincipalResult::Created
    );
    let provisioning_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM identity_access.identity_audit_records
          WHERE category = 'policy_provisioning' AND outcome = 'created'",
    )
    .fetch_one(&database.admin)
    .await?;
    assert_eq!(
        provisioning_audits, 1,
        "a Created provisioning change must emit exactly one audit record"
    );

    assert_eq!(
        provisioner
            .provision(command_from_fixture(&fixture))
            .await?,
        ProvisionPolicyPrincipalResult::Unchanged
    );
    let after_idempotent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM identity_access.identity_audit_records
          WHERE category = 'policy_provisioning'",
    )
    .fetch_one(&database.admin)
    .await?;
    assert_eq!(
        after_idempotent, 1,
        "an idempotent no-op provisioning is not a change and is not audited"
    );
    database.cleanup().await
}

#[tokio::test]
async fn identity_policy_provisioning_audit_failure_leaves_no_committed_change() -> Result<()> {
    let database = IdentityDatabase::start("identity_policy_audit_failure").await?;
    sqlx::raw_sql(
        "CREATE FUNCTION identity_access.reject_policy_provisioning_audit()
         RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           IF NEW.category = 'policy_provisioning' THEN
             RAISE EXCEPTION 'synthetic policy provisioning audit failure';
           END IF;
           RETURN NEW;
         END $$;
         CREATE TRIGGER reject_policy_provisioning_audit
         BEFORE INSERT ON identity_access.identity_audit_records
         FOR EACH ROW EXECUTE FUNCTION identity_access.reject_policy_provisioning_audit();",
    )
    .execute(&database.admin)
    .await?;

    let clock = Arc::new(FixedClock::from_unix_micros(NOW_MICROS));
    let audit: Arc<dyn IdentityAudit> = Arc::new(SqlxIdentityAuditRepository::new(
        database.identity.clone(),
        clock.clone(),
    ));
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("audit policy");
    let provisioner = PolicyPrincipalProvisioner::new(
        Arc::new(SqlxPolicyProvisioningTransaction::new(
            database.identity.clone(),
            clock.clone(),
        )),
        clock,
        audit_policy,
    );
    let fixture = load_policy_fixture("valid/allowed_satisfied.json")?;

    let error = provisioner
        .provision(command_from_fixture(&fixture))
        .await
        .expect_err("provisioning audit failure must fail closed");
    assert_eq!(
        error,
        ProvisionPolicyPrincipalError::RepositoryUnavailable,
        "audit persistence failure must roll back the provisioning transaction"
    );
    assert_eq!(database.count("policy_principals").await?, 0);
    assert_eq!(database.count("account_policy_states").await?, 0);
    assert_eq!(
        database.count("identity_audit_records").await?,
        0,
        "rejected provisioning audit rows must not be persisted"
    );

    sqlx::raw_sql(
        "DROP TRIGGER IF EXISTS reject_policy_provisioning_audit
             ON identity_access.identity_audit_records;
         DROP FUNCTION IF EXISTS identity_access.reject_policy_provisioning_audit();",
    )
    .execute(&database.admin)
    .await?;

    assert_eq!(
        provisioner
            .provision(command_from_fixture(&fixture))
            .await?,
        ProvisionPolicyPrincipalResult::Created
    );
    assert_eq!(database.count("policy_principals").await?, 1);
    assert_eq!(database.count("account_policy_states").await?, 1);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint
               FROM identity_access.identity_audit_records
              WHERE category = 'policy_provisioning'",
        )
        .fetch_one(&database.admin)
        .await?,
        1
    );

    assert_eq!(
        provisioner
            .provision(command_from_fixture(&fixture))
            .await?,
        ProvisionPolicyPrincipalResult::Unchanged
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint
               FROM identity_access.identity_audit_records
              WHERE category = 'policy_provisioning'",
        )
        .fetch_one(&database.admin)
        .await?,
        1,
        "exact replay must not duplicate provisioning audit"
    );
    database.cleanup().await
}

#[test]
fn architecture_policy_provisioner_requires_mandatory_audit_plan() -> Result<()> {
    let repo_root = find_repo_root()?;
    let provisioner_source = std::fs::read_to_string(
        repo_root
            .join("backend/crates/identity_access/src/application/provision_policy_principal.rs"),
    )?;
    assert!(
        !provisioner_source.contains("new_for_tests_without_audit"),
        "production provisioner must not expose unaudited constructors"
    );
    assert!(
        !provisioner_source.contains("audit_policy: Option"),
        "production provisioner must require audit policy"
    );

    let port_source = std::fs::read_to_string(repo_root.join(
        "backend/crates/identity_access/src/application/ports/policy_provisioning_transaction.rs",
    ))?;
    assert!(
        !port_source.contains("Option<ProvisioningAuditPlan>"),
        "production provisioning transaction must require audit plans"
    );
    Ok(())
}
