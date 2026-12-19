//! US2 concurrency, crash recovery, exact replay, and grant/revoke propagation.
//!
//! Covers 100 same-principal synchronizations, every durable crash boundary,
//! exact command replay, stale/conflict rejection, and the ≤300s grant/revoke
//! bound (FR-006, FR-007, AC-US2, SC-002, SC-003; FM-005, FM-006).
//! The five-minute capacity test measures SC-005: 25 concurrent sessions,
//! requirements-display p95 and synchronization p99 within 2s, plus a port fault.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use account_policy::application::admin::{AdminCommand, CANONICAL_FIREBASE_ISSUER};
use account_policy::application::{ExactDocument, Mutation, PolicyError, PolicyState};
use account_policy::domain::{self, PURPOSE_PRIVACY, PURPOSE_TERMS};
use account_policy::interface::{AccountPolicyRuntime, administer};
use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use identity_access::application::ports::{
    AdultEligibilityDecision, ExternalIdentity, PolicyLifecycle, ProductAccessDecision,
    ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError,
    ProvisionPolicyPrincipalResult, RequiredConsentDecision, VerifiedExternalPrincipal,
};
use shared_kernel::ServerInstant;
use sqlx::postgres::PgPoolOptions;
use sqlx::{FromRow, PgPool};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use url::Url;

/// Same PostgreSQL 19.0 pin as `test_support::postgres::PG_IMAGE_TAG`.
const PG_IMAGE_TAG: &str =
    "19.0@sha256:f8f9045d6c44914ba11f543c384de341695e210d2af440c6b82a409de20a80c6";
const READY_TIMEOUT: Duration = Duration::from_secs(90);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SYNC_BUDGET: Duration = Duration::from_secs(45);
const CONCURRENT_SYNCS: usize = 100;
/// SC-005: 25 concurrent sessions measured across a five-minute window.
const CAPACITY_SESSIONS: usize = 25;
const CAPACITY_WINDOW: Duration = Duration::from_secs(300);
const CAPACITY_PACE: Duration = Duration::from_millis(200);
const CAPACITY_LATENCY_GATE: Duration = Duration::from_secs(2);
const SECRET: [u8; 32] = [0x3c; 32];
const OPERATOR: &str = "operator-fixture";
const DIGEST_V1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_V2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DIGEST_STALE: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const TERMS_V1: &str = "terms-v1";
const TERMS_V2: &str = "terms-v2";
const PRIVACY_V1: &str = "privacy-v1";
/// SC-002 / FR-006 idle-client ceiling. Decision TTL is the tighter 240s domain bound.
const MAX_PROPAGATION_MICROS: i64 = 300_000_000;
const _: () = assert!(domain::MAX_VALIDITY_MICROS <= MAX_PROPAGATION_MICROS);

/// Serializes the tests in this file. The 100 same-principal syncs queue on one
/// advisory lock under the runtime's 5s statement timeout, so concurrent
/// capacity load would turn the queue tail into `Unavailable`.
static HEAVY_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct PgEnv {
    /// Owns the PostgreSQL container for the whole test.
    container: ContainerAsync<Postgres>,
    admin_url: Url,
}

impl Drop for PgEnv {
    fn drop(&mut self) {
        // Reading the id keeps the container field live until env teardown.
        let _ = self.container.id();
    }
}

struct Database {
    super_pool: PgPool,
    runtime_pool: PgPool,
    admin_pool: PgPool,
}

#[derive(Clone, Copy)]
enum Script {
    Created,
    Unchanged,
    Fail,
    Park,
}

struct PortScript {
    steps: Mutex<VecDeque<Script>>,
    commands: Mutex<Vec<ProvisionPolicyPrincipalCommand>>,
    entered: Notify,
}

#[derive(Debug, FromRow)]
struct DecisionRow {
    revision: i64,
    policy_version: String,
    product_access: String,
    required_consent: String,
    decided_at: i64,
    valid_until: i64,
    applied: bool,
    superseded: bool,
}

#[derive(Debug, Eq, FromRow, PartialEq)]
struct AttemptRow {
    decision_revision: i64,
    outcome: String,
}

#[derive(Debug, FromRow)]
struct EntitlementRow {
    status: String,
    starts_at: i64,
    ends_at: Option<i64>,
}

impl PortScript {
    fn new(steps: impl IntoIterator<Item = Script>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into_iter().collect()),
            commands: Mutex::new(Vec::new()),
            entered: Notify::new(),
        })
    }

    fn commands(&self) -> Vec<ProvisionPolicyPrincipalCommand> {
        self.commands.lock().expect("provision commands").clone()
    }
}

#[async_trait]
impl ProvisionPolicyPrincipal for PortScript {
    async fn provision(
        &self,
        command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        let step = self
            .steps
            .lock()
            .expect("provision script")
            .pop_front()
            .unwrap_or(Script::Created);
        self.commands
            .lock()
            .expect("provision commands")
            .push(command);
        match step {
            Script::Created => Ok(ProvisionPolicyPrincipalResult::Created),
            Script::Unchanged => Ok(ProvisionPolicyPrincipalResult::Unchanged),
            Script::Fail => Err(ProvisionPolicyPrincipalError::RepositoryUnavailable),
            Script::Park => {
                self.entered.notify_one();
                loop {
                    std::future::pending::<()>().await;
                }
            }
        }
    }
}

fn redact(text: &str) -> String {
    let mut redacted = text.to_owned();
    while let Some(start) = redacted
        .find("postgres://")
        .or_else(|| redacted.find("postgresql://"))
    {
        let after = start + "postgres://".len();
        let end = redacted[after..]
            .find(char::is_whitespace)
            .map(|offset| after + offset)
            .unwrap_or(redacted.len());
        redacted.replace_range(start..end, "postgres://[REDACTED]");
    }
    while let Some(start) = redacted.find("ap1:") {
        let hex_at = start + 4;
        let hex_end = hex_at + 64;
        let is_key = redacted
            .get(hex_at..hex_end)
            .is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if !is_key {
            break;
        }
        redacted.replace_range(start..hex_end, "ap1:[REDACTED]");
    }
    redacted = redacted.replace("lewo_test", "[REDACTED]");
    if redacted.len() > 500 {
        redacted.truncate(500);
    }
    redacted
}

fn db_err(error: impl ToString) -> anyhow::Error {
    anyhow::anyhow!(redact(&error.to_string()))
}

fn operation_id() -> String {
    shared_kernel::AccountBindingId::generate().to_canonical_uuid_text()
}

fn principal(subject: &str) -> VerifiedExternalPrincipal {
    let identity = ExternalIdentity::synthetic_for_tests(
        CANONICAL_FIREBASE_ISSUER.to_owned(),
        subject.to_owned(),
    )
    .expect("bounded synthetic identity");
    let at = ServerInstant::from_unix_micros(1);
    VerifiedExternalPrincipal::synthetic_for_tests(identity, at, at, true)
}

fn exact(purpose: &str, version: &str, digest: &str) -> ExactDocument {
    ExactDocument {
        purpose: purpose.to_owned(),
        version: version.to_owned(),
        digest: digest.to_owned(),
    }
}

fn accept(terms_version: &str, terms_digest: &str) -> Mutation {
    Mutation::Accept {
        documents: vec![
            exact(PURPOSE_TERMS, terms_version, terms_digest),
            exact(PURPOSE_PRIVACY, PRIVACY_V1, DIGEST_V1),
        ],
        adult_confirmed: true,
    }
}

fn accept_v1() -> Mutation {
    accept(TERMS_V1, DIGEST_V1)
}

fn accept_v2() -> Mutation {
    accept(TERMS_V2, DIGEST_V2)
}

fn withdraw_terms() -> Mutation {
    Mutation::Withdraw {
        purpose: PURPOSE_TERMS.to_owned(),
    }
}

fn runtime_for(pool: &PgPool, port: Arc<PortScript>) -> Result<AccountPolicyRuntime> {
    AccountPolicyRuntime::new(pool.clone(), SECRET.to_vec(), port).map_err(db_err)
}

fn assert_command_contract(command: &ProvisionPolicyPrincipalCommand) {
    assert_eq!(command.source_version, "account-policy-v1");
    assert_eq!(command.lifecycle, PolicyLifecycle::Active);
    assert_eq!(command.adult_eligibility, AdultEligibilityDecision::Unknown);
    assert!(command.adult_evidence.is_none());
    let span = command.valid_until.as_unix_micros() - command.decided_at.as_unix_micros();
    assert!(span > 0, "decision validity must be non-empty");
    assert!(
        span <= domain::MAX_VALIDITY_MICROS,
        "persisted decision TTL must stay inside the 240s domain bound"
    );
    assert!(
        span <= MAX_PROPAGATION_MICROS,
        "persisted decision TTL must stay inside the 300s propagation bound"
    );
}

fn assert_exact_replay(commands: &[ProvisionPolicyPrincipalCommand]) {
    assert!(
        commands.len() >= 2,
        "exact replay must provision the stored command again"
    );
    assert_eq!(commands[0], commands[1]);
    for command in commands {
        assert_command_contract(command);
    }
}

fn assert_ordered_history(rows: &[DecisionRow]) {
    assert!(!rows.is_empty(), "expected at least one decision revision");
    let mut previous_revision = 0;
    let mut previous_decided_at: Option<i64> = None;
    let mut versions = HashSet::new();
    for row in rows {
        assert!(row.revision > previous_revision);
        if let Some(decided_at) = previous_decided_at {
            assert!(
                row.decided_at > decided_at,
                "decided_at must be strictly newer"
            );
        }
        previous_revision = row.revision;
        previous_decided_at = Some(row.decided_at);
        assert!(
            versions.insert(row.policy_version.clone()),
            "policy_version must be unique"
        );
        assert!(row.valid_until > row.decided_at);
        let span = row.valid_until - row.decided_at;
        assert!(span <= domain::MAX_VALIDITY_MICROS);
        assert!(span <= MAX_PROPAGATION_MICROS);
        assert!(
            !(row.applied && row.superseded),
            "a superseded revision must not be applied"
        );
    }
}

fn assert_no_stale_grant_after_revoke(rows: &[DecisionRow]) {
    let mut seen_allowed = false;
    let mut revoked = false;
    for row in rows.iter().filter(|row| row.applied) {
        match row.product_access.as_str() {
            "allowed" => {
                assert!(!revoked, "stale allowed revision applied after revocation");
                seen_allowed = true;
            }
            "denied" if seen_allowed => revoked = true,
            _ => {}
        }
    }
    assert!(revoked, "revoke must produce an applied denied revision");
}

fn expect_ok<'a>(result: &'a Result<PolicyState, PolicyError>, label: &str) -> &'a PolicyState {
    match result {
        Ok(state) => state,
        Err(error) => panic!("{label}: {error}"),
    }
}

fn assert_public_state(result: &Result<PolicyState, PolicyError>, label: &str, state: &str) {
    assert_eq!(expect_ok(result, label).state, state, "{label}");
}

impl PgEnv {
    async fn start() -> Result<Self> {
        let image = Postgres::default()
            .with_user("lewo_test")
            .with_password("lewo_test")
            .with_db_name("postgres")
            .with_tag(PG_IMAGE_TAG)
            .with_cmd(["-c", "fsync=off", "-c", "max_connections=300"]);
        let container = tokio::time::timeout(READY_TIMEOUT, image.start())
            .await
            .context("timed out starting PostgreSQL 19.0")?
            .map_err(db_err)?;
        let host = container.get_host().await.map_err(db_err)?.to_string();
        let port = container.get_host_port_ipv4(5432).await.map_err(db_err)?;
        let connect_host = if host == "localhost" || host == "127.0.0.1" {
            "127.0.0.1"
        } else {
            host.as_str()
        };
        let mut admin_url = Url::parse("postgres://localhost/postgres")?;
        admin_url
            .set_username("lewo_test")
            .map_err(|()| anyhow::anyhow!("set test username"))?;
        admin_url
            .set_password(Some("lewo_test"))
            .map_err(|()| anyhow::anyhow!("set test password"))?;
        admin_url
            .set_host(Some(connect_host))
            .context("set postgres host")?;
        admin_url
            .set_port(Some(port))
            .map_err(|()| anyhow::anyhow!("set port"))?;
        admin_url.set_path("/postgres");
        let env = Self {
            container,
            admin_url,
        };
        env.wait_ready().await?;
        Ok(env)
    }

    async fn wait_ready(&self) -> Result<()> {
        let deadline = Instant::now() + READY_TIMEOUT;
        let mut last = String::from("not attempted");
        while Instant::now() < deadline {
            match connect(&self.admin_url, 2).await {
                Ok(pool) => match sqlx::query_scalar::<_, String>("SELECT version()")
                    .fetch_one(&pool)
                    .await
                {
                    Ok(version) => {
                        if version.contains("PostgreSQL 19.0") {
                            return Ok(());
                        }
                        bail!("expected PostgreSQL 19.0");
                    }
                    Err(error) => last = redact(&error.to_string()),
                },
                Err(error) => last = redact(&format!("{error:#}")),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        bail!("PostgreSQL 19.0 was not ready: {last}");
    }

    async fn database(&self) -> Result<Database> {
        let name = format!("ap_t016_{}", unique_suffix());
        let admin = connect(&self.admin_url, 4).await?;
        exec(&admin, &format!("CREATE DATABASE \"{name}\"")).await?;
        let mut url = self.admin_url.clone();
        url.set_path(&format!("/{name}"));
        let super_pool = connect(&url, 8).await?;
        apply_reviewed(&super_pool).await?;
        install_faults(&super_pool).await?;
        seed_registry(&super_pool).await?;
        let suffix = unique_suffix();
        let runtime_password = format!("pw_{suffix}_rt");
        let admin_password = format!("pw_{suffix}_ad");
        let runtime_login = format!("ap_rt_{suffix}");
        let admin_login = format!("ap_ad_{suffix}");
        exec(
            &super_pool,
            &format!(
                "CREATE ROLE {runtime_login} LOGIN PASSWORD '{runtime_password}' IN ROLE lewo_account_policy_runtime"
            ),
        )
        .await?;
        exec(
            &super_pool,
            &format!(
                "CREATE ROLE {admin_login} LOGIN PASSWORD '{admin_password}' IN ROLE lewo_account_policy_admin"
            ),
        )
        .await?;
        exec(
            &super_pool,
            &format!("GRANT CONNECT ON DATABASE \"{name}\" TO {runtime_login}, {admin_login}"),
        )
        .await?;
        Ok(Database {
            super_pool,
            runtime_pool: connect_role(&url, &runtime_login, &runtime_password, 120).await?,
            admin_pool: connect_role(&url, &admin_login, &admin_password, 4).await?,
        })
    }
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

async fn connect(url: &Url, max_connections: u32) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect(url.as_str())
        .await
        .map_err(db_err)
}

async fn connect_role(
    url: &Url,
    username: &str,
    password: &str,
    max_connections: u32,
) -> Result<PgPool> {
    let mut role_url = url.clone();
    role_url
        .set_username(username)
        .map_err(|()| anyhow::anyhow!("set role username"))?;
    role_url
        .set_password(Some(password))
        .map_err(|()| anyhow::anyhow!("set role password"))?;
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(CONNECT_TIMEOUT)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET search_path TO account_policy, pg_catalog")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(role_url.as_str())
        .await
        .map_err(db_err)
}

async fn exec(pool: &PgPool, sql: &str) -> Result<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(db_err)
}

async fn apply_reviewed(pool: &PgPool) -> Result<()> {
    let mut migrations = Vec::new();
    for migrator in [
        sqlx::migrate!("../../migrations/identity_access"),
        sqlx::migrate!("../../migrations/language_profile"),
        sqlx::migrate!("../../migrations/onboarding"),
        sqlx::migrate!("../../migrations/_roles"),
        sqlx::migrate!("../../migrations/account_policy"),
    ] {
        migrations.extend(migrator.migrations.iter().cloned());
    }
    migrations.sort();
    let mut migrator = sqlx::migrate::Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator.run(pool).await.map_err(db_err)
}

async fn install_faults(pool: &PgPool) -> Result<()> {
    exec(
        pool,
        "CREATE TABLE public.account_policy_crash_fault(
            boundary text PRIMARY KEY,
            armed boolean NOT NULL
         )",
    )
    .await?;
    exec(
        pool,
        "REVOKE ALL ON TABLE public.account_policy_crash_fault FROM PUBLIC",
    )
    .await?;
    exec(
        pool,
        "CREATE FUNCTION public.account_policy_fail_decision_insert() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         DECLARE armed_now boolean;
         BEGIN
           SELECT armed INTO armed_now
             FROM public.account_policy_crash_fault
            WHERE boundary = 'decision_insert';
           IF COALESCE(armed_now, false) THEN
             RAISE EXCEPTION 'simulated crash boundary decision_insert' USING ERRCODE = 'P0001';
           END IF;
           RETURN NEW;
         END $$",
    )
    .await?;
    exec(
        pool,
        "CREATE FUNCTION public.account_policy_fail_applied_attempt() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
         DECLARE armed_now boolean;
         BEGIN
           IF NEW.outcome IS DISTINCT FROM 'applied' THEN
             RETURN NEW;
           END IF;
           SELECT armed INTO armed_now
             FROM public.account_policy_crash_fault
            WHERE boundary = 'applied_attempt';
           IF COALESCE(armed_now, false) THEN
             RAISE EXCEPTION 'simulated crash boundary applied_attempt' USING ERRCODE = 'P0001';
           END IF;
           RETURN NEW;
         END $$",
    )
    .await?;
    exec(
        pool,
        "CREATE TRIGGER account_policy_crash_decision
         BEFORE INSERT ON account_policy.decision_revisions
         FOR EACH ROW EXECUTE FUNCTION public.account_policy_fail_decision_insert()",
    )
    .await?;
    exec(
        pool,
        "CREATE TRIGGER account_policy_crash_applied
         BEFORE INSERT ON account_policy.application_attempts
         FOR EACH ROW EXECUTE FUNCTION public.account_policy_fail_applied_attempt()",
    )
    .await?;
    Ok(())
}

async fn seed_registry(pool: &PgPool) -> Result<()> {
    for (purpose, version, source) in [
        (PURPOSE_TERMS, TERMS_V1, "https://lewo.app/legal/terms"),
        (
            PURPOSE_PRIVACY,
            PRIVACY_V1,
            "https://lewo.app/legal/privacy",
        ),
    ] {
        sqlx::query(
            "INSERT INTO account_policy.documents(
                purpose, version, digest, effective_at, locale, source, applicability,
                required, approved, controller, contact, operator_id, reason
             ) VALUES ($1, $2, $3, 1, 'en', $4, 'all', true, true,
                       'fixture-controller', 'fixture-contact', 'fixture-operator',
                       'nonproduction fixture; not legal approval')",
        )
        .bind(purpose)
        .bind(version)
        .bind(DIGEST_V1)
        .bind(source)
        .execute(pool)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

async fn publish_terms_v2(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "INSERT INTO account_policy.documents(
            purpose, version, digest, effective_at, locale, source, applicability,
            required, approved, controller, contact, operator_id, reason
         ) VALUES ('terms', $1, $2,
                   (extract(epoch FROM clock_timestamp())*1000000)::bigint,
                   'en', 'https://lewo.app/legal/terms', 'all', true, true,
                   'fixture-controller', 'fixture-contact', 'fixture-operator',
                   'nonproduction fixture; not legal approval')",
    )
    .bind(TERMS_V2)
    .bind(DIGEST_V2)
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

async fn set_fault(pool: &PgPool, boundary: &str, armed: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO public.account_policy_crash_fault(boundary, armed)
         VALUES ($1, $2)
         ON CONFLICT (boundary) DO UPDATE SET armed = EXCLUDED.armed",
    )
    .bind(boundary)
    .bind(armed)
    .execute(pool)
    .await
    .map_err(db_err)?;
    Ok(())
}

async fn with_fault<T>(
    pool: &PgPool,
    boundary: &str,
    operation: impl Future<Output = T>,
) -> Result<T> {
    set_fault(pool, boundary, true).await?;
    let value = operation.await;
    set_fault(pool, boundary, false).await?;
    Ok(value)
}

async fn armed_faults(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*)::bigint FROM public.account_policy_crash_fault WHERE armed")
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

async fn known_keys(pool: &PgPool) -> Result<HashSet<String>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT principal_key FROM account_policy.evidence_events
         UNION
         SELECT principal_key FROM account_policy.decision_revisions
         UNION
         SELECT principal_key FROM account_policy.entitlement_revisions",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    Ok(rows.into_iter().collect())
}

async fn only_new_key(pool: &PgPool, before: &HashSet<String>) -> Result<String> {
    let mut keys = known_keys(pool).await?;
    keys.retain(|key| !before.contains(key));
    if keys.len() != 1 {
        let found = keys.len();
        bail!("expected one new principal, found {found}");
    }
    keys.into_iter().next().context("new principal key")
}

async fn decisions(pool: &PgPool, key: &str) -> Result<Vec<DecisionRow>> {
    sqlx::query_as(
        "SELECT revision, policy_version, product_access, required_consent, decided_at,
                valid_until, applied_at IS NOT NULL AS applied,
                superseded_at IS NOT NULL AS superseded
           FROM account_policy.decision_revisions
          WHERE principal_key = $1
          ORDER BY revision",
    )
    .bind(key)
    .fetch_all(pool)
    .await
    .map_err(db_err)
}

async fn attempts(pool: &PgPool, key: &str) -> Result<Vec<AttemptRow>> {
    sqlx::query_as(
        "SELECT attempt.decision_revision, attempt.outcome
           FROM account_policy.application_attempts attempt
           JOIN account_policy.decision_revisions decision
             ON decision.revision = attempt.decision_revision
          WHERE decision.principal_key = $1
          ORDER BY attempt.revision",
    )
    .bind(key)
    .fetch_all(pool)
    .await
    .map_err(db_err)
}

async fn entitlements(pool: &PgPool, key: &str) -> Result<Vec<EntitlementRow>> {
    sqlx::query_as(
        "SELECT status, starts_at, ends_at
           FROM account_policy.entitlement_revisions
          WHERE principal_key = $1
          ORDER BY revision",
    )
    .bind(key)
    .fetch_all(pool)
    .await
    .map_err(db_err)
}

async fn evidence_count(pool: &PgPool, key: &str) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM account_policy.evidence_events WHERE principal_key = $1",
    )
    .bind(key)
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

async fn stale_apply_count(pool: &PgPool, key: &str) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM account_policy.decision_revisions older
           JOIN account_policy.decision_revisions newer
             ON newer.principal_key = older.principal_key
            AND newer.revision > older.revision
          WHERE older.principal_key = $1
            AND older.applied_at IS NOT NULL
            AND newer.applied_at IS NOT NULL
            AND older.applied_at > newer.applied_at",
    )
    .bind(key)
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

async fn payload_contains(pool: &PgPool, key: &str, needle: &str) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM account_policy.evidence_events
          WHERE principal_key = $1
            AND position($2 in payload::text) > 0",
    )
    .bind(key)
    .bind(needle)
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

async fn assert_constraint_bounds_propagation(pool: &PgPool) -> Result<()> {
    let definitions: Vec<String> = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid)
           FROM pg_constraint
          WHERE conrelid = 'account_policy.decision_revisions'::regclass
            AND contype = 'c'",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    assert!(
        definitions.iter().any(|definition| {
            definition.contains("240000000") || definition.contains("240_000_000")
        }),
        "decision TTL check must keep validity inside 240s and therefore 300s"
    );
    Ok(())
}

async fn expire_latest(pool: &PgPool, key: &str) -> Result<()> {
    sqlx::query(
        "UPDATE account_policy.decision_revisions
            SET valid_until = decided_at + 1
          WHERE principal_key = $1
            AND revision = (
              SELECT revision
                FROM account_policy.decision_revisions
               WHERE principal_key = $1
               ORDER BY revision DESC
               LIMIT 1
            )",
    )
    .bind(key)
    .execute(pool)
    .await
    .map_err(db_err)?;
    tokio::time::sleep(Duration::from_millis(2)).await;
    Ok(())
}

async fn wait_no_advisory_locks(pool: &PgPool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM pg_catalog.pg_locks WHERE locktype = 'advisory'",
        )
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
        if count == 0 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("advisory lock was not released after cancellation");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn spawn_sync(
    runtime: &AccountPolicyRuntime,
    principal: &VerifiedExternalPrincipal,
    mutation: Option<(String, Mutation)>,
) -> JoinHandle<Result<PolicyState, PolicyError>> {
    let runtime = runtime.clone();
    let principal = principal.clone();
    tokio::spawn(async move {
        match mutation {
            Some((id, event)) => runtime.synchronize(&principal, Some((&id, event))).await,
            None => runtime.synchronize(&principal, None).await,
        }
    })
}

async fn join_syncs(
    handles: Vec<JoinHandle<Result<PolicyState, PolicyError>>>,
) -> Result<Vec<Result<PolicyState, PolicyError>>> {
    let pending = async {
        let mut results = Vec::with_capacity(handles.len());
        for handle in handles {
            results.push(handle.await.context("sync task panicked")?);
        }
        Ok::<_, anyhow::Error>(results)
    };
    match tokio::time::timeout(SYNC_BUDGET, pending).await {
        Ok(results) => results,
        Err(_) => bail!("concurrent syncs exceeded the test budget"),
    }
}

async fn sync_one(
    runtime: &AccountPolicyRuntime,
    principal: &VerifiedExternalPrincipal,
    mutation: Option<(&str, Mutation)>,
) -> Result<PolicyState, PolicyError> {
    runtime.synchronize(principal, mutation).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_sync_every_crash_boundary_exact_replay_and_propagation() -> Result<()> {
    let _serial = HEAVY_TEST_LOCK.lock().await;
    let env = PgEnv::start().await?;
    let db = env.database().await?;
    assert_constraint_bounds_propagation(&db.super_pool).await?;
    stale_conflict_and_idempotent_replay(&db).await?;
    crash_after_event_before_revision(&db).await?;
    crash_after_revision_before_port(&db).await?;
    crash_after_port_before_applied(&db).await?;
    crash_after_retry_replays_exact_command(&db).await?;
    crash_after_expired_before_new_revision(&db).await?;
    obsolete_pending_grant_is_not_resurrected(&db).await?;
    assert_eq!(armed_faults(&db.super_pool).await?, 0);
    one_hundred_concurrent_same_principal_syncs(&db).await?;
    one_hundred_concurrent_stale_and_current_syncs(&db).await?;
    one_hundred_concurrent_identical_operation_ids(&db).await?;
    exact_retry_after_document_change_does_not_replay_stale_grant(&db).await?;
    grant_and_revoke_propagate_within_300s(&db).await?;
    concurrent_revoke_never_applies_a_stale_grant(&db).await?;
    drop(env);
    Ok(())
}

async fn stale_conflict_and_idempotent_replay(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Created, Script::Unchanged]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-stale-conflict");
    let stale = accept(TERMS_V1, DIGEST_STALE);
    let rejected = sync_one(&runtime, &who, Some((&operation_id(), stale))).await;
    assert!(matches!(rejected, Err(PolicyError::Conflict)));
    assert_eq!(
        known_keys(&db.super_pool)
            .await?
            .difference(&before)
            .count(),
        0
    );

    let id = operation_id();
    let accepted = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert_public_state(&accepted, "current accept", "eligible");
    let key = only_new_key(&db.super_pool, &before).await?;
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);

    let replay = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert_public_state(&replay, "identical operation replay", "eligible");
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    let conflict = sync_one(&runtime, &who, Some((&id, withdraw_terms()))).await;
    assert!(matches!(conflict, Err(PolicyError::Conflict)));
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    assert_eq!(
        payload_contains(&db.super_pool, &key, DIGEST_STALE).await?,
        0
    );

    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert!(!rows[0].superseded);
    assert_eq!(rows[0].product_access, "allowed");
    assert_eq!(rows[0].required_consent, "satisfied");
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    let commands = port.commands();
    assert_eq!(commands.len(), 1);
    assert_command_contract(&commands[0]);
    assert_eq!(commands[0].policy_version, rows[0].policy_version);
    Ok(())
}

async fn crash_after_event_before_revision(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Created]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-crash-event");
    let id = operation_id();
    let crashed = with_fault(&db.super_pool, "decision_insert", async {
        sync_one(&runtime, &who, Some((&id, accept_v1()))).await
    })
    .await?;
    assert!(matches!(crashed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    assert!(decisions(&db.super_pool, &key).await?.is_empty());
    assert!(
        port.commands().is_empty(),
        "port runs only after a durable revision"
    );

    let recovered = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert_public_state(&recovered, "recover event without revision", "eligible");
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    let commands = port.commands();
    assert_eq!(commands.len(), 1);
    assert_command_contract(&commands[0]);
    assert_eq!(commands[0].product_access, ProductAccessDecision::Allowed);
    assert_eq!(
        commands[0].required_consent,
        RequiredConsentDecision::Satisfied
    );
    Ok(())
}

async fn crash_after_revision_before_port(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Park, Script::Unchanged]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-crash-before-port");
    let id = operation_id();
    let entered = port.entered.notified();
    let task = spawn_sync(&runtime, &who, Some((id, accept_v1())));
    entered.await;
    task.abort();
    match task.await {
        Err(error) => assert!(error.is_cancelled(), "parked sync must cancel"),
        Ok(_) => bail!("parked sync finished before cancellation"),
    }
    wait_no_advisory_locks(&db.super_pool).await?;
    let key = only_new_key(&db.super_pool, &before).await?;
    let pending = decisions(&db.super_pool, &key).await?;
    assert_eq!(pending.len(), 1);
    assert!(!pending[0].applied);
    assert!(!pending[0].superseded);
    assert!(attempts(&db.super_pool, &key).await?.is_empty());

    let recovered = sync_one(&runtime, &who, None).await;
    assert_public_state(&recovered, "exact replay after cancellation", "eligible");
    assert_exact_replay(&port.commands());
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(port.commands()[0].policy_version, rows[0].policy_version);
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    Ok(())
}

async fn crash_after_port_before_applied(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Created, Script::Unchanged]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-crash-response-loss");
    let id = operation_id();
    let crashed = with_fault(&db.super_pool, "applied_attempt", async {
        sync_one(&runtime, &who, Some((&id, accept_v1()))).await
    })
    .await?;
    assert!(matches!(crashed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    let pending = decisions(&db.super_pool, &key).await?;
    assert_eq!(pending.len(), 1);
    assert!(!pending[0].applied);
    assert!(
        attempts(&db.super_pool, &key)
            .await?
            .iter()
            .all(|attempt| attempt.outcome != "applied")
    );

    let recovered = sync_one(&runtime, &who, None).await;
    assert_public_state(&recovered, "exact replay after response loss", "eligible");
    assert_exact_replay(&port.commands());
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(
        attempts(&db.super_pool, &key)
            .await?
            .iter()
            .filter(|attempt| attempt.outcome == "applied")
            .count(),
        1
    );
    Ok(())
}

async fn crash_after_retry_replays_exact_command(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Fail, Script::Unchanged]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-crash-retry");
    let id = operation_id();
    let failed = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert!(matches!(failed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    let pending = decisions(&db.super_pool, &key).await?;
    assert_eq!(pending.len(), 1);
    assert!(!pending[0].applied);
    assert_eq!(
        attempts(&db.super_pool, &key).await?,
        vec![AttemptRow {
            decision_revision: pending[0].revision,
            outcome: "retry".to_owned(),
        }]
    );

    let recovered = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert_public_state(&recovered, "exact replay after retry", "eligible");
    assert_exact_replay(&port.commands());
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    Ok(())
}

async fn crash_after_expired_before_new_revision(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Fail, Script::Created]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-crash-expired");
    let failed = sync_one(&runtime, &who, Some((&operation_id(), accept_v1()))).await;
    assert!(matches!(failed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    expire_latest(&db.super_pool, &key).await?;
    let crashed = with_fault(&db.super_pool, "decision_insert", async {
        sync_one(&runtime, &who, None).await
    })
    .await?;
    assert!(matches!(crashed, Err(PolicyError::Unavailable)));
    let expired = decisions(&db.super_pool, &key).await?;
    assert_eq!(expired.len(), 1);
    assert!(expired[0].superseded);
    assert!(!expired[0].applied);
    assert!(
        attempts(&db.super_pool, &key)
            .await?
            .iter()
            .any(|attempt| attempt.outcome == "expired")
    );
    assert_eq!(port.commands().len(), 1);

    let recovered = sync_one(&runtime, &who, None).await;
    assert_public_state(&recovered, "newer revision after expiry", "eligible");
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].applied);
    assert!(rows[0].superseded);
    assert!(rows[1].applied);
    assert!(!rows[1].superseded);
    let commands = port.commands();
    assert_eq!(commands.len(), 2);
    assert_ne!(commands[0].policy_version, commands[1].policy_version);
    assert_command_contract(&commands[1]);
    assert!(commands[1].decided_at.as_unix_micros() > commands[0].decided_at.as_unix_micros());
    Ok(())
}

async fn obsolete_pending_grant_is_not_resurrected(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Fail, Script::Created]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-obsolete-grant");
    let failed = sync_one(&runtime, &who, Some((&operation_id(), accept_v1()))).await;
    assert!(matches!(failed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    let recovered = sync_one(&runtime, &who, Some((&operation_id(), withdraw_terms()))).await;
    assert_public_state(
        &recovered,
        "withdrawal supersedes pending grant",
        "consent_required",
    );
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].applied);
    assert!(rows[0].superseded);
    assert!(rows[1].applied);
    assert_eq!(rows[1].required_consent, "unsatisfied");
    let commands = port.commands();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0].product_access, ProductAccessDecision::Allowed);
    assert_eq!(
        commands[0].required_consent,
        RequiredConsentDecision::Satisfied
    );
    assert!(commands.iter().skip(1).all(|command| {
        command.required_consent != RequiredConsentDecision::Satisfied
            && command.lifecycle == PolicyLifecycle::Active
    }));
    assert_eq!(commands[1].policy_version, rows[1].policy_version);
    assert_ne!(commands[0].policy_version, commands[1].policy_version);
    Ok(())
}

async fn one_hundred_concurrent_same_principal_syncs(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-concurrent-sync");
    let mut handles = Vec::with_capacity(CONCURRENT_SYNCS);
    for _ in 0..CONCURRENT_SYNCS {
        handles.push(spawn_sync(
            &runtime,
            &who,
            Some((operation_id(), accept_v1())),
        ));
    }
    assert_eq!(handles.len(), CONCURRENT_SYNCS);
    let results = join_syncs(handles).await?;
    assert_eq!(results.len(), CONCURRENT_SYNCS);
    for result in &results {
        assert_public_state(result, "concurrent sync", "eligible");
    }
    let key = only_new_key(&db.super_pool, &before).await?;
    let expected = i64::try_from(CONCURRENT_SYNCS).expect("sync count fits");
    assert_eq!(evidence_count(&db.super_pool, &key).await?, expected);
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(rows[0].product_access, "allowed");
    assert_eq!(rows[0].required_consent, "satisfied");
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    let commands = port.commands();
    assert_eq!(commands.len(), 1, "one applied revision provisions once");
    assert_command_contract(&commands[0]);
    assert_eq!(commands[0].policy_version, rows[0].policy_version);
    assert_eq!(commands[0].product_access, ProductAccessDecision::Allowed);
    Ok(())
}

async fn one_hundred_concurrent_stale_and_current_syncs(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-concurrent-stale");
    let mut stale_handles = Vec::with_capacity(CONCURRENT_SYNCS / 2);
    let mut current_handles = Vec::with_capacity(CONCURRENT_SYNCS / 2);
    for _ in 0..(CONCURRENT_SYNCS / 2) {
        stale_handles.push(spawn_sync(
            &runtime,
            &who,
            Some((operation_id(), accept(TERMS_V1, DIGEST_STALE))),
        ));
        current_handles.push(spawn_sync(
            &runtime,
            &who,
            Some((operation_id(), accept_v1())),
        ));
    }
    let stale = join_syncs(stale_handles).await?;
    let current = join_syncs(current_handles).await?;
    assert_eq!(stale.len() + current.len(), CONCURRENT_SYNCS);
    for result in &stale {
        assert!(matches!(result, Err(PolicyError::Conflict)));
    }
    for result in &current {
        assert_public_state(result, "current concurrent accept", "eligible");
    }
    let key = only_new_key(&db.super_pool, &before).await?;
    assert_eq!(
        payload_contains(&db.super_pool, &key, DIGEST_STALE).await?,
        0
    );
    let expected = i64::try_from(CONCURRENT_SYNCS / 2).expect("sync count fits");
    assert_eq!(evidence_count(&db.super_pool, &key).await?, expected);
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert!(rows.iter().all(|row| row.product_access == "allowed"));
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    assert!(port.commands().iter().all(|command| {
        command.product_access == ProductAccessDecision::Allowed
            && command.required_consent == RequiredConsentDecision::Satisfied
            && command.lifecycle == PolicyLifecycle::Active
    }));
    Ok(())
}

async fn one_hundred_concurrent_identical_operation_ids(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-concurrent-operation");
    let id = operation_id();
    let mut handles = Vec::with_capacity(CONCURRENT_SYNCS);
    for _ in 0..CONCURRENT_SYNCS {
        handles.push(spawn_sync(&runtime, &who, Some((id.clone(), accept_v1()))));
    }
    let results = join_syncs(handles).await?;
    assert_eq!(results.len(), CONCURRENT_SYNCS);
    for result in &results {
        assert_public_state(result, "identical operation id", "eligible");
    }
    let key = only_new_key(&db.super_pool, &before).await?;
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].applied);
    assert_eq!(port.commands().len(), 1);
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    Ok(())
}

async fn exact_retry_after_document_change_does_not_replay_stale_grant(
    db: &Database,
) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([Script::Fail, Script::Created]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-document-change");
    let id = operation_id();
    let failed = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert!(matches!(failed, Err(PolicyError::Unavailable)));
    let key = only_new_key(&db.super_pool, &before).await?;
    publish_terms_v2(&db.super_pool).await?;
    let recovered = sync_one(&runtime, &who, Some((&id, accept_v1()))).await;
    assert_public_state(
        &recovered,
        "retry after document change",
        "consent_required",
    );
    assert_eq!(evidence_count(&db.super_pool, &key).await?, 1);
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].applied);
    assert!(rows[0].superseded);
    assert!(rows[1].applied);
    assert_eq!(rows[1].required_consent, "unsatisfied");
    let commands = port.commands();
    assert_eq!(commands.len(), 2);
    assert_eq!(
        commands[0].required_consent,
        RequiredConsentDecision::Satisfied
    );
    assert_ne!(
        commands[1].required_consent,
        RequiredConsentDecision::Satisfied
    );
    assert_ne!(commands[0].policy_version, commands[1].policy_version);
    assert_eq!(commands[1].lifecycle, PolicyLifecycle::Active);
    Ok(())
}

async fn admin(db: &Database, command: AdminCommand) -> Result<serde_json::Value> {
    administer(&db.admin_pool, SECRET.to_vec(), OPERATOR, command)
        .await
        .map_err(db_err)
}

async fn grant_and_revoke_propagate_within_300s(db: &Database) -> Result<()> {
    let finite_before = known_keys(&db.super_pool).await?;
    admin(
        db,
        AdminCommand::Grant {
            uid: "uid-finite-grant".to_owned(),
            start: "2020-01-01T00:00:00Z".to_owned(),
            end: Some("2030-01-01T00:00:00Z".to_owned()),
            reason: "fixture finite grant".to_owned(),
        },
    )
    .await?;
    let finite_key = only_new_key(&db.super_pool, &finite_before).await?;
    let finite = entitlements(&db.super_pool, &finite_key).await?;
    assert_eq!(finite.len(), 1);
    assert_eq!(finite[0].status, "granted");
    let expected_end: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM timestamptz '2030-01-01T00:00:00Z')*1000000)::bigint",
    )
    .fetch_one(&db.super_pool)
    .await
    .map_err(db_err)?;
    assert_eq!(finite[0].ends_at, Some(expected_end));
    let explicit_span = expected_end - finite[0].starts_at;
    assert_ne!(explicit_span, MAX_PROPAGATION_MICROS);

    admin(
        db,
        AdminCommand::BetaEnd {
            end: "2020-01-01T00:00:00Z".to_owned(),
            reason: "fixture cutoff".to_owned(),
        },
    )
    .await?;
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-propagation");
    let denied = sync_one(&runtime, &who, Some((&operation_id(), accept_v2()))).await;
    assert_public_state(
        &denied,
        "after cutoff without grant",
        "subscription_required",
    );
    let key = only_new_key(&db.super_pool, &before).await?;

    let granted_at = Instant::now();
    admin(
        db,
        AdminCommand::Grant {
            uid: "uid-propagation".to_owned(),
            start: "2020-01-01T00:00:00Z".to_owned(),
            end: None,
            reason: "fixture indefinite grant".to_owned(),
        },
    )
    .await?;
    let eligible = sync_one(&runtime, &who, None).await;
    assert_public_state(&eligible, "grant propagation", "eligible");
    assert!(granted_at.elapsed() < Duration::from_secs(300));
    let granted_rows = entitlements(&db.super_pool, &key).await?;
    assert_eq!(granted_rows.len(), 1);
    assert_eq!(granted_rows[0].status, "granted");
    assert_eq!(granted_rows[0].ends_at, None);

    let revoked_at = Instant::now();
    admin(
        db,
        AdminCommand::Revoke {
            uid: "uid-propagation".to_owned(),
            reason: "fixture revoke".to_owned(),
        },
    )
    .await?;
    let revoked = sync_one(&runtime, &who, None).await;
    assert_public_state(&revoked, "revoke propagation", "subscription_required");
    assert!(revoked_at.elapsed() < Duration::from_secs(300));

    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_no_stale_grant_after_revoke(&rows);
    assert_eq!(
        rows.last().expect("latest decision").product_access,
        "denied"
    );
    assert!(rows.last().expect("latest decision").applied);
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    let history = entitlements(&db.super_pool, &key).await?;
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, "granted");
    assert_eq!(history[0].ends_at, None);
    assert_eq!(history[1].status, "revoked");
    for command in port.commands() {
        assert_command_contract(&command);
    }
    assert!(
        port.commands()
            .iter()
            .any(|command| command.product_access == ProductAccessDecision::Denied)
    );
    Ok(())
}

async fn concurrent_revoke_never_applies_a_stale_grant(db: &Database) -> Result<()> {
    let before = known_keys(&db.super_pool).await?;
    let port = PortScript::new([]);
    let runtime = runtime_for(&db.runtime_pool, Arc::clone(&port))?;
    let who = principal("uid-concurrent-revoke");
    admin(
        db,
        AdminCommand::Grant {
            uid: "uid-concurrent-revoke".to_owned(),
            start: "2020-01-01T00:00:00Z".to_owned(),
            end: None,
            reason: "fixture indefinite grant".to_owned(),
        },
    )
    .await?;
    let established = sync_one(&runtime, &who, Some((&operation_id(), accept_v2()))).await;
    assert_public_state(&established, "entitled sync", "eligible");
    let key = only_new_key(&db.super_pool, &before).await?;

    let mut handles = Vec::with_capacity(CONCURRENT_SYNCS);
    for _ in 0..CONCURRENT_SYNCS {
        handles.push(spawn_sync(&runtime, &who, None));
    }
    let admin_pool = db.admin_pool.clone();
    let revoke = tokio::spawn(async move {
        administer(
            &admin_pool,
            SECRET.to_vec(),
            OPERATOR,
            AdminCommand::Revoke {
                uid: "uid-concurrent-revoke".to_owned(),
                reason: "fixture concurrent revoke".to_owned(),
            },
        )
        .await
    });
    let results = join_syncs(handles).await?;
    let revoke_result = revoke.await.context("revoke task panicked")?;
    revoke_result.map_err(db_err)?;
    assert_eq!(results.len(), CONCURRENT_SYNCS);
    for result in &results {
        let state = expect_ok(result, "sync during revoke").state;
        assert!(
            state == "eligible" || state == "subscription_required",
            "concurrent sync returned {state}"
        );
    }
    let final_sync = sync_one(&runtime, &who, None).await;
    assert_public_state(
        &final_sync,
        "sync after concurrent revoke",
        "subscription_required",
    );
    let rows = decisions(&db.super_pool, &key).await?;
    assert_ordered_history(&rows);
    assert_no_stale_grant_after_revoke(&rows);
    assert_eq!(rows.last().expect("latest").product_access, "denied");
    assert_eq!(stale_apply_count(&db.super_pool, &key).await?, 0);
    assert!(port.commands().iter().all(|command| {
        command.lifecycle == PolicyLifecycle::Active && command.adult_evidence.is_none()
    }));
    Ok(())
}

fn shows_required_documents(state: &PolicyState) -> bool {
    let mut terms = false;
    let mut privacy = false;
    for document in &state.documents {
        if document.purpose == PURPOSE_TERMS {
            terms = true;
        }
        if document.purpose == PURPOSE_PRIVACY {
            privacy = true;
        }
    }
    terms && privacy
}

fn percentile(samples: &mut [Duration], percent: u8) -> Duration {
    assert!(!samples.is_empty(), "latency sample set is empty");
    samples.sort_unstable();
    let rank = (usize::from(percent) * samples.len()).div_ceil(100);
    samples[rank.saturating_sub(1)]
}

struct CapacitySamples {
    display: Vec<Duration>,
    sync: Vec<Duration>,
}

async fn capacity_session(
    runtime: AccountPolicyRuntime,
    index: usize,
    origin: Instant,
) -> Result<CapacitySamples> {
    let who = principal(&format!("uid-capacity-{index}"));
    let operation = operation_id();
    let mutation = accept_v1();
    let mut display = Vec::new();
    let mut sync = Vec::new();
    let mut accepted = false;
    while origin.elapsed() < CAPACITY_WINDOW {
        let started = Instant::now();
        let displayed = runtime.synchronize(&who, None).await.map_err(db_err)?;
        display.push(started.elapsed());
        if !shows_required_documents(&displayed) {
            bail!("requirements display omitted a required document");
        }
        let expected = if accepted {
            "eligible"
        } else {
            "consent_required"
        };
        if displayed.state != expected {
            bail!("requirements display state was {}", displayed.state);
        }
        let started = Instant::now();
        let synced = runtime
            .synchronize(&who, Some((&operation, mutation.clone())))
            .await
            .map_err(db_err)?;
        sync.push(started.elapsed());
        if synced.state != "eligible" || !shows_required_documents(&synced) {
            bail!("synchronization did not finish eligible with requirements");
        }
        accepted = true;
        tokio::time::sleep(CAPACITY_PACE).await;
    }
    Ok(CapacitySamples { display, sync })
}

async fn capacity_port_fault(runtime: AccountPolicyRuntime) -> Result<()> {
    let who = principal("uid-capacity-fault");
    let operation = operation_id();
    let first = runtime
        .synchronize(&who, Some((&operation, accept_v1())))
        .await;
    if !matches!(first, Err(PolicyError::Unavailable)) {
        bail!("port fault must fail closed");
    }
    let recovered = runtime
        .synchronize(&who, Some((&operation, accept_v1())))
        .await
        .map_err(db_err)?;
    if recovered.state != "eligible" || !shows_required_documents(&recovered) {
        bail!("synchronization after the port fault must recover to eligible");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn twenty_five_sessions_over_five_minutes_meet_display_and_sync_gates() -> Result<()> {
    let _serial = HEAVY_TEST_LOCK.lock().await;
    let env = PgEnv::start().await?;
    let db = env.database().await?;
    let runtime = runtime_for(&db.runtime_pool, PortScript::new([]))?;
    let mut warmup = Vec::with_capacity(CAPACITY_SESSIONS);
    for index in 0..CAPACITY_SESSIONS {
        let session = runtime.clone();
        warmup.push(tokio::spawn(async move {
            let who = principal(&format!("uid-capacity-{index}"));
            session.synchronize(&who, None).await.map_err(db_err)
        }));
    }
    for handle in warmup {
        let state = handle.await.context("capacity warmup panicked")??;
        if state.state != "consent_required" || !shows_required_documents(&state) {
            bail!("warmup requirements display was not consent_required");
        }
    }

    let origin = Instant::now();
    let fault = tokio::spawn(capacity_port_fault(runtime_for(
        &db.runtime_pool,
        PortScript::new([Script::Fail]),
    )?));
    let mut sessions = Vec::with_capacity(CAPACITY_SESSIONS);
    for index in 0..CAPACITY_SESSIONS {
        let session = runtime.clone();
        sessions.push(tokio::spawn(capacity_session(session, index, origin)));
    }
    let mut display = Vec::new();
    let mut sync = Vec::new();
    for handle in sessions {
        let samples = handle.await.context("capacity session panicked")??;
        display.extend(samples.display);
        sync.extend(samples.sync);
    }
    fault.await.context("capacity fault task panicked")??;
    let elapsed = origin.elapsed();
    if elapsed < CAPACITY_WINDOW {
        bail!("capacity window ended before five minutes");
    }
    let display_p95 = percentile(&mut display, 95);
    let sync_p99 = percentile(&mut sync, 99);
    println!(
        "sc-005 sessions={CAPACITY_SESSIONS} window_ms={} display_n={} display_p95_ms={} sync_n={} sync_p99_ms={} fault=recovered",
        elapsed.as_millis(),
        display.len(),
        display_p95.as_millis(),
        sync.len(),
        sync_p99.as_millis(),
    );
    assert!(
        display_p95 < CAPACITY_LATENCY_GATE,
        "requirements display p95 {}ms exceeds 2000ms",
        display_p95.as_millis()
    );
    assert!(
        sync_p99 < CAPACITY_LATENCY_GATE,
        "synchronization p99 {}ms exceeds 2000ms",
        sync_p99.as_millis()
    );
    drop(env);
    Ok(())
}
