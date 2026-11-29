//! T002 registry, migration, and admin-issuer boundary.
//!
//! Ephemeral PostgreSQL only. Failures are redacted before they become assertion text.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use account_policy::application::admin::parse;
use account_policy::application::document_origin::{
    DocumentOriginBinding, ISOLATED_FIREBASE_ISSUER, ISOLATED_SOURCE_PATTERN,
    PRODUCTION_SOURCE_PATTERN,
};
use account_policy::application::{PolicyError, PolicyState};
use account_policy::interface::{AccountPolicyRuntime, administer_with_binding};
use anyhow::{Result, bail};
use async_trait::async_trait;
use identity_access::application::ports::{
    ExternalIdentity, ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult, VerifiedExternalPrincipal,
};
use shared_kernel::ServerInstant;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};
use url::Url;

const PG_IMAGE_TAG: &str =
    "19.0@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e";
const READY_TIMEOUT: Duration = Duration::from_secs(90);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SECRET: [u8; 32] = [0x3c; 32];
const SUBJECT: &str = "synthetic-subject";
const OPERATOR: &str = "operator-fixture";
const PRODUCTION_TERMS: &str = "https://lewo.app/legal/terms";
const PRODUCTION_PRIVACY: &str = "https://lewo.app/legal/privacy";
const TEST_TERMS: &str = "https://test.lewo.app/legal/terms";
const TEST_PRIVACY: &str = "https://test.lewo.app/legal/privacy";
const DIGEST_PRODUCTION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_TERMS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const DIGEST_PRIVACY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

struct PgEnv {
    container: ContainerAsync<Postgres>,
    admin_url: Url,
}

impl Drop for PgEnv {
    fn drop(&mut self) {
        let _ = self.container.id();
    }
}

struct Created;

#[async_trait]
impl ProvisionPolicyPrincipal for Created {
    async fn provision(
        &self,
        _command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        Ok(ProvisionPolicyPrincipalResult::Created)
    }
}

impl PgEnv {
    async fn start() -> Result<Self> {
        let image = Postgres::default()
            .with_user("lewo_test")
            .with_password("lewo_test")
            .with_db_name("postgres")
            .with_tag(PG_IMAGE_TAG)
            .with_cmd(["-c", "fsync=off", "-c", "max_connections=50"]);
        let container = image.start().await.map_err(db_err)?;
        let host = container.get_host().await.map_err(db_err)?.to_string();
        let port = container.get_host_port_ipv4(5432).await.map_err(db_err)?;
        let connect_host = if host == "localhost" || host == "127.0.0.1" {
            "127.0.0.1"
        } else {
            host.as_str()
        };
        let mut admin_url = Url::parse("postgres://localhost/postgres").map_err(db_err)?;
        admin_url
            .set_username("lewo_test")
            .map_err(|()| anyhow::anyhow!("set user"))?;
        admin_url
            .set_password(Some("lewo_test"))
            .map_err(|()| anyhow::anyhow!("set password"))?;
        admin_url.set_host(Some(connect_host)).map_err(db_err)?;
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
                    Ok(version) if version.contains("PostgreSQL 19.0") => return Ok(()),
                    Ok(_) => bail!("expected PostgreSQL 19.0"),
                    Err(error) => last = redact(&error.to_string()),
                },
                Err(error) => last = redact(&format!("{error:#}")),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        bail!("PostgreSQL 19.0 was not ready: {last}");
    }

    async fn database(&self) -> Result<PgPool> {
        let name = format!("ap_origin_{}", unique_suffix());
        let admin = connect(&self.admin_url, 2).await?;
        exec(&admin, &format!("CREATE DATABASE \"{name}\"")).await?;
        let mut url = self.admin_url.clone();
        url.set_path(&format!("/{name}"));
        let pool = connect(&url, 4).await?;
        apply_versions(&pool, |_| true).await?;
        Ok(pool)
    }
}

fn unique_suffix() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| format!("{:x}", elapsed.as_nanos()))
        .unwrap_or_else(|_| "0".into())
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
    if redacted.len() > 400 {
        redacted.truncate(400);
    }
    redacted
}

fn db_err(error: impl ToString) -> anyhow::Error {
    anyhow::anyhow!(redact(&error.to_string()))
}

async fn connect(url: &Url, max_connections: u32) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect(url.as_str())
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

async fn apply_versions(pool: &PgPool, keep: impl Fn(i64) -> bool) -> Result<()> {
    let mut migrations = Vec::new();
    for migrator in [
        sqlx::migrate!("../../migrations/identity_access"),
        sqlx::migrate!("../../migrations/language_profile"),
        sqlx::migrate!("../../migrations/onboarding"),
        sqlx::migrate!("../../migrations/_roles"),
        sqlx::migrate!("../../migrations/account_policy"),
    ] {
        migrations.extend(
            migrator
                .migrations
                .iter()
                .filter(|migration| keep(migration.version))
                .cloned(),
        );
    }
    migrations.sort();
    let mut migrator = sqlx::migrate::Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator.run(pool).await.map_err(db_err)
}

struct DocumentFixture<'a> {
    purpose: &'a str,
    version: &'a str,
    digest: &'a str,
    effective_at: i64,
    source: &'a str,
    approved: bool,
    controller: &'a str,
    contact: &'a str,
    operator_id: &'a str,
    reason: &'a str,
}

async fn insert_document(pool: &PgPool, document: DocumentFixture<'_>) -> Result<()> {
    sqlx::query(
        "INSERT INTO account_policy.documents(
            purpose, version, digest, effective_at, locale, source, applicability,
            required, approved, controller, contact, operator_id, reason
         ) VALUES ($1,$2,$3,$4,'en',$5,'all',true,$6,$7,$8,$9,$10)",
    )
    .bind(document.purpose)
    .bind(document.version)
    .bind(document.digest)
    .bind(document.effective_at)
    .bind(document.source)
    .bind(document.approved)
    .bind(document.controller)
    .bind(document.contact)
    .bind(document.operator_id)
    .bind(document.reason)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(db_err)
}

fn principal_for(issuer: &str) -> VerifiedExternalPrincipal {
    let identity = ExternalIdentity::synthetic_for_tests(issuer.to_owned(), SUBJECT.to_owned())
        .expect("bounded synthetic identity");
    let at = ServerInstant::from_unix_micros(1);
    VerifiedExternalPrincipal::synthetic_for_tests(identity, at, at, true)
}

async fn sync(pool: &PgPool, binding: DocumentOriginBinding) -> Result<PolicyState> {
    let runtime = AccountPolicyRuntime::with_document_origin(
        pool.clone(),
        SECRET.to_vec(),
        Arc::new(Created),
        binding,
    )
    .map_err(db_err)?;
    runtime
        .synchronize(&principal_for(binding.admin_issuer()), None)
        .await
        .map_err(db_err)
}

fn sources_of(state: &PolicyState) -> Vec<&str> {
    state
        .documents
        .iter()
        .map(|document| document.source.as_str())
        .collect()
}

fn production_fixture<'a>(
    purpose: &'a str,
    version: &'a str,
    effective_at: i64,
    source: &'a str,
    approved: bool,
) -> DocumentFixture<'a> {
    DocumentFixture {
        purpose,
        version,
        digest: DIGEST_PRODUCTION,
        effective_at,
        source,
        approved,
        controller: "fixture-controller",
        contact: "fixture-contact",
        operator_id: "fixture-operator",
        reason: "nonproduction fixture; not legal approval",
    }
}

fn approved_test_fixture<'a>(
    purpose: &'a str,
    version: &'a str,
    digest: &'a str,
    effective_at: i64,
    source: &'a str,
) -> DocumentFixture<'a> {
    DocumentFixture {
        purpose,
        version,
        digest,
        effective_at,
        source,
        approved: true,
        controller: "test-only-controller",
        contact: "test-only-contact",
        operator_id: "fixture:approved-as-test-only",
        reason: "approved-as-test-only; not production legal approval",
    }
}

async fn insert_production_pair(pool: &PgPool, terms_at: i64, privacy_at: i64) -> Result<()> {
    insert_document(
        pool,
        production_fixture("terms", "terms-v1", terms_at, PRODUCTION_TERMS, true),
    )
    .await?;
    insert_document(
        pool,
        production_fixture(
            "privacy",
            "privacy-v1",
            privacy_at,
            PRODUCTION_PRIVACY,
            true,
        ),
    )
    .await
}

async fn insert_test_pair(pool: &PgPool) -> Result<()> {
    insert_document(
        pool,
        approved_test_fixture("terms", "test-draft-terms-1", DIGEST_TERMS, 10, TEST_TERMS),
    )
    .await?;
    insert_document(
        pool,
        approved_test_fixture(
            "privacy",
            "test-draft-privacy-1",
            DIGEST_PRIVACY,
            10,
            TEST_PRIVACY,
        ),
    )
    .await
}

#[tokio::test]
async fn production_selection_ignores_later_test_origin() -> Result<()> {
    let env = PgEnv::start().await?;
    let pool = env.database().await?;
    insert_production_pair(&pool, 1, 1).await?;
    insert_document(
        &pool,
        approved_test_fixture("terms", "later-test-terms", DIGEST_TERMS, 2, TEST_TERMS),
    )
    .await?;
    let selected = sync(&pool, DocumentOriginBinding::production()).await?;
    let terms = selected
        .documents
        .iter()
        .find(|document| document.purpose == "terms")
        .expect("production terms");
    assert_eq!(terms.source, PRODUCTION_TERMS);
    assert_eq!(terms.version, "terms-v1");
    assert!(
        sources_of(&selected)
            .iter()
            .all(|source| source.starts_with("https://lewo.app/"))
    );
    assert!(
        !sources_of(&selected)
            .iter()
            .any(|source| source.contains("test.lewo.app"))
    );

    exec(&pool, "DELETE FROM account_policy.documents").await?;
    insert_test_pair(&pool).await?;
    let lone = sync(&pool, DocumentOriginBinding::production()).await?;
    assert!(lone.documents.is_empty());
    Ok(())
}

#[tokio::test]
async fn isolated_selection_ignores_production_origin() -> Result<()> {
    let env = PgEnv::start().await?;
    let pool = env.database().await?;
    insert_test_pair(&pool).await?;
    let isolated = sync(&pool, document_origin_for_isolated()).await?;
    assert_eq!(isolated.documents.len(), 2);
    assert!(
        sources_of(&isolated)
            .iter()
            .all(|source| { source == &TEST_TERMS || source == &TEST_PRIVACY })
    );
    let production = sync(&pool, DocumentOriginBinding::production()).await?;
    assert!(production.documents.is_empty());

    exec(&pool, "DELETE FROM account_policy.documents").await?;
    insert_production_pair(&pool, 20, 20).await?;
    let ignored = sync(&pool, document_origin_for_isolated()).await?;
    assert!(ignored.documents.is_empty());
    assert_eq!(
        document_origin_for_isolated().source_pattern(),
        ISOLATED_SOURCE_PATTERN
    );
    assert_ne!(
        DocumentOriginBinding::production().source_pattern(),
        ISOLATED_SOURCE_PATTERN
    );
    assert_eq!(
        DocumentOriginBinding::production().source_pattern(),
        PRODUCTION_SOURCE_PATTERN
    );
    Ok(())
}

fn document_origin_for_isolated() -> DocumentOriginBinding {
    account_policy::application::document_origin::document_origin_binding(
        account_policy::application::document_origin::DocumentOriginInputs {
            context: Some("lewo-test"),
            project_id: Some("lewo-test"),
            issuer: Some(ISOLATED_FIREBASE_ISSUER),
            guided_auth_composition: None,
        },
    )
    .expect("isolated binding")
}

#[tokio::test]
async fn admin_issuer_follows_binding_only() -> Result<()> {
    let env = PgEnv::start().await?;
    let pool = env.database().await?;
    let suffix = unique_suffix();
    let login = format!("ap_ad_{suffix}");
    let password = format!("pw_{suffix}");
    exec(
        &pool,
        &format!(
            "CREATE ROLE {login} LOGIN PASSWORD '{password}' IN ROLE lewo_account_policy_admin"
        ),
    )
    .await?;
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .map_err(db_err)?;
    exec(
        &pool,
        &format!("GRANT CONNECT ON DATABASE \"{name}\" TO {login}"),
    )
    .await?;
    let mut url = env.admin_url.clone();
    url.set_path(&format!("/{name}"));
    url.set_username(&login)
        .map_err(|()| anyhow::anyhow!("user"))?;
    url.set_password(Some(&password))
        .map_err(|()| anyhow::anyhow!("password"))?;
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(CONNECT_TIMEOUT)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET search_path TO account_policy, pg_catalog")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(url.as_str())
        .await
        .map_err(db_err)?;

    let grant = || {
        parse(&[
            "grant".into(),
            "--firebase-uid".into(),
            SUBJECT.into(),
            "--starts-at".into(),
            "2026-01-01T00:00:00Z".into(),
            "--indefinite".into(),
            "--reason".into(),
            "fixture".into(),
        ])
        .expect("grant")
    };
    administer_with_binding(
        &admin,
        SECRET.to_vec(),
        OPERATOR,
        DocumentOriginBinding::production(),
        grant(),
    )
    .await
    .map_err(db_err)?;
    administer_with_binding(
        &admin,
        SECRET.to_vec(),
        OPERATOR,
        document_origin_for_isolated(),
        grant(),
    )
    .await
    .map_err(db_err)?;
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT principal_key FROM account_policy.entitlement_revisions ORDER BY revision",
    )
    .fetch_all(&pool)
    .await
    .map_err(db_err)?;
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0], keys[1]);
    assert!(keys.iter().all(|key| !key.contains(SUBJECT)));
    assert_eq!(
        document_origin_for_isolated().admin_issuer(),
        ISOLATED_FIREBASE_ISSUER
    );
    assert_eq!(
        DocumentOriginBinding::production().admin_issuer(),
        "https://securetoken.google.com/lewo-prod"
    );

    let error = parse(&[
        "status".into(),
        "--firebase-uid".into(),
        SUBJECT.into(),
        "--issuer".into(),
        ISOLATED_FIREBASE_ISSUER.into(),
    ])
    .expect_err("issuer flag");
    let rendered = format!("{error:?} {error}");
    assert!(matches!(error, PolicyError::InvalidRequest));
    assert!(!rendered.contains(SUBJECT));
    assert!(!rendered.contains("securetoken"));
    let status =
        parse(&["status".into(), "--firebase-uid".into(), SUBJECT.into()]).expect("status");
    let debug = format!("{status:?}");
    assert!(debug.contains("REDACTED"));
    assert!(!debug.contains(SUBJECT));
    Ok(())
}

#[tokio::test]
async fn migration_5003_allows_test_origin_without_seed_or_approval() -> Result<()> {
    let sql = include_str!("../../../migrations/account_policy/5003_test_document_origin.sql");
    assert!(sql.contains(PRODUCTION_SOURCE_PATTERN));
    assert!(sql.contains(ISOLATED_SOURCE_PATTERN));
    let lower = sql.to_ascii_lowercase();
    assert!(!lower.contains("insert into account_policy.documents"));
    assert!(!lower.contains("update"));
    assert!(!lower.contains("www."));

    let env = PgEnv::start().await?;
    let name = format!("ap_mig_{}", unique_suffix());
    let admin = connect(&env.admin_url, 2).await?;
    exec(&admin, &format!("CREATE DATABASE \"{name}\"")).await?;
    let mut url = env.admin_url.clone();
    url.set_path(&format!("/{name}"));
    let pool = connect(&url, 4).await?;
    apply_versions(&pool, |version| version < 5003).await?;
    insert_document(
        &pool,
        production_fixture("terms", "preexisting-terms", 1, PRODUCTION_TERMS, false),
    )
    .await?;
    apply_versions(&pool, |_| true).await?;
    let (source, approved): (String, bool) = sqlx::query_as(
        "SELECT source, approved FROM account_policy.documents WHERE version = 'preexisting-terms'",
    )
    .fetch_one(&pool)
    .await
    .map_err(db_err)?;
    assert_eq!(source, PRODUCTION_TERMS);
    assert!(!approved);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM account_policy.documents")
        .fetch_one(&pool)
        .await
        .map_err(db_err)?;
    assert_eq!(count, 1);
    apply_versions(&pool, |_| true).await?;
    let ledger: i64 =
        sqlx::query_scalar("SELECT count(*) FROM public._sqlx_migrations WHERE version = 5003")
            .fetch_one(&pool)
            .await
            .map_err(db_err)?;
    assert_eq!(ledger, 1);

    let rejected = [
        "http://test.lewo.app/legal/terms",
        "https://www.test.lewo.app/legal/terms",
        "https://test.lewo.app.evil/legal/terms",
        "https://user@test.lewo.app/legal/terms",
        "https://test.lewo.app:443/legal/terms",
        "https://test.lewo.app/legal/terms?x=1",
        "https://test.lewo.app/legal/terms#frag",
        "https://test.lewo.app/legal/ter ms",
    ];
    for (index, source) in rejected.iter().enumerate() {
        let version = format!("rejected-{index}");
        let inserted = insert_document(
            &pool,
            DocumentFixture {
                purpose: "privacy",
                version: &version,
                digest: DIGEST_PRIVACY,
                effective_at: 100 + index as i64,
                source,
                approved: false,
                controller: "fixture-controller",
                contact: "fixture-contact",
                operator_id: "fixture-operator",
                reason: "nonproduction fixture; not legal approval",
            },
        )
        .await;
        assert!(inserted.is_err(), "check accepted rejected source {index}");
    }
    insert_production_pair(&pool, 3, 3).await?;
    insert_document(
        &pool,
        approved_test_fixture("terms", "test-draft-terms-1", DIGEST_TERMS, 4, TEST_TERMS),
    )
    .await?;
    let selected = sync(&pool, DocumentOriginBinding::production()).await?;
    assert!(
        sources_of(&selected)
            .iter()
            .all(|source| source.starts_with("https://lewo.app/"))
    );
    assert!(
        !sources_of(&selected)
            .iter()
            .any(|source| source.contains("test.lewo.app"))
    );

    sqlx::query(
        "UPDATE public._sqlx_migrations SET checksum = decode(repeat('ab', 48), 'hex') WHERE version = 5003",
    )
    .execute(&pool)
    .await
    .map_err(db_err)?;
    let rerun = apply_versions(&pool, |_| true).await;
    assert!(rerun.is_err(), "checksum mismatch must fail closed");
    let still: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM account_policy.documents WHERE version = 'preexisting-terms' AND approved = false",
    )
    .fetch_one(&pool)
    .await
    .map_err(db_err)?;
    assert_eq!(still, 1);
    Ok(())
}
