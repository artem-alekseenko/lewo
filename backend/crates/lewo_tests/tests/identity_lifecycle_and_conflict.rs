//! Phase 11 lifecycle, mapping-conflict, HTTP, audit, and retry acceptance
//! (FM-AUTH-008, FR-OBS-004, RISK-012).
//!
//! Proves through the real wired use cases that: a persistent mapping conflict denies with
//! the stable public `account_access_unavailable` (HTTP 409) while emitting one redacted
//! security alert per attempt and never auto-selecting, overwriting, or creating a mapping;
//! an unchanged automatic retry stays unresolved with the same public classification; and a
//! disabled or deleted lifecycle is denied through `AuthorizeActiveUser` as
//! `account_disabled`/`account_deleted` without leaking lifecycle metadata. The opaque
//! policy principal is provisioned through the real Phase 10 policy repository; the mapping
//! and tombstone boundaries use deterministic in-test port doubles because the accepted
//! schema's uniqueness guarantees make a genuine multi-row conflict impossible to persist.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;

use anyhow::Result;
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use api_runtime::http::{
    RequestCorrelationId, authorize_active_user_error_response, resolve_product_user_error_response,
};
use async_trait::async_trait;
use axum::http::StatusCode;
use axum::response::Response;
use http_body_util::BodyExt;
use identity_access::application::ports::{
    AdultEligibilityDecision, AppendIdentityAuditRecord, ExternalIdentity, IdentityAudit,
    IdentityAuditAppended, IdentityAuditCorrelationId, IdentityAuditError, MappingCreateOutcome,
    MappingRepository, MappingRepositoryError, MappingResolution, MappingRuleVersion,
    PolicyLifecycle, PolicyPrincipalId, PolicyRepository, ProductAccessDecision,
    ProvisionPolicyPrincipalCommand, RequiredConsentDecision, TombstoneLookupResult,
    TombstoneRepository, TombstoneRepositoryError, TombstoneWriteResult,
};
use identity_access::application::{
    AuthorizeActiveUser, AuthorizeActiveUserError, IdentityAuditPolicy, MappingConflictAlert,
    ResolveProductUser, ResolveProductUserError,
};
use identity_access::domain::mapping_conflict::MappingConflictKind;
use identity_access::phase10_test_support::SqlxPolicyRepository as SqlxPolicyRepositoryHandle;
use lewo_tests::identity_phase11::{
    ComposedIdentityResolutionUnitOfWork, CountingIdentityAudit, CountingMappingRepository,
    CountingPolicyRepository, CountingTombstoneRepository, RepositoryCallCounters,
    production_policy_provisioner,
};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use test_support::architecture::find_repo_root;
use test_support::{FixedClock, IsolatedDatabase, PostgresTestEnv, runtime_settings_fixture};
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x4d; 16]);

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
    fn records_for(&self, category: &str) -> Vec<AppendIdentityAuditRecord> {
        self.records
            .lock()
            .expect("audit lock")
            .iter()
            .filter(|record| record.category.as_str() == category)
            .cloned()
            .collect()
    }

    fn category_count(&self, category: &str) -> usize {
        self.records_for(category).len()
    }
}

/// Audit double that fails closed for one category while recording all others.
struct FailingAudit {
    fail_category: &'static str,
    inner: RecordingAudit,
}

#[async_trait]
impl IdentityAudit for FailingAudit {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        if record.category.as_str() == self.fail_category {
            return Err(IdentityAuditError::Unavailable);
        }
        self.inner.append(record).await
    }
}

/// Deterministic mapping double scripted to fail closed, create, or return seeded evidence.
#[derive(Clone, Copy)]
enum MappingMode {
    Creates,
    FindConflict(MappingRepositoryError),
    CreateConflict(MappingRepositoryError),
}

struct StatefulMapping {
    mode: MappingMode,
    existing_by_principal: Mutex<HashMap<PolicyPrincipalId, ProductUserId>>,
    creations: Mutex<u32>,
}

impl StatefulMapping {
    fn new(mode: MappingMode) -> Self {
        Self {
            mode,
            existing_by_principal: Mutex::new(HashMap::new()),
            creations: Mutex::new(0),
        }
    }

    fn successful_creations(&self) -> u32 {
        *self.creations.lock().expect("creation lock")
    }
}

#[async_trait]
impl MappingRepository for StatefulMapping {
    async fn find_by_policy_principal(
        &self,
        policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError> {
        match &self.mode {
            MappingMode::FindConflict(error) => Err(*error),
            MappingMode::Creates | MappingMode::CreateConflict(_) => Ok(self
                .existing_by_principal
                .lock()
                .expect("existing lock")
                .get(&policy_principal_id)
                .copied()),
        }
    }

    async fn create_or_resolve(
        &self,
        _policy_principal_id: PolicyPrincipalId,
        _mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError> {
        match &self.mode {
            MappingMode::Creates => {
                *self.creations.lock().expect("creation lock") += 1;
                Ok(MappingResolution {
                    product_user_id: ProductUserId::from_bytes([0x61; 16]),
                    outcome: MappingCreateOutcome::Created,
                })
            }
            MappingMode::CreateConflict(error) => Err(*error),
            MappingMode::FindConflict(_) => unreachable!("find already failed closed"),
        }
    }
}

/// Tombstone double: either never blocks, reports a block, or fails closed.
#[derive(Clone, Copy)]
enum ScriptedTombstone {
    NotBlocked,
    Blocked,
    Unavailable,
    Corrupt,
}

#[async_trait]
impl TombstoneRepository for ScriptedTombstone {
    async fn validate_active_key_coverage(&self) -> Result<(), TombstoneRepositoryError> {
        Ok(())
    }

    async fn create(
        &self,
        _external_identity: &ExternalIdentity,
    ) -> Result<TombstoneWriteResult, TombstoneRepositoryError> {
        unreachable!("resolution never writes tombstones")
    }

    async fn lookup(
        &self,
        _external_identity: &ExternalIdentity,
    ) -> Result<TombstoneLookupResult, TombstoneRepositoryError> {
        match self {
            Self::NotBlocked => Ok(TombstoneLookupResult::NotBlocked),
            Self::Blocked => Ok(TombstoneLookupResult::BlockedUntil(
                ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000),
            )),
            Self::Unavailable => Err(TombstoneRepositoryError::Unavailable),
            Self::Corrupt => Err(TombstoneRepositoryError::CorruptStoredState),
        }
    }
}

struct LifecycleHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    identity: PgPool,
    clock: Arc<FixedClock>,
}

impl LifecycleHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE identity_phase11_life LOGIN PASSWORD 'synthetic_phase11_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_phase11_life"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;
        admin.close().await;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_phase11_life");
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

    fn policy_repository(&self) -> Arc<SqlxPolicyRepositoryHandle> {
        Arc::new(SqlxPolicyRepositoryHandle::new(self.identity.clone()))
    }

    async fn provision(
        &self,
        subject: &str,
        lifecycle: PolicyLifecycle,
    ) -> Result<ExternalIdentity> {
        self.provision_with_eligibility(
            subject,
            lifecycle,
            ProductAccessDecision::Allowed,
            RequiredConsentDecision::Satisfied,
        )
        .await
    }

    async fn provision_with_eligibility(
        &self,
        subject: &str,
        lifecycle: PolicyLifecycle,
        product_access: ProductAccessDecision,
        required_consent: RequiredConsentDecision,
    ) -> Result<ExternalIdentity> {
        let identity = external_identity(subject);
        let provisioner = production_policy_provisioner(self.identity.clone(), self.clock.clone())?;
        provisioner
            .provision(ProvisionPolicyPrincipalCommand {
                external_identity: identity.clone(),
                source_version: "synthetic-source-v1".to_owned(),
                lifecycle,
                product_access,
                required_consent,
                adult_eligibility: AdultEligibilityDecision::Unknown,
                adult_evidence: None,
                policy_version: format!("synthetic-policy-{subject}"),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            })
            .await?;
        Ok(identity)
    }

    async fn policy_principal_id(&self, identity: &ExternalIdentity) -> Result<PolicyPrincipalId> {
        let snapshot = self
            .policy_repository()
            .find_by_external_identity(identity)
            .await?
            .expect("provisioned principal");
        Ok(snapshot.policy_principal_id)
    }

    fn resolver(
        &self,
        mapping: Arc<dyn MappingRepository>,
        tombstone: Arc<dyn TombstoneRepository>,
    ) -> (ResolveProductUser, Arc<RecordingAudit>) {
        let recorder = Arc::new(RecordingAudit::default());
        let audit: Arc<dyn IdentityAudit> = recorder.clone();
        let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
            .expect("audit policy");
        let unit_of_work = Arc::new(ComposedIdentityResolutionUnitOfWork::new(
            self.policy_repository(),
            mapping,
            tombstone,
            recorder.clone(),
        ));
        let resolver = ResolveProductUser::new(
            unit_of_work,
            AuthorizeActiveUser::new(audit_policy.clone()),
            audit_policy.clone(),
            MappingConflictAlert::new(audit_policy),
            MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned()).expect("rule"),
        );
        (resolver, recorder)
    }

    fn resolver_with_counters(
        &self,
        mapping: Arc<dyn MappingRepository>,
        tombstone: Arc<dyn TombstoneRepository>,
        counters: Arc<RepositoryCallCounters>,
        panic_downstream: bool,
    ) -> (ResolveProductUser, Arc<RecordingAudit>) {
        let recorder = Arc::new(RecordingAudit::default());
        let counting_audit = Arc::new(CountingIdentityAudit::new(
            recorder.clone(),
            counters.clone(),
        ));
        let audit_policy = IdentityAuditPolicy::new(
            counting_audit.clone(),
            "synthetic_producer",
            "audit-rule-v1",
        )
        .expect("audit policy");
        let mut counting_mapping = CountingMappingRepository::new(mapping, counters.clone());
        let mut counting_tombstone = CountingTombstoneRepository::new(tombstone, counters.clone());
        if panic_downstream {
            counting_mapping = counting_mapping.panic_on_call();
            counting_tombstone = counting_tombstone.panic_on_call();
        }
        let unit_of_work = Arc::new(ComposedIdentityResolutionUnitOfWork::new(
            Arc::new(CountingPolicyRepository::new(
                self.policy_repository(),
                counters,
            )),
            Arc::new(counting_mapping),
            Arc::new(counting_tombstone),
            counting_audit,
        ));
        let resolver = ResolveProductUser::new(
            unit_of_work,
            AuthorizeActiveUser::new(audit_policy.clone()),
            audit_policy.clone(),
            MappingConflictAlert::new(audit_policy),
            MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned()).expect("rule"),
        );
        (resolver, recorder)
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

async fn body_json(response: Response) -> (StatusCode, serde_json::Value) {
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

fn correlation_header() -> RequestCorrelationId {
    RequestCorrelationId::new("4d4d4d4d-4d4d-4d4d-8d4d-4d4d4d4d4d4d".to_owned())
        .expect("valid correlation id")
}

#[tokio::test]
async fn identity_mapping_conflict_denies_with_stable_unavailable_and_redacted_alert() -> Result<()>
{
    let harness = LifecycleHarness::start("identity_conflict_detect").await?;
    let identity = harness
        .provision("conflict-detect", PolicyLifecycle::Active)
        .await?;
    let mapping = Arc::new(StatefulMapping::new(MappingMode::FindConflict(
        MappingRepositoryError::CorruptStoredState,
    )));
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::NotBlocked));

    let error = resolver
        .resolve(&identity, Some(CORRELATION))
        .await
        .expect_err("a persistent mapping conflict must deny");
    assert_eq!(error, ResolveProductUserError::MappingConflict);
    assert_eq!(
        mapping.successful_creations(),
        0,
        "a conflict must never auto-select or create a mapping"
    );

    // Exactly one redacted security alert per attempt; no identity material is recorded.
    let alerts = recorder.records_for("mapping_conflict");
    assert_eq!(alerts.len(), 1, "one conflict attempt emits one alert");
    let alert = &alerts[0];
    assert!(
        alert.product_user_id.is_none(),
        "conflict evidence must not carry a ProductUser identifier"
    );
    assert!(
        alert.details.is_empty(),
        "conflict evidence must not carry competing mapping details"
    );
    assert_eq!(alert.reason.as_str(), "ambiguous_mapping");
    assert_eq!(
        alert.correlation_id,
        Some(CORRELATION),
        "conflict alert must preserve the request correlation identifier"
    );

    // The public envelope is the stable 409 with no protected conflict detail.
    let (status, body) = body_json(resolve_product_user_error_response(
        error,
        &correlation_header(),
    ))
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "account_access_unavailable");
    assert_eq!(body["context"]["retryable"], false);
    assert_eq!(
        body["correlationId"],
        "4d4d4d4d-4d4d-4d4d-8d4d-4d4d4d4d4d4d"
    );
    assert_eq!(
        body.as_object().expect("object").len(),
        4,
        "public conflict envelope exposes no additional fields"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn identity_mapping_conflict_unchanged_retry_stays_unresolved_per_attempt() -> Result<()> {
    let harness = LifecycleHarness::start("identity_conflict_retry").await?;
    let identity = harness
        .provision("conflict-retry", PolicyLifecycle::Active)
        .await?;
    let mapping = Arc::new(StatefulMapping::new(MappingMode::CreateConflict(
        MappingRepositoryError::Conflict,
    )));
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::NotBlocked));

    let first = resolver.resolve(&identity, Some(CORRELATION)).await;
    let second = resolver.resolve(&identity, Some(CORRELATION)).await;
    assert_eq!(
        first.expect_err("first attempt conflicts"),
        ResolveProductUserError::MappingConflict
    );
    assert_eq!(
        second.expect_err("unchanged retry stays unresolved"),
        ResolveProductUserError::MappingConflict,
        "an unchanged automatic retry must not silently repair the conflict"
    );
    assert_eq!(
        mapping.successful_creations(),
        0,
        "retry must not create a new ProductUser or overwrite a mapping"
    );
    assert_eq!(
        recorder.category_count("mapping_conflict"),
        2,
        "each conflicting attempt emits exactly one alert (per-attempt policy)"
    );
    assert_eq!(
        recorder.category_count("mapping_creation"),
        0,
        "no creation is ever audited on the conflict path"
    );
    harness.cleanup().await
}

/// Mapping double that preserves immutable seeded evidence while failing lookup with conflict.
struct ImmutableConflictMapping {
    existing_by_principal: Mutex<HashMap<PolicyPrincipalId, ProductUserId>>,
    find_error: MappingRepositoryError,
    create_calls: Mutex<u32>,
    update_calls: Mutex<u32>,
    delete_calls: Mutex<u32>,
}

impl ImmutableConflictMapping {
    fn new(find_error: MappingRepositoryError) -> Self {
        Self {
            existing_by_principal: Mutex::new(HashMap::new()),
            find_error,
            create_calls: Mutex::new(0),
            update_calls: Mutex::new(0),
            delete_calls: Mutex::new(0),
        }
    }

    fn seed_existing(
        &self,
        policy_principal_id: PolicyPrincipalId,
        product_user_id: ProductUserId,
    ) {
        self.existing_by_principal
            .lock()
            .expect("existing lock")
            .insert(policy_principal_id, product_user_id);
    }

    fn snapshot_state(&self) -> HashMap<PolicyPrincipalId, ProductUserId> {
        self.existing_by_principal
            .lock()
            .expect("existing lock")
            .clone()
    }

    fn create_calls(&self) -> u32 {
        *self.create_calls.lock().expect("create lock")
    }

    fn update_calls(&self) -> u32 {
        *self.update_calls.lock().expect("update lock")
    }

    fn delete_calls(&self) -> u32 {
        *self.delete_calls.lock().expect("delete lock")
    }
}

#[async_trait]
impl MappingRepository for ImmutableConflictMapping {
    async fn find_by_policy_principal(
        &self,
        _policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError> {
        Err(self.find_error)
    }

    async fn create_or_resolve(
        &self,
        _policy_principal_id: PolicyPrincipalId,
        _mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError> {
        *self.create_calls.lock().expect("create lock") += 1;
        Err(MappingRepositoryError::Conflict)
    }
}

#[tokio::test]
async fn identity_mapping_conflict_with_existing_evidence_never_creates() -> Result<()> {
    let harness = LifecycleHarness::start("identity_conflict_existing").await?;
    let identity = harness
        .provision("conflict-existing", PolicyLifecycle::Active)
        .await?;
    let principal_id = harness.policy_principal_id(&identity).await?;
    let existing_user = ProductUserId::from_bytes([0x62; 16]);
    let mapping = Arc::new(ImmutableConflictMapping::new(
        MappingRepositoryError::CorruptStoredState,
    ));
    mapping.seed_existing(principal_id, existing_user);
    let before_state = mapping.snapshot_state();
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::NotBlocked));

    let error = resolver
        .resolve(&identity, Some(CORRELATION))
        .await
        .expect_err("ambiguous stored mapping evidence must conflict");
    assert_eq!(error, ResolveProductUserError::MappingConflict);
    assert_eq!(mapping.snapshot_state(), before_state);
    assert_eq!(mapping.create_calls(), 0);
    assert_eq!(mapping.update_calls(), 0);
    assert_eq!(mapping.delete_calls(), 0);
    assert_eq!(recorder.category_count("mapping_conflict"), 1);
    assert_eq!(recorder.category_count("mapping_creation"), 0);
    let alert = &recorder.records_for("mapping_conflict")[0];
    assert_eq!(alert.correlation_id, Some(CORRELATION));

    let (status, body) = body_json(resolve_product_user_error_response(
        error,
        &correlation_header(),
    ))
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "account_access_unavailable");
    assert_eq!(body["context"]["retryable"], false);

    let retry_error = resolver
        .resolve(&identity, Some(CORRELATION))
        .await
        .expect_err("unchanged retry stays unresolved");
    assert_eq!(retry_error, ResolveProductUserError::MappingConflict);
    assert_eq!(mapping.snapshot_state(), before_state);
    assert_eq!(mapping.create_calls(), 0);
    assert_eq!(recorder.category_count("mapping_conflict"), 2);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_mapping_repository_errors_use_production_classification() {
    use identity_access::application::ports::{
        MappingRepositoryFailure, classify_create_error, classify_find_error,
    };

    assert_eq!(
        classify_find_error(MappingRepositoryError::CorruptStoredState),
        MappingRepositoryFailure::Conflict(MappingConflictKind::AmbiguousMapping)
    );
    assert_eq!(
        classify_find_error(MappingRepositoryError::Unavailable),
        MappingRepositoryFailure::StorageUnavailable
    );
    assert_eq!(
        classify_find_error(MappingRepositoryError::InvalidInput),
        MappingRepositoryFailure::InvalidInternalState
    );
    assert_eq!(
        classify_create_error(MappingRepositoryError::Conflict),
        MappingRepositoryFailure::Conflict(MappingConflictKind::UnresolvableWinner)
    );
}

#[tokio::test]
async fn identity_lifecycle_disabled_and_deleted_are_denied_and_audited() -> Result<()> {
    let recorder = Arc::new(RecordingAudit::default());
    let audit: Arc<dyn IdentityAudit> = recorder.clone();
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("audit policy");
    let authorizer = AuthorizeActiveUser::new(audit_policy);
    let product_user = Some(ProductUserId::from_bytes([0x72; 16]));

    authorizer
        .authorize(PolicyLifecycle::Active, product_user, Some(CORRELATION))
        .await
        .expect("active lifecycle is authorized");
    assert_eq!(
        recorder.category_count("lifecycle_denied"),
        0,
        "authorizing an active account must not emit a denial"
    );

    assert_eq!(
        authorizer
            .authorize(PolicyLifecycle::Disabled, product_user, Some(CORRELATION))
            .await
            .expect_err("disabled is denied"),
        AuthorizeActiveUserError::Disabled
    );
    assert_eq!(
        authorizer
            .authorize(
                PolicyLifecycle::DeletionPending,
                product_user,
                Some(CORRELATION)
            )
            .await
            .expect_err("deletion pending is denied as deleted"),
        AuthorizeActiveUserError::Deleted
    );
    assert_eq!(
        authorizer
            .authorize(PolicyLifecycle::Deleted, product_user, Some(CORRELATION))
            .await
            .expect_err("deleted is denied"),
        AuthorizeActiveUserError::Deleted
    );

    let denials = recorder.records_for("lifecycle_denied");
    assert_eq!(
        denials.len(),
        3,
        "each disabled/deleted denial is audited once"
    );
    let reasons: Vec<&str> = denials
        .iter()
        .map(|record| record.reason.as_str())
        .collect();
    assert_eq!(reasons, ["disabled", "deleted", "deleted"]);

    // The public envelopes never expose lifecycle metadata.
    let (disabled_status, disabled_body) = body_json(authorize_active_user_error_response(
        AuthorizeActiveUserError::Disabled,
        &correlation_header(),
    ))
    .await;
    assert_eq!(disabled_status, StatusCode::FORBIDDEN);
    assert_eq!(disabled_body["code"], "account_disabled");
    assert_eq!(disabled_body.as_object().expect("object").len(), 3);

    let (deleted_status, deleted_body) = body_json(authorize_active_user_error_response(
        AuthorizeActiveUserError::Deleted,
        &correlation_header(),
    ))
    .await;
    assert_eq!(deleted_status, StatusCode::FORBIDDEN);
    assert_eq!(deleted_body["code"], "account_deleted");
    Ok(())
}

#[tokio::test]
async fn identity_lifecycle_audit_failure_fails_closed_without_denial() -> Result<()> {
    let failing = Arc::new(FailingAudit {
        fail_category: "lifecycle_denied",
        inner: RecordingAudit::default(),
    });
    let audit: Arc<dyn IdentityAudit> = failing.clone();
    let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("audit policy");
    let authorizer = AuthorizeActiveUser::new(audit_policy);
    let product_user = Some(ProductUserId::from_bytes([0x73; 16]));

    assert_eq!(
        authorizer
            .authorize(PolicyLifecycle::Disabled, product_user, Some(CORRELATION))
            .await
            .expect_err("audit failure must fail closed"),
        AuthorizeActiveUserError::AuditPersistenceUnavailable
    );
    assert_eq!(
        failing.inner.category_count("lifecycle_denied"),
        0,
        "failed lifecycle denial audit must not be recorded"
    );

    let (status, body) = body_json(authorize_active_user_error_response(
        AuthorizeActiveUserError::AuditPersistenceUnavailable,
        &correlation_header(),
    ))
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["code"], "identity_unavailable");
    Ok(())
}

#[tokio::test]
async fn identity_disabled_and_deleted_principals_deny_through_resolution() -> Result<()> {
    let harness = LifecycleHarness::start("identity_lifecycle_resolution").await?;

    let disabled = harness
        .provision("lifecycle-disabled", PolicyLifecycle::Disabled)
        .await?;
    let mapping = Arc::new(StatefulMapping::new(MappingMode::Creates));
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::NotBlocked));
    assert_eq!(
        resolver
            .resolve(&disabled, Some(CORRELATION))
            .await
            .expect_err("disabled principal denied"),
        ResolveProductUserError::AccountDisabled
    );

    let deleted = harness
        .provision("lifecycle-deleted", PolicyLifecycle::Deleted)
        .await?;
    assert_eq!(
        resolver
            .resolve(&deleted, Some(CORRELATION))
            .await
            .expect_err("deleted principal denied"),
        ResolveProductUserError::AccountDeleted
    );

    assert_eq!(
        mapping.successful_creations(),
        0,
        "a denied lifecycle must never recreate, remap, or resurrect a user"
    );
    assert_eq!(recorder.category_count("lifecycle_denied"), 2);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_deleted_identity_rebinding_is_blocked_and_audited() -> Result<()> {
    let harness = LifecycleHarness::start("identity_rebinding_blocked").await?;
    let identity = harness
        .provision("rebinding-blocked", PolicyLifecycle::Active)
        .await?;
    let mapping = Arc::new(StatefulMapping::new(MappingMode::Creates));
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::Blocked));

    assert_eq!(
        resolver
            .resolve(&identity, Some(CORRELATION))
            .await
            .expect_err("a previously deleted identity cannot rebind"),
        ResolveProductUserError::AccountDeleted
    );
    assert_eq!(
        mapping.successful_creations(),
        0,
        "a blocked identity must never create a new mapping"
    );
    assert_eq!(recorder.category_count("deletion_instruction"), 1);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_mapped_http_errors_match_generated_contract_envelopes() -> Result<()> {
    let correlation = "4d4d4d4d-4d4d-4d4d-8d4d-4d4d4d4d4d4d";
    const DISCLOSURE_FORBIDDEN: &[&str] = &[
        "error",
        "internalError",
        "sql",
        "issuer",
        "subject",
        "token",
        "mapping",
        "mappingConflict",
        "productUserId",
        "lifecycle",
        "policyPrincipalId",
    ];

    struct MappedCase {
        status: StatusCode,
        code: &'static str,
        message_id: &'static str,
        decision_kind: Option<&'static str>,
        retryable: Option<bool>,
        response: Response,
    }

    let cases = vec![
        MappedCase {
            status: StatusCode::CONFLICT,
            code: "account_access_unavailable",
            message_id: "error.account_access_unavailable",
            decision_kind: None,
            retryable: Some(false),
            response: resolve_product_user_error_response(
                ResolveProductUserError::MappingConflict,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::FORBIDDEN,
            code: "identity_not_mappable",
            message_id: "error.identity_not_mappable",
            decision_kind: None,
            retryable: None,
            response: resolve_product_user_error_response(
                ResolveProductUserError::ProductAccessDenied,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::FORBIDDEN,
            code: "consent_required",
            message_id: "error.consent_required",
            decision_kind: None,
            retryable: None,
            response: resolve_product_user_error_response(
                ResolveProductUserError::RequiredConsentUnsatisfied,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::FORBIDDEN,
            code: "account_disabled",
            message_id: "error.account_disabled",
            decision_kind: None,
            retryable: None,
            response: authorize_active_user_error_response(
                AuthorizeActiveUserError::Disabled,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::FORBIDDEN,
            code: "account_deleted",
            message_id: "error.account_deleted",
            decision_kind: None,
            retryable: None,
            response: authorize_active_user_error_response(
                AuthorizeActiveUserError::Deleted,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "eligibility_unavailable",
            message_id: "error.eligibility_unavailable",
            decision_kind: Some("product_access"),
            retryable: None,
            response: resolve_product_user_error_response(
                ResolveProductUserError::EligibilityUnavailable(
                    identity_access::domain::eligibility::EligibilityDecisionKind::ProductAccess,
                ),
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "eligibility_unavailable",
            message_id: "error.eligibility_unavailable",
            decision_kind: Some("required_consent"),
            retryable: None,
            response: resolve_product_user_error_response(
                ResolveProductUserError::EligibilityUnavailable(
                    identity_access::domain::eligibility::EligibilityDecisionKind::RequiredConsent,
                ),
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "identity_unavailable",
            message_id: "error.identity_unavailable",
            decision_kind: None,
            retryable: None,
            response: resolve_product_user_error_response(
                ResolveProductUserError::AuditPersistenceUnavailable,
                &correlation_header(),
            ),
        },
        MappedCase {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "identity_unavailable",
            message_id: "error.identity_unavailable",
            decision_kind: None,
            retryable: None,
            response: authorize_active_user_error_response(
                AuthorizeActiveUserError::AuditPersistenceUnavailable,
                &correlation_header(),
            ),
        },
    ];

    for case in cases {
        let (status, body) = body_json(case.response).await;
        assert_eq!(status, case.status, "{}", case.code);
        assert_eq!(body["code"], case.code, "{}", case.code);
        assert_eq!(body["messageId"], case.message_id, "{}", case.code);
        assert_eq!(body["correlationId"], correlation, "{}", case.code);
        match case.decision_kind {
            Some(kind) => assert_eq!(body["decisionKind"], kind, "{}", case.code),
            None => assert!(
                body.get("decisionKind").is_none(),
                "{} must not carry decisionKind",
                case.code
            ),
        }
        match case.retryable {
            Some(false) => {
                assert_eq!(body["context"]["retryable"], false, "{}", case.code);
                assert_eq!(body.as_object().expect("object").len(), 4, "{}", case.code);
            }
            Some(true) => panic!("mapping conflict must never be retryable"),
            None if case.decision_kind.is_some() => {
                assert_eq!(body.as_object().expect("object").len(), 4, "{}", case.code);
            }
            None => {
                assert_eq!(body.as_object().expect("object").len(), 3, "{}", case.code);
            }
        }
        let object = body.as_object().expect("object");
        for key in DISCLOSURE_FORBIDDEN {
            assert!(
                !object.contains_key(*key),
                "{} must omit internal field `{key}`",
                case.code
            );
        }
    }
    Ok(())
}

/// Lifecycle denial must precede product-access and required-consent results.
///
/// Full cross-product over denied lifecycles × access × consent. This must fail against an
/// access-before-lifecycle implementation that would leak lower-level eligibility results.
#[tokio::test]
async fn identity_lifecycle_precedence_over_access_and_consent_matrix() -> Result<()> {
    let harness = LifecycleHarness::start("identity_lifecycle_precedence").await?;
    let mapping = Arc::new(StatefulMapping::new(MappingMode::Creates));
    let (resolver, recorder) =
        harness.resolver(mapping.clone(), Arc::new(ScriptedTombstone::NotBlocked));

    const LIFECYCLES: [(PolicyLifecycle, ResolveProductUserError, &str, &str); 3] = [
        (
            PolicyLifecycle::Disabled,
            ResolveProductUserError::AccountDisabled,
            "account_disabled",
            "disabled",
        ),
        (
            PolicyLifecycle::DeletionPending,
            ResolveProductUserError::AccountDeleted,
            "account_deleted",
            "deleted",
        ),
        (
            PolicyLifecycle::Deleted,
            ResolveProductUserError::AccountDeleted,
            "account_deleted",
            "deleted",
        ),
    ];
    const ACCESS: [ProductAccessDecision; 4] = [
        ProductAccessDecision::Allowed,
        ProductAccessDecision::Denied,
        ProductAccessDecision::Unknown,
        ProductAccessDecision::Unavailable,
    ];
    const CONSENT: [RequiredConsentDecision; 4] = [
        RequiredConsentDecision::Satisfied,
        RequiredConsentDecision::Unsatisfied,
        RequiredConsentDecision::Unknown,
        RequiredConsentDecision::Unavailable,
    ];

    let mut case = 0usize;
    for (lifecycle, expected_error, expected_code, expected_reason) in LIFECYCLES {
        for access in ACCESS {
            for consent in CONSENT {
                case += 1;
                let subject = format!(
                    "life-prec-{}-{}-{}",
                    lifecycle.as_str(),
                    access.as_str(),
                    consent.as_str()
                );
                let identity = harness
                    .provision_with_eligibility(&subject, lifecycle, access, consent)
                    .await?;
                let before_lifecycle = recorder.category_count("lifecycle_denied");
                let before_access_denied = recorder.category_count("access_denied");
                let before_access_unknown = recorder.category_count("access_unknown");
                let before_consent_denied = recorder.category_count("consent_denied");
                let before_consent_unknown = recorder.category_count("consent_unknown");
                let before_mapping = recorder.category_count("mapping_creation");
                let before_creations = mapping.successful_creations();

                let error = resolver
                    .resolve(&identity, Some(CORRELATION))
                    .await
                    .expect_err("denied lifecycle must fail closed before eligibility");
                assert_eq!(
                    error, expected_error,
                    "case {case}: lifecycle must dominate access={:?} consent={:?}",
                    access, consent
                );

                let (status, body) = body_json(resolve_product_user_error_response(
                    error,
                    &correlation_header(),
                ))
                .await;
                assert_eq!(status, StatusCode::FORBIDDEN, "case {case}");
                assert_eq!(body["code"], expected_code, "case {case}");
                assert_eq!(
                    body["messageId"],
                    format!("error.{expected_code}"),
                    "case {case}"
                );
                assert_eq!(
                    body["correlationId"], "4d4d4d4d-4d4d-4d4d-8d4d-4d4d4d4d4d4d",
                    "case {case}"
                );
                assert_eq!(body.as_object().expect("object").len(), 3, "case {case}");
                for leaked in [
                    "error",
                    "sql",
                    "issuer",
                    "subject",
                    "mapping",
                    "productUser",
                    "lifecycle",
                    "decisionKind",
                ] {
                    assert!(
                        !body.as_object().expect("object").contains_key(leaked),
                        "case {case}: must not leak {leaked}"
                    );
                }

                assert_eq!(
                    recorder.category_count("lifecycle_denied"),
                    before_lifecycle + 1,
                    "case {case}: exactly one lifecycle_denied audit"
                );
                let denial = recorder.records_for("lifecycle_denied").last().cloned();
                let denial = denial.expect("lifecycle denial recorded");
                assert_eq!(denial.reason.as_str(), expected_reason, "case {case}");

                assert_eq!(
                    recorder.category_count("access_denied"),
                    before_access_denied,
                    "case {case}: no access_denied audit"
                );
                assert_eq!(
                    recorder.category_count("access_unknown"),
                    before_access_unknown,
                    "case {case}: no access_unknown audit"
                );
                assert_eq!(
                    recorder.category_count("consent_denied"),
                    before_consent_denied,
                    "case {case}: no consent_denied audit"
                );
                assert_eq!(
                    recorder.category_count("consent_unknown"),
                    before_consent_unknown,
                    "case {case}: no consent_unknown audit"
                );
                assert_eq!(
                    recorder.category_count("mapping_creation"),
                    before_mapping,
                    "case {case}: no mapping_creation audit"
                );
                assert_eq!(
                    mapping.successful_creations(),
                    before_creations,
                    "case {case}: no ProductUser/mapping creation"
                );
            }
        }
    }

    assert_eq!(case, 48, "full 3×4×4 lifecycle precedence matrix");
    harness.cleanup().await
}

#[test]
fn architecture_identity_audit_append_record_is_crate_private() -> Result<()> {
    let repo_root = find_repo_root()?;
    let source = std::fs::read_to_string(
        repo_root.join("backend/crates/identity_access/src/application/audit_policy.rs"),
    )?;
    assert!(
        source.contains("pub(crate) async fn append_record"),
        "append_record must be crate-private so callers cannot bypass typed audit builders"
    );
    assert!(
        !source.contains("pub async fn append_record"),
        "append_record must not remain a public API surface"
    );
    Ok(())
}

#[test]
fn architecture_identity_resolution_uses_owned_sqlx_transaction() -> Result<()> {
    let repo_root = find_repo_root()?;
    let source = std::fs::read_to_string(repo_root.join(
        "backend/crates/identity_access/src/infrastructure/repositories/identity_resolution_unit_of_work.rs",
    ))?;
    assert!(
        source.contains("Transaction<'static, Postgres>"),
        "production identity resolution must own sqlx::Transaction<'static, Postgres>"
    );
    assert!(
        source.contains("begin_with(\"BEGIN ISOLATION LEVEL READ COMMITTED\")"),
        "production identity resolution must begin an owned READ COMMITTED transaction"
    );
    assert!(
        !source.contains("PoolConnection<Postgres>"),
        "production identity resolution must not store PoolConnection<Postgres> for the open tx"
    );
    assert!(
        !source.contains("sqlx::query(\"BEGIN ISOLATION LEVEL READ COMMITTED\")"),
        "manual BEGIN against a pooled connection is forbidden for identity resolution"
    );
    assert!(
        !source.contains("impl Drop for SqlxIdentityResolutionTransaction"),
        "custom Drop that only returns a pooled connection is forbidden; rely on sqlx::Transaction Drop"
    );
    Ok(())
}

/// Downstream fault configurations that must never be reached after a policy-gate denial.
fn downstream_fault_mappings() -> Vec<(&'static str, MappingMode)> {
    vec![
        (
            "mapping_find_conflict",
            MappingMode::FindConflict(MappingRepositoryError::CorruptStoredState),
        ),
        (
            "mapping_find_unavailable",
            MappingMode::FindConflict(MappingRepositoryError::Unavailable),
        ),
        (
            "mapping_create_conflict",
            MappingMode::CreateConflict(MappingRepositoryError::Conflict),
        ),
    ]
}

fn downstream_fault_tombstones() -> Vec<(&'static str, ScriptedTombstone)> {
    vec![
        ("tombstone_unavailable", ScriptedTombstone::Unavailable),
        ("tombstone_corrupt", ScriptedTombstone::Corrupt),
    ]
}

#[tokio::test]
async fn identity_lifecycle_short_circuits_before_tombstone_and_mapping() -> Result<()> {
    let harness = LifecycleHarness::start("identity_lifecycle_short_circuit").await?;

    const LIFECYCLES: [(PolicyLifecycle, ResolveProductUserError, &str); 3] = [
        (
            PolicyLifecycle::Disabled,
            ResolveProductUserError::AccountDisabled,
            "disabled",
        ),
        (
            PolicyLifecycle::DeletionPending,
            ResolveProductUserError::AccountDeleted,
            "deleted",
        ),
        (
            PolicyLifecycle::Deleted,
            ResolveProductUserError::AccountDeleted,
            "deleted",
        ),
    ];

    let mut case = 0usize;
    for (lifecycle, expected_error, expected_reason) in LIFECYCLES {
        for (tombstone_label, tombstone) in downstream_fault_tombstones() {
            for (mapping_label, mapping_mode) in downstream_fault_mappings() {
                case += 1;
                let subject = format!(
                    "life-sc-{}-{}-{}",
                    lifecycle.as_str(),
                    tombstone_label,
                    mapping_label
                );
                let identity = harness.provision(&subject, lifecycle).await?;
                let counters = RepositoryCallCounters::new();
                let mapping = Arc::new(StatefulMapping::new(mapping_mode));
                let (resolver, recorder) = harness.resolver_with_counters(
                    mapping.clone(),
                    Arc::new(tombstone),
                    counters.clone(),
                    true,
                );

                let error = resolver
                    .resolve(&identity, Some(CORRELATION))
                    .await
                    .expect_err("lifecycle denial must short-circuit");
                assert_eq!(error, expected_error, "case {case}");

                let (_, tombstone_calls, mapping_find, mapping_create, _) = counters.counts();
                assert_eq!(tombstone_calls, 0, "case {case}: no tombstone call");
                assert_eq!(mapping_find, 0, "case {case}: no mapping find");
                assert_eq!(mapping_create, 0, "case {case}: no mapping create");
                assert_eq!(mapping.successful_creations(), 0, "case {case}");
                assert_eq!(
                    recorder.category_count("lifecycle_denied"),
                    1,
                    "case {case}: one lifecycle_denied audit"
                );
                assert_eq!(
                    recorder.records_for("lifecycle_denied")[0].reason.as_str(),
                    expected_reason,
                    "case {case}"
                );
                assert_eq!(
                    recorder.category_count("mapping_conflict"),
                    0,
                    "case {case}"
                );
                assert_eq!(
                    recorder.category_count("deletion_instruction"),
                    0,
                    "case {case}"
                );
                // Fresh recorder each case via resolver_with_counters; reset expectation
                // by using a dedicated harness recorder count of exactly one denial.
            }
        }
    }

    assert_eq!(case, 18, "3 lifecycles × 2 tombstones × 3 mappings");
    harness.cleanup().await
}

#[tokio::test]
async fn identity_product_access_short_circuits_before_tombstone_and_mapping() -> Result<()> {
    let harness = LifecycleHarness::start("identity_access_short_circuit").await?;

    const CASES: [(ProductAccessDecision, ResolveProductUserError, &str); 3] = [
        (
            ProductAccessDecision::Denied,
            ResolveProductUserError::ProductAccessDenied,
            "access_denied",
        ),
        (
            ProductAccessDecision::Unknown,
            ResolveProductUserError::EligibilityUnavailable(
                identity_access::domain::eligibility::EligibilityDecisionKind::ProductAccess,
            ),
            "access_unknown",
        ),
        (
            ProductAccessDecision::Unavailable,
            ResolveProductUserError::EligibilityUnavailable(
                identity_access::domain::eligibility::EligibilityDecisionKind::ProductAccess,
            ),
            "access_unknown",
        ),
    ];

    for (access, expected_error, audit_category) in CASES {
        let subject = format!("access-sc-{}", access.as_str());
        let identity = harness
            .provision_with_eligibility(
                &subject,
                PolicyLifecycle::Active,
                access,
                RequiredConsentDecision::Satisfied,
            )
            .await?;
        let counters = RepositoryCallCounters::new();
        let (resolver, recorder) = harness.resolver_with_counters(
            Arc::new(StatefulMapping::new(MappingMode::FindConflict(
                MappingRepositoryError::CorruptStoredState,
            ))),
            Arc::new(ScriptedTombstone::Unavailable),
            counters.clone(),
            true,
        );

        let error = resolver
            .resolve(&identity, Some(CORRELATION))
            .await
            .expect_err("product-access denial must short-circuit");
        assert_eq!(error, expected_error);
        let (_, tombstone_calls, mapping_find, mapping_create, _) = counters.counts();
        assert_eq!(tombstone_calls, 0);
        assert_eq!(mapping_find, 0);
        assert_eq!(mapping_create, 0);
        assert_eq!(recorder.category_count(audit_category), 1);
        assert_eq!(recorder.category_count("mapping_conflict"), 0);
        assert_eq!(recorder.category_count("deletion_instruction"), 0);
    }

    harness.cleanup().await
}

#[tokio::test]
async fn identity_consent_short_circuits_before_tombstone_and_mapping() -> Result<()> {
    let harness = LifecycleHarness::start("identity_consent_short_circuit").await?;

    const CASES: [(RequiredConsentDecision, ResolveProductUserError, &str); 3] = [
        (
            RequiredConsentDecision::Unsatisfied,
            ResolveProductUserError::RequiredConsentUnsatisfied,
            "consent_denied",
        ),
        (
            RequiredConsentDecision::Unknown,
            ResolveProductUserError::EligibilityUnavailable(
                identity_access::domain::eligibility::EligibilityDecisionKind::RequiredConsent,
            ),
            "consent_unknown",
        ),
        (
            RequiredConsentDecision::Unavailable,
            ResolveProductUserError::EligibilityUnavailable(
                identity_access::domain::eligibility::EligibilityDecisionKind::RequiredConsent,
            ),
            "consent_unknown",
        ),
    ];

    for (consent, expected_error, audit_category) in CASES {
        let subject = format!("consent-sc-{}", consent.as_str());
        let identity = harness
            .provision_with_eligibility(
                &subject,
                PolicyLifecycle::Active,
                ProductAccessDecision::Allowed,
                consent,
            )
            .await?;
        let counters = RepositoryCallCounters::new();
        let (resolver, recorder) = harness.resolver_with_counters(
            Arc::new(StatefulMapping::new(MappingMode::FindConflict(
                MappingRepositoryError::Unavailable,
            ))),
            Arc::new(ScriptedTombstone::Corrupt),
            counters.clone(),
            true,
        );

        let error = resolver
            .resolve(&identity, Some(CORRELATION))
            .await
            .expect_err("consent denial must short-circuit");
        assert_eq!(error, expected_error);
        let (_, tombstone_calls, mapping_find, mapping_create, _) = counters.counts();
        assert_eq!(tombstone_calls, 0);
        assert_eq!(mapping_find, 0);
        assert_eq!(mapping_create, 0);
        assert_eq!(recorder.category_count(audit_category), 1);
        assert_eq!(recorder.category_count("mapping_conflict"), 0);
    }

    harness.cleanup().await
}

#[tokio::test]
async fn identity_allowed_path_orders_policy_then_tombstone_then_mapping() -> Result<()> {
    let harness = LifecycleHarness::start("identity_order_trace").await?;
    let identity = harness
        .provision("order-trace", PolicyLifecycle::Active)
        .await?;
    let counters = RepositoryCallCounters::new();
    let (resolver, recorder) = harness.resolver_with_counters(
        Arc::new(StatefulMapping::new(MappingMode::Creates)),
        Arc::new(ScriptedTombstone::NotBlocked),
        counters.clone(),
        false,
    );

    let resolved = resolver
        .resolve(&identity, Some(CORRELATION))
        .await
        .expect("active allowed satisfied must resolve");
    assert_eq!(
        resolved.product_user().id(),
        ProductUserId::from_bytes([0x61; 16])
    );

    // Repository call order after policy lock. Reaching tombstone_checked proves the
    // application policy gate allowed (lifecycle/access/consent) before any downstream call.
    assert_eq!(
        counters.trace(),
        [
            "policy_locked",
            "tombstone_checked",
            "mapping_loaded",
            "mapping_created"
        ]
    );
    assert_eq!(recorder.category_count("mapping_creation"), 1);
    assert_eq!(recorder.category_count("lifecycle_denied"), 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_tombstone_block_orders_before_mapping_and_skips_mapping() -> Result<()> {
    let harness = LifecycleHarness::start("identity_tombstone_order").await?;
    let identity = harness
        .provision("tombstone-order", PolicyLifecycle::Active)
        .await?;
    let counters = RepositoryCallCounters::new();
    let mapping = Arc::new(StatefulMapping::new(MappingMode::FindConflict(
        MappingRepositoryError::CorruptStoredState,
    )));
    let (resolver, recorder) = harness.resolver_with_counters(
        mapping.clone(),
        Arc::new(ScriptedTombstone::Blocked),
        counters.clone(),
        false,
    );

    let error = resolver
        .resolve(&identity, Some(CORRELATION))
        .await
        .expect_err("blocked tombstone must deny");
    assert_eq!(error, ResolveProductUserError::AccountDeleted);
    assert_eq!(counters.trace(), ["policy_locked", "tombstone_checked"]);
    let (_, tombstone_calls, mapping_find, mapping_create, _) = counters.counts();
    assert_eq!(tombstone_calls, 1);
    assert_eq!(mapping_find, 0);
    assert_eq!(mapping_create, 0);
    assert_eq!(recorder.category_count("deletion_instruction"), 1);
    assert_eq!(recorder.category_count("mapping_conflict"), 0);
    harness.cleanup().await
}
