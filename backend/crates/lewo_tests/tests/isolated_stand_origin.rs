//! Two operating-system processes with distinct databases and HMAC secrets.
//!
//! Design test 14, registry half. The parent starts one production-context
//! process and one isolated process. Each process reads its own startup
//! configuration, loads its own operation-digest HMAC file, and serves the
//! account-policy registry. The isolated registry accepts only the
//! approved-as-test-only pair, production only the `lewo.app` pair, neither
//! reports the other's documents, and no production-origin row becomes
//! approved.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use account_policy::application::document_origin::{DocumentOriginInputs, document_origin_binding};
use account_policy::interface::AccountPolicyRuntime;
use anyhow::{Result, bail};
use api_runtime::config::load_hmac_secret_bytes;
use api_runtime::http::routes::account_policy::routes;
use api_runtime::http::{
    CorrelationIdProvider, ExternalAuthState, RequestCorrelationId, require_external_auth,
};
use async_trait::async_trait;
use axum::middleware;
use identity_access::application::ports::{
    ExternalTokenVerifier, ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult,
};
use identity_access::interface::firebase_verifier::test_support::{
    CertificateHttpResponse, CertificateHttpSource, CertificateHttpSourceError,
    FixedCertificateRefreshJitter, build_firebase_verifier_with_dependencies,
};
use identity_access::interface::firebase_verifier::{
    FIREBASE_CERTIFICATES_URL, FirebaseVerifierSettings,
};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use test_support::{FixedClock, PostgresTestEnv, TestHttpClient};
use tokio::net::TcpListener;

const PROCESS_FLAG: &str = "LEWO_STAND_ORIGIN_PROCESS";
const PRODUCTION_HMAC: [u8; 32] = [0x41; 32];
const ISOLATED_HMAC: [u8; 32] = [0x42; 32];
const PRODUCTION_CONTEXT: &str = "lewo-prod";
const ISOLATED_CONTEXT: &str = "lewo-test";
const PRODUCTION_PROJECT: &str = "lewo-prod";
const ISOLATED_PROJECT: &str = "lewo-test";
const PRODUCTION_ISSUER: &str = "https://securetoken.google.com/lewo-prod";
const ISOLATED_ISSUER: &str = "https://securetoken.google.com/lewo-test";
const SUBJECT: &str = "synthetic-stand-subject";
const PRODUCTION_TERMS: &str = "https://lewo.app/legal/terms";
const PRODUCTION_PRIVACY: &str = "https://lewo.app/legal/privacy";
const TEST_TERMS: &str = "https://test.lewo.app/legal/terms";
const TEST_PRIVACY: &str = "https://test.lewo.app/legal/privacy";
const DIGEST_PRODUCTION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_UNAPPROVED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DIGEST_TERMS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const DIGEST_PRIVACY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const TOKEN_NOW_SECONDS: u64 = 1_800_000_000;
const TOKEN_NOW_MICROS: i64 = 1_800_000_000_000_000;
const SIGNING_KEY_ID: &str = "synthetic-key-a";
const TEST_PRIVATE_KEY: &str =
    include_str!("../../../dependency-probes/fixtures/jwt/private_pkcs8.pem");
const TEST_CERTIFICATE: &str = include_str!("../../../dependency-probes/fixtures/jwt/cert.pem");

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

#[derive(Debug)]
struct StandCorrelation;

impl CorrelationIdProvider for StandCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new("00000000-0000-4000-8000-000000000014".to_owned())
            .expect("fixed correlation")
    }
}

struct ProcessCertificates;

impl fmt::Debug for ProcessCertificates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProcessCertificates(REDACTED)")
    }
}

#[async_trait]
impl CertificateHttpSource for ProcessCertificates {
    async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError> {
        let body = serde_json::to_vec(&serde_json::json!({
            SIGNING_KEY_ID: TEST_CERTIFICATE,
        }))
        .map_err(|_| CertificateHttpSourceError::InvalidResponse)?;
        Ok(CertificateHttpResponse::new(
            200,
            Some("public, max-age=3600".to_owned()),
            Some("0".to_owned()),
            body,
        ))
    }
}

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn create() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "lewo-isolated-stand-origin-{nanos}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("scratch directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct ProcessConfig {
    context: &'static str,
    project_id: &'static str,
    issuer: &'static str,
    database_url: String,
    hmac_path: PathBuf,
    ready_path: PathBuf,
    log_path: PathBuf,
}

struct StandProcess {
    child: Child,
    address: String,
}

impl Drop for StandProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct DocumentRow<'a> {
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

struct ExpectedPair {
    terms_version: &'static str,
    terms_digest: &'static str,
    terms_source: &'static str,
    privacy_version: &'static str,
    privacy_digest: &'static str,
    privacy_source: &'static str,
}

fn redact(text: &str) -> String {
    let mut redacted = test_support::redact_secrets(text);
    for marker in ["postgres://", "postgresql://"] {
        while let Some(start) = redacted.find(marker) {
            let end = redacted[start..]
                .find(char::is_whitespace)
                .map(|offset| start + offset)
                .unwrap_or(redacted.len());
            redacted.replace_range(start..end, "[REDACTED_URL]");
        }
    }
    if redacted.len() > 400 {
        redacted.truncate(400);
    }
    redacted
}

fn redacted_log(path: &Path) -> String {
    std::fs::read_to_string(path).map_or_else(|_| String::new(), |text| redact(&text))
}

fn db_err(error: impl ToString) -> anyhow::Error {
    anyhow::anyhow!(redact(&error.to_string()))
}

fn bearer(issuer: &str, project_id: &str, subject: &str) -> Result<String> {
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some(SIGNING_KEY_ID.to_owned());
    let claims = serde_json::json!({
        "iss": issuer,
        "aud": project_id,
        "sub": subject,
        "exp": TOKEN_NOW_SECONDS + 3_600,
        "iat": TOKEN_NOW_SECONDS,
        "auth_time": TOKEN_NOW_SECONDS,
        "email_verified": true,
    });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY.as_bytes())
        .map_err(|_| anyhow::anyhow!("synthetic signing key is unavailable"))?;
    jsonwebtoken::encode(&header, &claims, &key)
        .map_err(|_| anyhow::anyhow!("synthetic bearer could not be signed"))
}

fn spawn_process(config: &ProcessConfig) -> Result<Child> {
    let log = std::fs::File::create(&config.log_path)
        .map_err(|_| anyhow::anyhow!("stand process log could not be created"))?;
    let stderr = log
        .try_clone()
        .map_err(|_| anyhow::anyhow!("stand process log could not be created"))?;
    let executable = std::env::current_exe()
        .map_err(|_| anyhow::anyhow!("stand test executable is unavailable"))?;
    let mut command = Command::new(executable);
    command
        .arg("--exact")
        .arg("isolated_stand_origin_keeps_each_registry_on_its_own_pair")
        .env(PROCESS_FLAG, "1")
        .env("LEWO_DOCUMENT_ORIGIN_CONTEXT", config.context)
        .env("LEWO_FIREBASE_PROJECT_ID", config.project_id)
        .env("LEWO_FIREBASE_ISSUER_URL", config.issuer)
        .env("LEWO_DATABASE_ACCOUNT_POLICY_URL", &config.database_url)
        .env("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH", &config.hmac_path)
        .env("LEWO_STAND_ORIGIN_READY_FILE", &config.ready_path)
        .env_remove("LEWO_GUIDED_AUTH_COMPOSITION")
        .env_remove("LEWO_GUIDED_TEST_BEARER")
        .env_remove("LEWO_GUIDED_TEST_ISSUER")
        .env_remove("LEWO_GUIDED_TEST_SUBJECT")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr));
    command
        .spawn()
        .map_err(|_| anyhow::anyhow!("stand process did not start"))
}

async fn wait_until(deadline: tokio::time::Instant, child: &mut Child) -> Result<Option<i32>> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status.code().unwrap_or(-1))),
            Ok(None) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok(None) => return Ok(None),
            Err(_) => bail!("stand process status is unavailable"),
        }
    }
}

async fn assert_unreadable_secret_refuses_start(config: &ProcessConfig) -> Result<()> {
    let mut child = spawn_process(config)?;
    let exit = wait_until(
        tokio::time::Instant::now() + Duration::from_secs(30),
        &mut child,
    )
    .await?;
    let log = redacted_log(&config.log_path);
    if config.ready_path.exists() {
        let _ = child.kill();
        bail!("unreadable key material must not publish a listener");
    }
    match exit {
        Some(code) if code != 0 => {}
        Some(_) => bail!("unreadable key material must fail process start\n{log}"),
        None => {
            let _ = child.kill();
            bail!("unreadable key material left the process running\n{log}");
        }
    }
    if log.contains("postgres://") || log.contains("postgresql://") || log.contains("Bearer ") {
        bail!("stand process log included connection or bearer material");
    }
    Ok(())
}

fn published_address(path: &Path) -> Result<String> {
    let address = std::fs::read_to_string(path)
        .map_err(|_| anyhow::anyhow!("stand process did not publish a listener"))?;
    let address = address.trim();
    if !address.starts_with("127.0.0.1:") || address.contains('/') {
        bail!("stand process published an unexpected listener");
    }
    Ok(address.to_owned())
}

async fn start_process(config: &ProcessConfig) -> Result<StandProcess> {
    let mut child = spawn_process(config)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if config.ready_path.is_file() {
            let address = published_address(&config.ready_path)?;
            return Ok(StandProcess { child, address });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                bail!(
                    "stand process exited {} before listening\n{}",
                    status.code().unwrap_or(-1),
                    redacted_log(&config.log_path)
                );
            }
            Ok(None) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok(None) => {
                bail!(
                    "stand process did not listen\n{}",
                    redacted_log(&config.log_path)
                );
            }
            Err(_) => bail!("stand process status is unavailable"),
        }
    }
}

async fn migrate(pool: &PgPool) -> Result<()> {
    api_runtime::composition::migrate::reviewed_migrator()
        .map_err(db_err)?
        .run(pool)
        .await
        .map_err(db_err)
}

async fn insert_document(pool: &PgPool, document: DocumentRow<'_>) -> Result<()> {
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

async fn seed(pool: &PgPool) -> Result<()> {
    let unapproved = (
        "fixture-controller",
        "fixture-contact",
        "fixture-operator",
        "nonproduction fixture; not legal approval",
    );
    let approved_test = (
        "test-only-controller",
        "test-only-contact",
        "fixture:approved-as-test-only",
        "approved-as-test-only; not production legal approval",
    );
    for (purpose, version, digest, effective_at, source, approved, attribution) in [
        (
            "terms",
            "terms-unapproved",
            DIGEST_UNAPPROVED,
            1,
            PRODUCTION_TERMS,
            false,
            unapproved,
        ),
        (
            "privacy",
            "privacy-unapproved",
            DIGEST_UNAPPROVED,
            1,
            PRODUCTION_PRIVACY,
            false,
            unapproved,
        ),
        (
            "terms",
            "test-draft-terms-1",
            DIGEST_TERMS,
            10,
            TEST_TERMS,
            true,
            approved_test,
        ),
        (
            "privacy",
            "test-draft-privacy-1",
            DIGEST_PRIVACY,
            10,
            TEST_PRIVACY,
            true,
            approved_test,
        ),
        (
            "terms",
            "terms-v1",
            DIGEST_PRODUCTION,
            20,
            PRODUCTION_TERMS,
            true,
            unapproved,
        ),
        (
            "privacy",
            "privacy-v1",
            DIGEST_PRODUCTION,
            20,
            PRODUCTION_PRIVACY,
            true,
            unapproved,
        ),
    ] {
        insert_document(
            pool,
            DocumentRow {
                purpose,
                version,
                digest,
                effective_at,
                source,
                approved,
                controller: attribution.0,
                contact: attribution.1,
                operator_id: attribution.2,
                reason: attribution.3,
            },
        )
        .await?;
    }
    Ok(())
}

async fn delete_versions(pool: &PgPool, versions: &[&str]) -> Result<()> {
    for version in versions {
        sqlx::query("DELETE FROM account_policy.documents WHERE version = $1")
            .bind(version)
            .execute(pool)
            .await
            .map_err(db_err)?;
    }
    Ok(())
}

async fn production_origin_approvals(pool: &PgPool) -> Result<Vec<(String, bool)>> {
    let rows = sqlx::query(
        "SELECT version, approved
           FROM account_policy.documents
          WHERE source ~ '^https://lewo[.]app/'
          ORDER BY version",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut approvals = Vec::with_capacity(rows.len());
    for row in rows {
        approvals.push((
            row.try_get("version").map_err(db_err)?,
            row.try_get("approved").map_err(db_err)?,
        ));
    }
    Ok(approvals)
}

async fn unapproved_production_stays_unapproved(pool: &PgPool) -> Result<()> {
    let approved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM account_policy.documents
          WHERE version IN ('terms-unapproved', 'privacy-unapproved')
            AND approved",
    )
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    if approved != 0 {
        bail!("unapproved production-origin rows became approved");
    }
    Ok(())
}

async fn principal_key(pool: &PgPool) -> Result<String> {
    sqlx::query_scalar(
        "SELECT principal_key
           FROM account_policy.decision_revisions
          ORDER BY revision DESC
          LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .map_err(db_err)
}

async fn report(address: &str, token: &str) -> Result<Value> {
    let client = TestHttpClient::new(&format!("http://{address}"))
        .map_err(|_| anyhow::anyhow!("account-policy client could not be created"))?;
    let response = tokio::time::timeout(Duration::from_secs(10), async {
        client
            .client()
            .get(format!("http://{address}/api/v1/account-policy"))
            .bearer_auth(token)
            .send()
            .await
    })
    .await
    .map_err(|_| anyhow::anyhow!("account-policy process timed out"))?
    .map_err(|_| anyhow::anyhow!("account-policy process request failed"))?;
    let status = response.status().as_u16();
    let body = response
        .bytes()
        .await
        .map_err(|_| anyhow::anyhow!("account-policy process response was unreadable"))?;
    if status != 200 {
        bail!("account-policy process returned HTTP {status}");
    }
    serde_json::from_slice(&body).map_err(db_err)
}

fn accepts_pair(body: &Value, expected: &ExpectedPair) -> bool {
    let Some(documents) = body["documents"].as_array() else {
        return false;
    };
    if documents.len() != 2 {
        return false;
    }
    let Some(terms) = documents
        .iter()
        .find(|document| document["purpose"] == "terms")
    else {
        return false;
    };
    let Some(privacy) = documents
        .iter()
        .find(|document| document["purpose"] == "privacy")
    else {
        return false;
    };
    terms["version"] == expected.terms_version
        && terms["digest"] == expected.terms_digest
        && terms["source"] == expected.terms_source
        && privacy["version"] == expected.privacy_version
        && privacy["digest"] == expected.privacy_digest
        && privacy["source"] == expected.privacy_source
}

fn omits_origin(body: &Value, forbidden: &str) -> bool {
    let rendered = body.to_string();
    !rendered.contains(forbidden) && !rendered.contains("postgres://")
}

fn registry_rejects(body: &Value, forbidden: &str) -> bool {
    body["documents"]
        .as_array()
        .is_some_and(|documents| documents.is_empty())
        && body["state"] == "policy_unavailable"
        && omits_origin(body, forbidden)
}

fn write_hmac(path: &Path, bytes: &[u8; 32]) -> Result<()> {
    std::fs::write(path, bytes).map_err(|_| anyhow::anyhow!("hmac file could not be written"))?;
    let loaded =
        std::fs::read(path).map_err(|_| anyhow::anyhow!("hmac file could not be read back"))?;
    if loaded.len() != 32 || loaded.as_slice() != bytes {
        bail!("hmac file did not keep the 32-byte secret");
    }
    Ok(())
}

async fn run_stand_process() -> Result<()> {
    let ready_path = std::env::var("LEWO_STAND_ORIGIN_READY_FILE")
        .map_err(|_| anyhow::anyhow!("stand process is missing its ready path"))?;
    let context = std::env::var("LEWO_DOCUMENT_ORIGIN_CONTEXT").ok();
    let project_id = std::env::var("LEWO_FIREBASE_PROJECT_ID").ok();
    let issuer = std::env::var("LEWO_FIREBASE_ISSUER_URL").ok();
    let guided = std::env::var("LEWO_GUIDED_AUTH_COMPOSITION").ok();
    let binding = document_origin_binding(DocumentOriginInputs {
        context: context.as_deref(),
        project_id: project_id.as_deref(),
        issuer: issuer.as_deref(),
        guided_auth_composition: guided.as_deref(),
    })
    .map_err(|_| anyhow::anyhow!("stand process document origin was rejected"))?;
    let hmac_path = std::env::var("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH")
        .map_err(|_| anyhow::anyhow!("stand process is missing its operation-digest path"))?;
    let secret = load_hmac_secret_bytes(Path::new(&hmac_path))
        .map_err(|_| anyhow::anyhow!("stand process key material is unavailable"))?;
    let database_url = std::env::var("LEWO_DATABASE_ACCOUNT_POLICY_URL")
        .map_err(|_| anyhow::anyhow!("stand process is missing its account-policy database"))?;
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await
        .map_err(|_| anyhow::anyhow!("stand process database is unavailable"))?;
    let runtime =
        AccountPolicyRuntime::with_document_origin(pool, secret, Arc::new(Created), binding)
            .map_err(|_| anyhow::anyhow!("stand process account-policy runtime was rejected"))?;
    let project_id = project_id
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("stand process is missing its firebase project"))?;
    let issuer = issuer
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("stand process is missing its firebase issuer"))?;
    let settings =
        FirebaseVerifierSettings::new(project_id, issuer, FIREBASE_CERTIFICATES_URL.to_owned())
            .map_err(|_| anyhow::anyhow!("stand process firebase settings were rejected"))?;
    let clock = Arc::new(FixedClock::from_unix_micros(TOKEN_NOW_MICROS));
    let jitter = Arc::new(
        FixedCertificateRefreshJitter::new(0)
            .map_err(|_| anyhow::anyhow!("stand process firebase verifier was rejected"))?,
    );
    let verifier = build_firebase_verifier_with_dependencies(
        settings,
        Arc::new(ProcessCertificates),
        clock,
        jitter,
    )
    .map_err(|_| anyhow::anyhow!("stand process firebase verifier was rejected"))?;
    let verifier: Arc<dyn ExternalTokenVerifier> = verifier;
    let auth = ExternalAuthState::new(verifier, Arc::new(StandCorrelation));
    let app = routes(runtime).layer(middleware::from_fn_with_state(auth, require_external_auth));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| anyhow::anyhow!("stand process listener failed"))?;
    let address = listener
        .local_addr()
        .map_err(|_| anyhow::anyhow!("stand process listener failed"))?;
    std::fs::write(&ready_path, format!("{address}\n"))
        .map_err(|_| anyhow::anyhow!("stand process could not publish its listener"))?;
    axum::serve(listener, app)
        .await
        .map_err(|_| anyhow::anyhow!("stand process http server failed"))?;
    Ok(())
}

#[tokio::test]
async fn isolated_stand_origin_keeps_each_registry_on_its_own_pair() -> Result<()> {
    if std::env::var_os(PROCESS_FLAG).is_some() {
        return run_stand_process().await;
    }

    let env = PostgresTestEnv::start().await.map_err(db_err)?;
    let production_db = env
        .create_isolated_database("stand_prod")
        .await
        .map_err(db_err)?;
    let isolated_db = env
        .create_isolated_database("stand_iso")
        .await
        .map_err(db_err)?;
    assert_ne!(
        production_db.name(),
        isolated_db.name(),
        "production and isolated processes require distinct databases"
    );
    let production_pool = production_db.connect_pool().await.map_err(db_err)?;
    let isolated_pool = isolated_db.connect_pool().await.map_err(db_err)?;
    migrate(&production_pool).await?;
    migrate(&isolated_pool).await?;
    seed(&production_pool).await?;
    seed(&isolated_pool).await?;

    let scratch = ScratchDir::create();
    let production_hmac = scratch.path().join("production-operation-digest.hmac");
    let isolated_hmac = scratch.path().join("isolated-operation-digest.hmac");
    write_hmac(&production_hmac, &PRODUCTION_HMAC)?;
    write_hmac(&isolated_hmac, &ISOLATED_HMAC)?;
    let production_secret = std::fs::read(&production_hmac)
        .map_err(|_| anyhow::anyhow!("production hmac file is unreadable"))?;
    let isolated_secret = std::fs::read(&isolated_hmac)
        .map_err(|_| anyhow::anyhow!("isolated hmac file is unreadable"))?;
    assert!(
        production_secret.len() == 32
            && isolated_secret.len() == 32
            && production_secret != isolated_secret
            && production_hmac != isolated_hmac,
        "production and isolated processes require distinct HMAC files"
    );

    let missing_hmac = scratch.path().join("missing-operation-digest.hmac");
    assert_unreadable_secret_refuses_start(&ProcessConfig {
        context: PRODUCTION_CONTEXT,
        project_id: PRODUCTION_PROJECT,
        issuer: PRODUCTION_ISSUER,
        database_url: production_db.database_url(),
        hmac_path: missing_hmac,
        ready_path: scratch.path().join("missing.ready"),
        log_path: scratch.path().join("missing.log"),
    })
    .await?;

    let production = start_process(&ProcessConfig {
        context: PRODUCTION_CONTEXT,
        project_id: PRODUCTION_PROJECT,
        issuer: PRODUCTION_ISSUER,
        database_url: production_db.database_url(),
        hmac_path: production_hmac,
        ready_path: scratch.path().join("production.ready"),
        log_path: scratch.path().join("production.log"),
    })
    .await?;
    let isolated = start_process(&ProcessConfig {
        context: ISOLATED_CONTEXT,
        project_id: ISOLATED_PROJECT,
        issuer: ISOLATED_ISSUER,
        database_url: isolated_db.database_url(),
        hmac_path: isolated_hmac,
        ready_path: scratch.path().join("isolated.ready"),
        log_path: scratch.path().join("isolated.log"),
    })
    .await?;
    let production_pid = production.child.id();
    let isolated_pid = isolated.child.id();
    assert_ne!(production_pid, std::process::id());
    assert_ne!(isolated_pid, std::process::id());
    assert_ne!(production_pid, isolated_pid);
    assert_ne!(production.address, isolated.address);

    let production_before = production_origin_approvals(&production_pool).await?;
    let isolated_before = production_origin_approvals(&isolated_pool).await?;
    let production_token = bearer(PRODUCTION_ISSUER, PRODUCTION_PROJECT, SUBJECT)?;
    let isolated_token = bearer(ISOLATED_ISSUER, ISOLATED_PROJECT, SUBJECT)?;
    let production_body = report(&production.address, &production_token).await?;
    let isolated_body = report(&isolated.address, &isolated_token).await?;
    assert!(
        accepts_pair(
            &production_body,
            &ExpectedPair {
                terms_version: "terms-v1",
                terms_digest: DIGEST_PRODUCTION,
                terms_source: PRODUCTION_TERMS,
                privacy_version: "privacy-v1",
                privacy_digest: DIGEST_PRODUCTION,
                privacy_source: PRODUCTION_PRIVACY,
            },
        ) && omits_origin(&production_body, "test.lewo.app"),
        "production registry must accept only the lewo.app pair"
    );
    assert!(
        accepts_pair(
            &isolated_body,
            &ExpectedPair {
                terms_version: "test-draft-terms-1",
                terms_digest: DIGEST_TERMS,
                terms_source: TEST_TERMS,
                privacy_version: "test-draft-privacy-1",
                privacy_digest: DIGEST_PRIVACY,
                privacy_source: TEST_PRIVACY,
            },
        ) && omits_origin(&isolated_body, "https://lewo.app"),
        "isolated registry must accept only the approved-as-test-only pair"
    );

    let production_key = principal_key(&production_pool).await?;
    let isolated_key = principal_key(&isolated_pool).await?;
    assert!(
        production_key.starts_with("ap1:")
            && isolated_key.starts_with("ap1:")
            && production_key != isolated_key,
        "distinct process secrets and issuers must produce distinct principal keys"
    );
    let production_after = production_origin_approvals(&production_pool).await?;
    let isolated_after = production_origin_approvals(&isolated_pool).await?;
    assert_eq!(
        production_before, production_after,
        "production-origin approval flags must stay unchanged"
    );
    assert_eq!(
        isolated_before, isolated_after,
        "the isolated process must not approve a production-origin row"
    );

    delete_versions(&production_pool, &["terms-v1", "privacy-v1"]).await?;
    delete_versions(
        &isolated_pool,
        &["test-draft-terms-1", "test-draft-privacy-1"],
    )
    .await?;
    let production_rejected = registry_rejects(
        &report(&production.address, &production_token).await?,
        "test.lewo.app",
    );
    let isolated_rejected = registry_rejects(
        &report(&isolated.address, &isolated_token).await?,
        "https://lewo.app",
    );
    assert!(
        production_rejected,
        "production registry must not accept the test-origin pair"
    );
    assert!(
        isolated_rejected,
        "isolated registry must not accept the production-origin pair"
    );
    unapproved_production_stays_unapproved(&production_pool).await?;
    unapproved_production_stays_unapproved(&isolated_pool).await?;
    let production_log = redacted_log(&scratch.path().join("production.log"));
    let isolated_log = redacted_log(&scratch.path().join("isolated.log"));
    if production_log.contains("postgres://")
        || isolated_log.contains("postgres://")
        || production_log.contains("Bearer ")
        || isolated_log.contains("Bearer ")
    {
        bail!("stand process log included connection or bearer material");
    }
    Ok(())
}
