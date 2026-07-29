//! Phase 11 first-access identity resolution acceptance (AC-US1-001, AC-US1-002, RISK-002).
//!
//! Exercises the real `ResolveProductUser` use case over the accepted Phase 10 SQLx
//! repositories and PostgreSQL test infrastructure. Proves the "one hundred" acceptance
//! semantics: one hundred concurrent first requests for one external identity create
//! exactly one `ProductUser` and one mapping, and one hundred repeated requests resolve
//! the same `ProductUserId`. Product user identifiers are always generated internally as
//! UUID v4 values keyed by the opaque policy principal, never derived from external
//! issuer or subject material (RISK-002).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::database::SchemaScopedPoolSet;
use api_runtime::config::settings::RuntimeSettings;
use identity_access::application::ports::{
    AdultEligibilityDecision, ExternalIdentity, IdentityAudit, IdentityAuditCorrelationId,
    IdentityResolutionExecutionContext, IdentityResolutionUnitOfWork, MappingRuleVersion,
    PolicyLifecycle, ProductAccessDecision, ProvisionPolicyPrincipalCommand,
    RequiredConsentDecision, TombstoneRepository,
};
use identity_access::application::{
    AuthorizeActiveUser, IdentityAuditPolicy, MappingConflictAlert, ResolveProductUser,
    ResolveProductUserError,
};
use identity_access::domain::eligibility::ExperimentEligibility;
use identity_access::phase10_test_support::{
    ActiveDeletedIdentityKey, DELETED_IDENTITY_DIGEST_ENCODING_VERSION, DeletedIdentityDigest,
    DeletedIdentityKeyRing, DigestKeyMaterial, DigestKeyPurpose, ForcedAuditBuildFailure,
    IdentityResolutionTestHooks, PolicyProvisioningTestHooks, SqlxIdentityAuditRepository,
    SqlxIdentityResolutionUnitOfWork, SqlxTombstoneRepository,
};
use lewo_tests::identity_phase11::{
    production_policy_provisioner, production_policy_provisioner_with_hooks,
};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;
use test_support::{FixedClock, IsolatedDatabase, PostgresTestEnv, runtime_settings_fixture};
use tokio::sync::Notify;
use url::Url;

const NOW_MICROS: i64 = 1_800_000_000_000_000;
const HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x2a; 16]);
const ISSUER_A: &str = "https://securetoken.google.com/lewo-phase11-a";
const ISSUER_B: &str = "https://securetoken.google.com/lewo-phase11-b";
const ISSUER_SHARED: &str = "https://securetoken.google.com/lewo-phase11";

/// Real wired identity-resolution stack over an isolated PostgreSQL database.
struct ResolutionHarness {
    _environment: PostgresTestEnv,
    database: IsolatedDatabase,
    admin: PgPool,
    identity: PgPool,
    clock: Arc<FixedClock>,
}

impl ResolutionHarness {
    async fn start(prefix: &str) -> Result<Self> {
        let environment = PostgresTestEnv::start().await?;
        let database = environment.create_isolated_database(prefix).await?;
        run_reviewed_migrations(&MigrationConnection::new(database.database_url())).await?;
        let admin = database.connect_pool().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            "CREATE ROLE identity_phase11 LOGIN PASSWORD 'synthetic_phase11_password'
                IN ROLE lewo_identity_access;
             GRANT CONNECT ON DATABASE CURRENT_DATABASE_PLACEHOLDER TO identity_phase11"
                .replace(
                    "CURRENT_DATABASE_PLACEHOLDER",
                    &format!("\"{}\"", database.name()),
                ),
        ))
        .execute(&admin)
        .await?;

        let mut identity_url = Url::parse(&database.database_url())?;
        let _ = identity_url.set_username("identity_phase11");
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
            admin,
            identity,
            clock: Arc::new(FixedClock::from_unix_micros(NOW_MICROS)),
        })
    }

    async fn resolver(&self) -> Result<ResolveProductUser> {
        self.resolver_with_hooks(None).await
    }

    async fn resolver_with_hooks(
        &self,
        test_hooks: Option<IdentityResolutionTestHooks>,
    ) -> Result<ResolveProductUser> {
        Ok(self.resolver_stack(test_hooks).await?.0)
    }

    async fn resolver_stack(
        &self,
        test_hooks: Option<IdentityResolutionTestHooks>,
    ) -> Result<(
        ResolveProductUser,
        IdentityAuditPolicy,
        Arc<SqlxIdentityResolutionUnitOfWork>,
    )> {
        let mut secret = vec![0x33_u8; 32];
        secret[0] = 0x7e;
        let digest = DeletedIdentityDigest::new(
            DeletedIdentityKeyRing::new(
                ActiveDeletedIdentityKey::new(DigestKeyMaterial::new(
                    DigestKeyPurpose::deleted_identity(),
                    DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
                    secret,
                )?)?,
                Vec::new(),
            )?,
            self.clock.clone(),
        );
        let tombstone = Arc::new(SqlxTombstoneRepository::new(
            self.identity.clone(),
            digest,
            HORIZON,
        )?);
        tombstone.validate_active_key_coverage().await?;

        let mut unit_of_work = SqlxIdentityResolutionUnitOfWork::new(
            self.identity.clone(),
            self.clock.clone(),
            tombstone.digest(),
            tombstone.coverage_validated_handle(),
        );
        if let Some(hooks) = test_hooks {
            unit_of_work = unit_of_work.with_test_hooks(hooks);
        }
        let unit_of_work = Arc::new(unit_of_work);

        let audit: Arc<dyn IdentityAudit> = Arc::new(SqlxIdentityAuditRepository::new(
            self.identity.clone(),
            self.clock.clone(),
        ));
        let audit_policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
            .expect("audit policy");
        let resolver = ResolveProductUser::new(
            unit_of_work.clone(),
            AuthorizeActiveUser::new(audit_policy.clone()),
            audit_policy.clone(),
            MappingConflictAlert::new(audit_policy.clone()),
            MappingRuleVersion::new("synthetic-mapping-rule-v1".to_owned()).expect("rule"),
        );
        Ok((resolver, audit_policy, unit_of_work))
    }

    /// Separate admin session used only for lock probes / policy updates.
    fn separate_admin_pool(&self) -> &PgPool {
        &self.admin
    }

    async fn remove_mapping_creation_audit_failure_trigger(&self) -> Result<()> {
        sqlx::raw_sql(
            "DROP TRIGGER IF EXISTS reject_mapping_creation_audit
                 ON identity_access.identity_audit_records;
             DROP FUNCTION IF EXISTS identity_access.reject_mapping_creation_audit();",
        )
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    async fn provision_active_allowed(&self, identity: &ExternalIdentity) -> Result<()> {
        self.provision_policy(
            identity,
            PolicyLifecycle::Active,
            ProductAccessDecision::Allowed,
            RequiredConsentDecision::Satisfied,
        )
        .await
    }

    async fn provision_policy(
        &self,
        identity: &ExternalIdentity,
        lifecycle: PolicyLifecycle,
        product_access: ProductAccessDecision,
        required_consent: RequiredConsentDecision,
    ) -> Result<()> {
        let provisioner = production_policy_provisioner(self.identity.clone(), self.clock.clone())?;
        let command = ProvisionPolicyPrincipalCommand {
            external_identity: identity.clone(),
            source_version: "synthetic-source-v1".to_owned(),
            lifecycle,
            product_access,
            required_consent,
            adult_eligibility: AdultEligibilityDecision::Unknown,
            adult_evidence: None,
            policy_version: "synthetic-policy-v1".to_owned(),
            decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 1_000_000),
            valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
        };
        provisioner.provision(command).await?;
        Ok(())
    }

    async fn tombstone_repository(&self) -> Result<Arc<SqlxTombstoneRepository>> {
        let mut secret = vec![0x33_u8; 32];
        secret[0] = 0x7e;
        let digest = DeletedIdentityDigest::new(
            DeletedIdentityKeyRing::new(
                ActiveDeletedIdentityKey::new(DigestKeyMaterial::new(
                    DigestKeyPurpose::deleted_identity(),
                    DELETED_IDENTITY_DIGEST_ENCODING_VERSION,
                    secret,
                )?)?,
                Vec::new(),
            )?,
            self.clock.clone(),
        );
        let tombstone = Arc::new(SqlxTombstoneRepository::new(
            self.identity.clone(),
            digest,
            HORIZON,
        )?);
        tombstone.validate_active_key_coverage().await?;
        Ok(tombstone)
    }

    async fn count(&self, table: &str) -> Result<i64> {
        let statement = format!("SELECT COUNT(*)::bigint FROM identity_access.{table}");
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(statement))
            .fetch_one(&self.admin)
            .await?)
    }

    async fn audit_count(&self, category: &str) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
               FROM identity_access.identity_audit_records
              WHERE category = $1",
        )
        .bind(category)
        .fetch_one(&self.admin)
        .await?)
    }

    async fn mapping_policy_principal_id(&self, subject: &str, issuer: &str) -> Result<String> {
        Ok(sqlx::query_scalar(
            "SELECT m.policy_principal_id::text
               FROM identity_access.external_identity_mappings m
               JOIN identity_access.policy_principals p
                 ON p.policy_principal_id = m.policy_principal_id
              WHERE p.issuer = $1 AND p.subject = $2",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_one(&self.admin)
        .await?)
    }

    async fn install_mapping_creation_audit_failure_trigger(&self) -> Result<()> {
        sqlx::raw_sql(
            "CREATE FUNCTION identity_access.reject_mapping_creation_audit()
             RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
               IF NEW.category = 'mapping_creation' THEN
                 RAISE EXCEPTION 'synthetic mapping creation audit failure';
               END IF;
               RETURN NEW;
             END $$;
             CREATE TRIGGER reject_mapping_creation_audit
             BEFORE INSERT ON identity_access.identity_audit_records
             FOR EACH ROW EXECUTE FUNCTION identity_access.reject_mapping_creation_audit();",
        )
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    async fn cleanup(self) -> Result<()> {
        self.identity.close().await;
        self.admin.close().await;
        self.database.cleanup().await
    }
}

fn synthetic_identity(issuer: &str, subject: &str) -> ExternalIdentity {
    ExternalIdentity::synthetic_for_tests(issuer.to_owned(), subject.to_owned())
        .expect("bounded synthetic identity")
}

fn assert_uuid_v4(id: ProductUserId) {
    let bytes = id.as_bytes();
    assert_eq!(
        bytes[6] >> 4,
        0x4,
        "product user identifier must be UUID version 4"
    );
    assert_eq!(
        bytes[8] >> 6,
        0x2,
        "product user identifier must use RFC 4122 variant bits"
    );
}

#[tokio::test]
async fn identity_first_access_hundred_concurrent_requests_create_one_user_and_one_mapping()
-> Result<()> {
    let harness = ResolutionHarness::start("identity_first_access_concurrent").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-first-access-concurrent");
    harness.provision_active_allowed(&external_identity).await?;
    let resolver = harness.resolver().await?;

    let mut tasks = Vec::with_capacity(100);
    for _ in 0..100 {
        let resolver = resolver.clone();
        let identity = external_identity.clone();
        tasks.push(tokio::spawn(async move {
            resolver.resolve(&identity, Some(CORRELATION)).await
        }));
    }

    let mut resolved_ids = BTreeSet::new();
    for task in tasks {
        let resolved = task
            .await?
            .expect("allowed active identity resolves to a product user");
        assert_eq!(
            resolved.experiment_eligibility(),
            ExperimentEligibility::GuidedWithoutAssignment,
            "unknown adult eligibility must never yield an experiment assignment"
        );
        assert_uuid_v4(resolved.product_user().id());
        resolved_ids.insert(resolved.product_user().id());
    }

    assert_eq!(
        resolved_ids.len(),
        1,
        "one hundred concurrent first requests must converge on a single ProductUser"
    );
    assert_eq!(harness.count("product_users").await?, 1);
    assert_eq!(harness.count("external_identity_mappings").await?, 1);
    assert_eq!(
        harness.audit_count("mapping_creation").await?,
        1,
        "exactly one atomic first-access creation is audited across the race"
    );
    for silent in ["mapping_conflict", "access_denied", "lifecycle_denied"] {
        assert_eq!(
            harness.audit_count(silent).await?,
            0,
            "a clean first access must not emit {silent} evidence"
        );
    }
    harness.cleanup().await
}

#[tokio::test]
async fn identity_repeated_hundred_requests_resolve_the_same_product_user() -> Result<()> {
    let harness = ResolutionHarness::start("identity_first_access_repeated").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-first-access-repeated");
    harness.provision_active_allowed(&external_identity).await?;
    let resolver = harness.resolver().await?;

    let first = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect("first access resolves")
        .product_user()
        .id();
    assert_uuid_v4(first);

    for attempt in 0..100 {
        let resolved = resolver
            .resolve(&external_identity, Some(CORRELATION))
            .await
            .expect("repeated resolution stays available");
        assert_eq!(
            resolved.product_user().id(),
            first,
            "repeated request {attempt} must resolve the same ProductUserId"
        );
    }

    assert_eq!(harness.count("product_users").await?, 1);
    assert_eq!(harness.count("external_identity_mappings").await?, 1);
    assert_eq!(
        harness.audit_count("mapping_creation").await?,
        1,
        "a stable existing-mapping lookup must not re-audit creation"
    );
    harness.cleanup().await
}

#[tokio::test]
async fn identity_product_user_ids_are_not_derived_from_external_identity() -> Result<()> {
    let harness = ResolutionHarness::start("identity_risk_002").await?;
    let resolver = harness.resolver().await?;
    let shared_subject = "synthetic-shared-subject";

    let issuer_a = synthetic_identity(ISSUER_A, shared_subject);
    let issuer_b = synthetic_identity(ISSUER_B, shared_subject);
    harness.provision_active_allowed(&issuer_a).await?;
    harness.provision_active_allowed(&issuer_b).await?;

    let from_a = resolver
        .resolve(&issuer_a, Some(CORRELATION))
        .await
        .expect("issuer A resolves")
        .product_user()
        .id();
    let from_b = resolver
        .resolve(&issuer_b, Some(CORRELATION))
        .await
        .expect("issuer B resolves")
        .product_user()
        .id();
    assert_uuid_v4(from_a);
    assert_uuid_v4(from_b);
    assert_ne!(
        from_a, from_b,
        "different issuers with the same subject must not share a ProductUserId"
    );

    let subject_one = synthetic_identity(ISSUER_SHARED, "synthetic-subject-one");
    let subject_two = synthetic_identity(ISSUER_SHARED, "synthetic-subject-two");
    harness.provision_active_allowed(&subject_one).await?;
    harness.provision_active_allowed(&subject_two).await?;

    let user_one = resolver
        .resolve(&subject_one, Some(CORRELATION))
        .await
        .expect("subject one resolves")
        .product_user()
        .id();
    let user_two = resolver
        .resolve(&subject_two, Some(CORRELATION))
        .await
        .expect("subject two resolves")
        .product_user()
        .id();
    assert_ne!(
        user_one, user_two,
        "different subjects under the same issuer must not share a ProductUserId"
    );

    let principal_id = harness
        .mapping_policy_principal_id(shared_subject, ISSUER_A)
        .await?;
    assert!(
        !principal_id.is_empty(),
        "mapping must be keyed by the opaque policy principal identifier"
    );
    assert_ne!(
        principal_id, shared_subject,
        "mapping must not store the raw external subject as its principal key"
    );
    assert!(
        principal_id.contains('-'),
        "policy principal identifier must be an opaque UUID, not subject material"
    );

    assert_eq!(harness.count("product_users").await?, 4);
    assert_eq!(harness.count("external_identity_mappings").await?, 4);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_policy_change_race_resolution_locks_first() -> Result<()> {
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    let harness = ResolutionHarness::start("identity_policy_race_resolution_first").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-policy-race-a");
    harness.provision_active_allowed(&external_identity).await?;

    let hold_before = Arc::new(Notify::new());
    let lock_acquired = Arc::new(Notify::new());
    let release_lock = Arc::new(Notify::new());
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: hold_before.clone(),
        policy_lock_acquired: lock_acquired.clone(),
        release_policy_lock: release_lock.clone(),
        forced_mapping_load_conflict: Arc::new(Mutex::new(None)),
        forced_mapping_load_conflict_consumed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;
    hold_before.notify_one();

    let identity_for_resolve = external_identity.clone();
    let resolve_task = tokio::spawn(async move {
        resolver
            .resolve(&identity_for_resolve, Some(CORRELATION))
            .await
    });

    // 1–2. Resolution started and acquired the policy row lock.
    lock_acquired.notified().await;

    let provisioning_hooks = PolicyProvisioningTestHooks::default();
    let identity_for_policy = external_identity.clone();
    let policy_pool = harness.identity.clone();
    let clock = harness.clock.clone();
    let provisioning_hooks_for_task = provisioning_hooks.clone();
    let policy_task = tokio::spawn(async move {
        production_policy_provisioner_with_hooks(
            policy_pool,
            clock,
            Some(provisioning_hooks_for_task),
        )
        .expect("provisioner")
        .provision(ProvisionPolicyPrincipalCommand {
            external_identity: identity_for_policy,
            source_version: "synthetic-source-v1".to_owned(),
            lifecycle: PolicyLifecycle::Active,
            product_access: ProductAccessDecision::Denied,
            required_consent: RequiredConsentDecision::Satisfied,
            adult_eligibility: AdultEligibilityDecision::Unknown,
            adult_evidence: None,
            policy_version: "synthetic-policy-v2-denied".to_owned(),
            decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 500_000),
            valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
        })
        .await
    });

    // 3–4. Provisioning started and reached the conflicting row-lock attempt.
    provisioning_hooks.transaction_started.notified().await;
    provisioning_hooks
        .reached_policy_lock_attempt
        .notified()
        .await;
    // 5. It must not have acquired the lock while resolution still holds it.
    assert!(
        !provisioning_hooks.policy_lock_held.load(Ordering::SeqCst),
        "provisioning must remain blocked on the conflicting FOR UPDATE attempt"
    );

    // Wait for acquisition before releasing so a fast post-release notify cannot be missed.
    let wait_provisioning_acquired = {
        let notify = provisioning_hooks.policy_lock_acquired.clone();
        tokio::spawn(async move {
            notify.notified().await;
        })
    };

    // 6. Release resolution so provisioning can proceed.
    release_lock.notify_one();
    resolve_task.await??;

    // 7. Provisioning acquires the lock and completes.
    wait_provisioning_acquired.await?;
    assert!(
        provisioning_hooks.policy_lock_held.load(Ordering::SeqCst),
        "provisioning must acquire the policy row lock after resolution releases it"
    );
    policy_task.await??;

    // 8. Exact final database state.
    assert_eq!(harness.count("product_users").await?, 1);
    assert_eq!(harness.count("external_identity_mappings").await?, 1);
    let denied_states: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM identity_access.account_policy_states
          WHERE product_access = 'denied'",
    )
    .fetch_one(&harness.admin)
    .await?;
    assert_eq!(denied_states, 1);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_policy_change_race_policy_update_commits_first() -> Result<()> {
    use std::sync::Mutex;

    let harness = ResolutionHarness::start("identity_policy_race_policy_first").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-policy-race-b");
    harness.provision_active_allowed(&external_identity).await?;

    let hold_before = Arc::new(Notify::new());
    let release_lock = Arc::new(Notify::new());
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: hold_before.clone(),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: release_lock.clone(),
        forced_mapping_load_conflict: Arc::new(Mutex::new(None)),
        forced_mapping_load_conflict_consumed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;

    production_policy_provisioner(harness.identity.clone(), harness.clock.clone())?
        .provision(ProvisionPolicyPrincipalCommand {
            external_identity: external_identity.clone(),
            source_version: "synthetic-source-v1".to_owned(),
            lifecycle: PolicyLifecycle::Active,
            product_access: ProductAccessDecision::Denied,
            required_consent: RequiredConsentDecision::Satisfied,
            adult_eligibility: AdultEligibilityDecision::Unknown,
            adult_evidence: None,
            policy_version: "synthetic-policy-v2-denied".to_owned(),
            decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 500_000),
            valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
        })
        .await?;

    hold_before.notify_one();
    release_lock.notify_one();
    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("denied policy must fail closed through resolution");
    assert_eq!(error, ResolveProductUserError::ProductAccessDenied);
    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    assert_eq!(harness.audit_count("access_denied").await?, 1);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_mapping_audit_failure_rolls_back_creation() -> Result<()> {
    let harness = ResolutionHarness::start("identity_mapping_audit_failure").await?;
    harness
        .install_mapping_creation_audit_failure_trigger()
        .await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-mapping-audit-failure");
    harness.provision_active_allowed(&external_identity).await?;
    let resolver = harness.resolver().await?;

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("mapping creation audit failure must fail closed");
    assert_eq!(error, ResolveProductUserError::AuditPersistenceUnavailable,);
    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    assert_eq!(harness.audit_count("mapping_creation").await?, 0);

    harness
        .remove_mapping_creation_audit_failure_trigger()
        .await?;
    let resolved = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect("retry after restored audit dependency succeeds");
    assert_uuid_v4(resolved.product_user().id());
    assert_eq!(harness.count("product_users").await?, 1);
    assert_eq!(harness.count("external_identity_mappings").await?, 1);
    assert_eq!(harness.audit_count("mapping_creation").await?, 1);

    let replay = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect("existing mapping resolves idempotently");
    assert_eq!(replay.product_user().id(), resolved.product_user().id());
    assert_eq!(harness.audit_count("mapping_creation").await?, 1);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_mapping_conflict_uses_mapping_conflict_alert() -> Result<()> {
    // Fault-seam proof only: forced_mapping_load_conflict injects a conflict classification
    // into the SQLx unit of work. This validates transactional conflict handling, the
    // application-owned MappingConflictAlert builder, correlation propagation, and
    // rollback/commit behaviour. It does not claim PostgreSQL stored an impossible
    // ambiguous multi-row mapping state.
    use identity_access::domain::mapping_conflict::MappingConflictKind;
    use std::sync::Mutex;

    let harness = ResolutionHarness::start("identity_sqlx_mapping_conflict").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-conflict");
    harness.provision_active_allowed(&external_identity).await?;

    let consumed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: Arc::new(Notify::new()),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: Arc::new(Notify::new()),
        forced_mapping_load_conflict: Arc::new(Mutex::new(Some(
            MappingConflictKind::AmbiguousMapping,
        ))),
        forced_mapping_load_conflict_consumed: consumed.clone(),
    };
    hooks.hold_before_policy_lock.notify_one();
    hooks.release_policy_lock.notify_one();
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;

    let before_users = harness.count("product_users").await?;
    let before_mappings = harness.count("external_identity_mappings").await?;
    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("injected SQLx conflict path must deny");
    assert_eq!(error, ResolveProductUserError::MappingConflict);
    assert!(
        consumed.load(std::sync::atomic::Ordering::SeqCst),
        "active+allowed+satisfied must reach mapping load and consume the forced conflict seam"
    );
    assert_eq!(harness.count("product_users").await?, before_users);
    assert_eq!(
        harness.count("external_identity_mappings").await?,
        before_mappings
    );
    assert_eq!(harness.audit_count("mapping_conflict").await?, 1);
    let correlation: Option<String> = sqlx::query_scalar(
        "SELECT correlation_id::text
           FROM identity_access.identity_audit_records
          WHERE category = 'mapping_conflict'",
    )
    .fetch_one(&harness.admin)
    .await?;
    assert_eq!(
        correlation.as_deref(),
        Some("2a2a2a2a-2a2a-2a2a-2a2a-2a2a2a2a2a2a")
    );
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_disabled_short_circuits_before_forced_mapping_conflict() -> Result<()> {
    use identity_access::domain::mapping_conflict::MappingConflictKind;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let harness = ResolutionHarness::start("identity_sqlx_disabled_short_circuit").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-disabled");
    harness
        .provision_policy(
            &external_identity,
            PolicyLifecycle::Disabled,
            ProductAccessDecision::Allowed,
            RequiredConsentDecision::Satisfied,
        )
        .await?;

    let consumed = Arc::new(AtomicBool::new(false));
    let forced = Arc::new(Mutex::new(Some(MappingConflictKind::AmbiguousMapping)));
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: Arc::new(Notify::new()),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: Arc::new(Notify::new()),
        forced_mapping_load_conflict: forced.clone(),
        forced_mapping_load_conflict_consumed: consumed.clone(),
    };
    hooks.hold_before_policy_lock.notify_one();
    hooks.release_policy_lock.notify_one();
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("disabled must deny before mapping");
    assert_eq!(error, ResolveProductUserError::AccountDisabled);
    assert!(
        !consumed.load(Ordering::SeqCst),
        "forced mapping conflict seam must never be consumed on lifecycle denial"
    );
    assert!(
        forced.lock().expect("forced lock").is_some(),
        "forced mapping conflict seam must remain configured and unused"
    );
    assert_eq!(harness.audit_count("lifecycle_denied").await?, 1);
    assert_eq!(harness.audit_count("mapping_conflict").await?, 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_access_denied_short_circuits_before_forced_mapping_conflict() -> Result<()> {
    use identity_access::domain::mapping_conflict::MappingConflictKind;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let harness = ResolutionHarness::start("identity_sqlx_access_denied_short_circuit").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-access-denied");
    harness
        .provision_policy(
            &external_identity,
            PolicyLifecycle::Active,
            ProductAccessDecision::Denied,
            RequiredConsentDecision::Satisfied,
        )
        .await?;

    let consumed = Arc::new(AtomicBool::new(false));
    let forced = Arc::new(Mutex::new(Some(MappingConflictKind::AmbiguousMapping)));
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: Arc::new(Notify::new()),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: Arc::new(Notify::new()),
        forced_mapping_load_conflict: forced.clone(),
        forced_mapping_load_conflict_consumed: consumed.clone(),
    };
    hooks.hold_before_policy_lock.notify_one();
    hooks.release_policy_lock.notify_one();
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("denied access must deny before mapping");
    assert_eq!(error, ResolveProductUserError::ProductAccessDenied);
    assert!(!consumed.load(Ordering::SeqCst));
    assert!(forced.lock().expect("forced lock").is_some());
    assert_eq!(harness.audit_count("access_denied").await?, 1);
    assert_eq!(harness.audit_count("mapping_conflict").await?, 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_tombstone_block_short_circuits_before_forced_mapping_conflict() -> Result<()>
{
    use identity_access::domain::mapping_conflict::MappingConflictKind;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let harness = ResolutionHarness::start("identity_sqlx_tombstone_short_circuit").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-tombstone");
    harness.provision_active_allowed(&external_identity).await?;
    harness
        .tombstone_repository()
        .await?
        .create(&external_identity)
        .await?;

    let consumed = Arc::new(AtomicBool::new(false));
    let forced = Arc::new(Mutex::new(Some(MappingConflictKind::AmbiguousMapping)));
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: Arc::new(Notify::new()),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: Arc::new(Notify::new()),
        forced_mapping_load_conflict: forced.clone(),
        forced_mapping_load_conflict_consumed: consumed.clone(),
    };
    hooks.hold_before_policy_lock.notify_one();
    hooks.release_policy_lock.notify_one();
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("blocked tombstone must deny before mapping");
    assert_eq!(error, ResolveProductUserError::AccountDeleted);
    assert!(!consumed.load(Ordering::SeqCst));
    assert!(forced.lock().expect("forced lock").is_some());
    assert_eq!(harness.audit_count("deletion_instruction").await?, 1);
    assert_eq!(harness.audit_count("mapping_conflict").await?, 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_dropped_transaction_releases_policy_lock() -> Result<()> {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    let harness = ResolutionHarness::start("identity_sqlx_drop_releases_lock").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-drop-lock");
    harness.provision_active_allowed(&external_identity).await?;

    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: Arc::new(Notify::new()),
        policy_lock_acquired: Arc::new(Notify::new()),
        release_policy_lock: Arc::new(Notify::new()),
        forced_mapping_load_conflict: Arc::new(Mutex::new(None)),
        forced_mapping_load_conflict_consumed: Arc::new(AtomicBool::new(false)),
    };
    hooks.hold_before_policy_lock.notify_one();
    hooks.release_policy_lock.notify_one();
    let (_, _, unit_of_work) = harness.resolver_stack(Some(hooks)).await?;

    let context = IdentityResolutionExecutionContext {
        correlation_id: Some(CORRELATION),
        build_conflict_record: Box::new(|_| {
            Err(identity_access::application::ports::IdentityAuditError::InvalidRecord)
        }),
    };
    let open_tx = unit_of_work
        .begin_and_lock(&external_identity, context)
        .await
        .expect("begin_and_lock acquires the policy row lock");

    // Separate session must observe the held row lock.
    let lock_probe = sqlx::query(
        "SELECT 1
           FROM identity_access.policy_principals
          WHERE issuer = $1 AND subject = $2
          FOR UPDATE NOWAIT",
    )
    .bind(ISSUER_SHARED)
    .bind("synthetic-sqlx-drop-lock")
    .execute(harness.separate_admin_pool())
    .await;
    assert!(
        lock_probe.is_err(),
        "separate connection must see the held policy row lock before drop"
    );

    drop(open_tx);

    let _update = tokio::time::timeout(
        Duration::from_secs(5),
        production_policy_provisioner(harness.identity.clone(), harness.clock.clone())?.provision(
            ProvisionPolicyPrincipalCommand {
                external_identity: external_identity.clone(),
                source_version: "synthetic-source-v1".to_owned(),
                lifecycle: PolicyLifecycle::Active,
                product_access: ProductAccessDecision::Denied,
                required_consent: RequiredConsentDecision::Satisfied,
                adult_eligibility: AdultEligibilityDecision::Unknown,
                adult_evidence: None,
                policy_version: "synthetic-policy-after-drop".to_owned(),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 500_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            },
        ),
    )
    .await
    .expect("policy update must not block on a leaked resolution lock")?;

    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    assert_eq!(harness.audit_count("mapping_creation").await?, 0);
    assert_eq!(harness.audit_count("lifecycle_denied").await?, 0);
    assert_eq!(harness.audit_count("deletion_instruction").await?, 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_cancelled_resolution_releases_policy_lock() -> Result<()> {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    let harness = ResolutionHarness::start("identity_sqlx_cancel_releases_lock").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-cancel-lock");
    harness.provision_active_allowed(&external_identity).await?;

    let hold_before = Arc::new(Notify::new());
    let lock_acquired = Arc::new(Notify::new());
    let release_lock = Arc::new(Notify::new());
    let hooks = IdentityResolutionTestHooks {
        hold_before_policy_lock: hold_before.clone(),
        policy_lock_acquired: lock_acquired.clone(),
        release_policy_lock: release_lock,
        forced_mapping_load_conflict: Arc::new(Mutex::new(None)),
        forced_mapping_load_conflict_consumed: Arc::new(AtomicBool::new(false)),
    };
    let resolver = harness.resolver_with_hooks(Some(hooks)).await?;
    hold_before.notify_one();

    let identity_for_resolve = external_identity.clone();
    let resolve_task = tokio::spawn(async move {
        resolver
            .resolve(&identity_for_resolve, Some(CORRELATION))
            .await
    });

    lock_acquired.notified().await;
    resolve_task.abort();
    let cancelled = resolve_task.await;
    assert!(
        cancelled.is_err(),
        "resolution task must be cancelled while holding the policy lock"
    );

    let _update = tokio::time::timeout(
        Duration::from_secs(5),
        production_policy_provisioner(harness.identity.clone(), harness.clock.clone())?.provision(
            ProvisionPolicyPrincipalCommand {
                external_identity: external_identity.clone(),
                source_version: "synthetic-source-v1".to_owned(),
                lifecycle: PolicyLifecycle::Active,
                product_access: ProductAccessDecision::Denied,
                required_consent: RequiredConsentDecision::Satisfied,
                adult_eligibility: AdultEligibilityDecision::Unknown,
                adult_evidence: None,
                policy_version: "synthetic-policy-after-cancel".to_owned(),
                decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 500_000),
                valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
            },
        ),
    )
    .await
    .expect("policy update must not block on a cancelled resolution lock")?;

    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    assert_eq!(harness.audit_count("mapping_creation").await?, 0);
    assert_eq!(harness.audit_count("access_denied").await?, 0);
    assert_eq!(harness.audit_count("lifecycle_denied").await?, 0);

    // Pool remains usable for a subsequent clean resolution after restoring access.
    production_policy_provisioner(harness.identity.clone(), harness.clock.clone())?
        .provision(ProvisionPolicyPrincipalCommand {
            external_identity: external_identity.clone(),
            source_version: "synthetic-source-v1".to_owned(),
            lifecycle: PolicyLifecycle::Active,
            product_access: ProductAccessDecision::Allowed,
            required_consent: RequiredConsentDecision::Satisfied,
            adult_eligibility: AdultEligibilityDecision::Unknown,
            adult_evidence: None,
            policy_version: "synthetic-policy-restored".to_owned(),
            decided_at: ServerInstant::from_unix_micros(NOW_MICROS - 250_000),
            valid_until: ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000_000),
        })
        .await?;
    let resolver = harness.resolver().await?;
    let resolved = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect("clean resolution after cancellation must succeed");
    assert_uuid_v4(resolved.product_user().id());
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_tombstone_audit_build_failure_rolls_back() -> Result<()> {
    let harness = ResolutionHarness::start("identity_sqlx_tombstone_audit_build_fail").await?;
    let external_identity =
        synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-tombstone-audit-fail");
    harness.provision_active_allowed(&external_identity).await?;
    harness
        .tombstone_repository()
        .await?
        .create(&external_identity)
        .await?;

    let (resolver, audit_policy, _) = harness.resolver_stack(None).await?;
    audit_policy.force_next_audit_build_failure(ForcedAuditBuildFailure::DeletionInstruction);

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("deletion audit build failure must fail closed");
    assert_eq!(error, ResolveProductUserError::InvalidInternalState);
    assert_eq!(harness.audit_count("deletion_instruction").await?, 0);
    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    harness.cleanup().await
}

#[tokio::test]
async fn identity_sqlx_mapping_creation_audit_build_failure_rolls_back() -> Result<()> {
    let harness = ResolutionHarness::start("identity_sqlx_mapping_audit_build_fail").await?;
    let external_identity = synthetic_identity(ISSUER_SHARED, "synthetic-sqlx-mapping-audit-fail");
    harness.provision_active_allowed(&external_identity).await?;

    let (resolver, audit_policy, _) = harness.resolver_stack(None).await?;
    audit_policy.force_next_audit_build_failure(ForcedAuditBuildFailure::MappingCreated);

    let error = resolver
        .resolve(&external_identity, Some(CORRELATION))
        .await
        .expect_err("mapping_creation audit build failure must roll back writes");
    assert_eq!(error, ResolveProductUserError::InvalidInternalState);
    assert_eq!(harness.count("product_users").await?, 0);
    assert_eq!(harness.count("external_identity_mappings").await?, 0);
    assert_eq!(harness.audit_count("mapping_creation").await?, 0);
    harness.cleanup().await
}
