//! Isolated-process authentication and consent.
//!
//! Design test 14, authentication half. One isolated process, with its own
//! database and operation-digest secret, keeps verified email required and
//! insufficient by itself. Consent is recorded only for the exact current
//! version and digest. An issuer mismatch and a missing bearer are rejected.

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

const PROCESS_FLAG: &str = "LEWO_STAND_AUTH_PROCESS";
const ISOLATED_HMAC: [u8; 32] = [0x42; 32];
const ISOLATED_CONTEXT: &str = "lewo-test";
const ISOLATED_PROJECT: &str = "lewo-test";
const PRODUCTION_ISSUER: &str = "https://securetoken.google.com/lewo-prod";
const ISOLATED_ISSUER: &str = "https://securetoken.google.com/lewo-test";
const VERIFIED_SUBJECT: &str = "synthetic-stand-auth-verified";
const UNVERIFIED_SUBJECT: &str = "synthetic-stand-auth-unverified";
const PRODUCTION_TERMS: &str = "https://lewo.app/legal/terms";
const PRODUCTION_PRIVACY: &str = "https://lewo.app/legal/privacy";
const TEST_TERMS: &str = "https://test.lewo.app/legal/terms";
const TEST_PRIVACY: &str = "https://test.lewo.app/legal/privacy";
const TERMS_VERSION: &str = "test-draft-terms-1";
const PRIVACY_VERSION: &str = "test-draft-privacy-1";
const PRODUCTION_TERMS_VERSION: &str = "terms-v1";
const PRODUCTION_PRIVACY_VERSION: &str = "privacy-v1";
const DIGEST_PRODUCTION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_TERMS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const DIGEST_PRIVACY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const DIGEST_WRONG: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const OP_WRONG_DIGEST: &str = "00000000-0000-4000-8000-0000000000a1";
const OP_WRONG_VERSION: &str = "00000000-0000-4000-8000-0000000000a2";
const OP_EXACT: &str = "00000000-0000-4000-8000-0000000000a3";
const OP_UNVERIFIED: &str = "00000000-0000-4000-8000-0000000000a4";
const OP_MISSING: &str = "00000000-0000-4000-8000-0000000000a5";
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
        RequestCorrelationId::new("00000000-0000-4000-8000-000000000010".to_owned())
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
            "lewo-isolated-stand-auth-{nanos}-{}",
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

struct ConsentAttempt<'a> {
    operation_id: &'a str,
    terms_version: &'a str,
    terms_digest: &'a str,
    privacy_version: &'a str,
    privacy_digest: &'a str,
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

fn bearer(issuer: &str, project_id: &str, subject: &str, email_verified: bool) -> Result<String> {
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some(SIGNING_KEY_ID.to_owned());
    let claims = serde_json::json!({
        "iss": issuer,
        "aud": project_id,
        "sub": subject,
        "exp": TOKEN_NOW_SECONDS + 3_600,
        "iat": TOKEN_NOW_SECONDS,
        "auth_time": TOKEN_NOW_SECONDS,
        "email_verified": email_verified,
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
        .arg("isolated_stand_auth_requires_verified_email_and_exact_consent")
        .env(PROCESS_FLAG, "1")
        .env("LEWO_DOCUMENT_ORIGIN_CONTEXT", ISOLATED_CONTEXT)
        .env("LEWO_FIREBASE_PROJECT_ID", ISOLATED_PROJECT)
        .env("LEWO_FIREBASE_ISSUER_URL", ISOLATED_ISSUER)
        .env("LEWO_DATABASE_ACCOUNT_POLICY_URL", &config.database_url)
        .env("LEWO_KEY_OPERATION_DIGEST_HMAC_PATH", &config.hmac_path)
        .env("LEWO_STAND_AUTH_READY_FILE", &config.ready_path)
        .env_remove("LEWO_GUIDED_AUTH_COMPOSITION")
        .env_remove("LEWO_GUIDED_TEST_BEARER")
        .env_remove("LEWO_GUIDED_TEST_ISSUER")
        .env_remove("LEWO_GUIDED_TEST_SUBJECT")
        .env_remove("RUST_LOG")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr));
    command
        .spawn()
        .map_err(|_| anyhow::anyhow!("stand process did not start"))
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

struct DocumentSeed<'a> {
    purpose: &'a str,
    version: &'a str,
    digest: &'a str,
    effective_at: i64,
    source: &'a str,
    approved: bool,
    operator_id: &'a str,
    reason: &'a str,
}

async fn insert_document(pool: &PgPool, document: DocumentSeed<'_>) -> Result<()> {
    sqlx::query(
        "INSERT INTO account_policy.documents(
            purpose, version, digest, effective_at, locale, source, applicability,
            required, approved, controller, contact, operator_id, reason
         ) VALUES ($1,$2,$3,$4,'en',$5,'all',true,$6,'fixture-controller','fixture-contact',$7,$8)",
    )
    .bind(document.purpose)
    .bind(document.version)
    .bind(document.digest)
    .bind(document.effective_at)
    .bind(document.source)
    .bind(document.approved)
    .bind(document.operator_id)
    .bind(document.reason)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(db_err)
}

async fn seed(pool: &PgPool) -> Result<()> {
    let rows = [
        (
            "terms",
            TERMS_VERSION,
            DIGEST_TERMS,
            10_i64,
            TEST_TERMS,
            true,
            "fixture:approved-as-test-only",
            "approved-as-test-only; not production legal approval",
        ),
        (
            "privacy",
            PRIVACY_VERSION,
            DIGEST_PRIVACY,
            10,
            TEST_PRIVACY,
            true,
            "fixture:approved-as-test-only",
            "approved-as-test-only; not production legal approval",
        ),
        (
            "terms",
            PRODUCTION_TERMS_VERSION,
            DIGEST_PRODUCTION,
            20,
            PRODUCTION_TERMS,
            true,
            "fixture-operator",
            "nonproduction fixture; not legal approval",
        ),
        (
            "privacy",
            PRODUCTION_PRIVACY_VERSION,
            DIGEST_PRODUCTION,
            20,
            PRODUCTION_PRIVACY,
            true,
            "fixture-operator",
            "nonproduction fixture; not legal approval",
        ),
    ];
    for (purpose, version, digest, effective_at, source, approved, operator_id, reason) in rows {
        insert_document(
            pool,
            DocumentSeed {
                purpose,
                version,
                digest,
                effective_at,
                source,
                approved,
                operator_id,
                reason,
            },
        )
        .await?;
    }
    Ok(())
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

async fn evidence_count(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM account_policy.evidence_events")
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

async fn evidence_payloads(pool: &PgPool) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT payload::text AS payload FROM account_policy.evidence_events ORDER BY revision",
    )
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let mut payloads = Vec::with_capacity(rows.len());
    for row in rows {
        let text: String = row.try_get("payload").map_err(db_err)?;
        payloads.push(serde_json::from_str(&text).map_err(db_err)?);
    }
    Ok(payloads)
}

fn accept_body(attempt: &ConsentAttempt<'_>) -> Value {
    serde_json::json!({
        "operationId": attempt.operation_id,
        "documents": [
            {
                "purpose": "terms",
                "version": attempt.terms_version,
                "digest": attempt.terms_digest
            },
            {
                "purpose": "privacy",
                "version": attempt.privacy_version,
                "digest": attempt.privacy_digest
            }
        ],
        "adultConfirmed": true
    })
}

fn current_attempt(operation_id: &str) -> ConsentAttempt<'_> {
    ConsentAttempt {
        operation_id,
        terms_version: TERMS_VERSION,
        terms_digest: DIGEST_TERMS,
        privacy_version: PRIVACY_VERSION,
        privacy_digest: DIGEST_PRIVACY,
    }
}

async fn exchange(
    address: &str,
    post: bool,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<(u16, Value)> {
    let client = TestHttpClient::new(&format!("http://{address}"))
        .map_err(|_| anyhow::anyhow!("account-policy client could not be created"))?;
    let url = format!("http://{address}{path}");
    let mut request = if post {
        client.client().post(url)
    } else {
        client.client().get(url)
    };
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = tokio::time::timeout(Duration::from_secs(10), request.send())
        .await
        .map_err(|_| anyhow::anyhow!("account-policy process timed out"))?
        .map_err(|_| anyhow::anyhow!("account-policy process request failed"))?;
    let status = response.status().as_u16();
    let bytes = response
        .bytes()
        .await
        .map_err(|_| anyhow::anyhow!("account-policy process response was unreadable"))?;
    if let Some(token) = token
        && bytes
            .windows(token.len())
            .any(|window| window == token.as_bytes())
    {
        bail!("account-policy response echoed the bearer");
    }
    let body = serde_json::from_slice(&bytes).map_err(db_err)?;
    Ok((status, body))
}

fn shows_current_documents(body: &Value) -> bool {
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
    terms["version"] == TERMS_VERSION
        && terms["digest"] == DIGEST_TERMS
        && terms["source"] == TEST_TERMS
        && privacy["version"] == PRIVACY_VERSION
        && privacy["digest"] == DIGEST_PRIVACY
        && privacy["source"] == TEST_PRIVACY
        && !body.to_string().contains("https://lewo.app")
}

fn is_consent_required(body: &Value, email_verified: bool) -> bool {
    body["state"] == "consent_required"
        && body["emailVerified"].as_bool() == Some(email_verified)
        && shows_current_documents(body)
}

fn is_eligible(body: &Value) -> bool {
    body["state"] == "eligible"
        && body["emailVerified"].as_bool() == Some(true)
        && shows_current_documents(body)
}

fn is_rejected(body: &Value, code: &str) -> bool {
    let rendered = body.to_string();
    body["code"] == code
        && !rendered.contains(VERIFIED_SUBJECT)
        && !rendered.contains(UNVERIFIED_SUBJECT)
        && !rendered.contains(PRODUCTION_ISSUER)
        && !rendered.contains(ISOLATED_ISSUER)
        && !rendered.contains("postgres://")
}

fn binds_exact_current(payload: &Value) -> bool {
    let Some(documents) = payload["documents"].as_array() else {
        return false;
    };
    payload["kind"] == "accept"
        && documents.len() == 2
        && documents.iter().any(|document| {
            document["purpose"] == "terms"
                && document["version"] == TERMS_VERSION
                && document["digest"] == DIGEST_TERMS
        })
        && documents.iter().any(|document| {
            document["purpose"] == "privacy"
                && document["version"] == PRIVACY_VERSION
                && document["digest"] == DIGEST_PRIVACY
        })
        && !payload.to_string().contains(DIGEST_WRONG)
        && !payload.to_string().contains(PRODUCTION_TERMS_VERSION)
}

async fn read_policy(address: &str, token: &str) -> Result<(u16, Value)> {
    exchange(address, false, "/api/v1/account-policy", Some(token), None).await
}

async fn post_consent(
    address: &str,
    token: Option<&str>,
    attempt: &ConsentAttempt<'_>,
) -> Result<(u16, Value)> {
    let body = accept_body(attempt);
    exchange(
        address,
        true,
        "/api/v1/account-policy/accept",
        token,
        Some(&body),
    )
    .await
}

async fn run_stand_process() -> Result<()> {
    let ready_path = std::env::var("LEWO_STAND_AUTH_READY_FILE")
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
async fn isolated_stand_auth_requires_verified_email_and_exact_consent() -> Result<()> {
    if std::env::var_os(PROCESS_FLAG).is_some() {
        return run_stand_process().await;
    }

    let env = PostgresTestEnv::start().await.map_err(db_err)?;
    let database = env
        .create_isolated_database("stand_auth")
        .await
        .map_err(db_err)?;
    let pool = database.connect_pool().await.map_err(db_err)?;
    migrate(&pool).await?;
    seed(&pool).await?;

    let scratch = ScratchDir::create();
    let hmac_path = scratch.path().join("isolated-operation-digest.hmac");
    write_hmac(&hmac_path, &ISOLATED_HMAC)?;
    let config = ProcessConfig {
        database_url: database.database_url(),
        hmac_path,
        ready_path: scratch.path().join("isolated.ready"),
        log_path: scratch.path().join("isolated.log"),
    };
    let process = start_process(&config).await?;
    let address = process.address.as_str();
    let verified = bearer(ISOLATED_ISSUER, ISOLATED_PROJECT, VERIFIED_SUBJECT, true)?;
    let unverified = bearer(ISOLATED_ISSUER, ISOLATED_PROJECT, UNVERIFIED_SUBJECT, false)?;
    let mismatched = bearer(PRODUCTION_ISSUER, ISOLATED_PROJECT, VERIFIED_SUBJECT, true)?;

    let (status, body) = exchange(address, false, "/api/v1/account-policy", None, None).await?;
    if status != 401 || !is_rejected(&body, "authentication_required") {
        bail!("missing bearer must be rejected");
    }
    let missing_accept = current_attempt(OP_MISSING);
    let (status, body) = post_consent(address, None, &missing_accept).await?;
    if status != 401 || !is_rejected(&body, "authentication_required") {
        bail!("missing bearer must not record consent");
    }
    if evidence_count(&pool).await? != 0 {
        bail!("rejected authentication must not record consent");
    }

    let (status, body) = read_policy(address, &mismatched).await?;
    if status != 401 || !is_rejected(&body, "invalid_token") {
        bail!("issuer mismatch must be rejected");
    }
    if evidence_count(&pool).await? != 0 {
        bail!("issuer mismatch must not record consent");
    }

    let (status, body) = read_policy(address, &verified).await?;
    if status != 200 || !is_consent_required(&body, true) {
        bail!("verified email alone must stay consent_required");
    }

    let wrong_digest = ConsentAttempt {
        operation_id: OP_WRONG_DIGEST,
        terms_version: TERMS_VERSION,
        terms_digest: DIGEST_WRONG,
        privacy_version: PRIVACY_VERSION,
        privacy_digest: DIGEST_WRONG,
    };
    let (status, body) = post_consent(address, Some(&verified), &wrong_digest).await?;
    if status != 409 || !is_rejected(&body, "operation_conflict") {
        bail!("consent must reject a digest that is not current");
    }
    let wrong_version = ConsentAttempt {
        operation_id: OP_WRONG_VERSION,
        terms_version: PRODUCTION_TERMS_VERSION,
        terms_digest: DIGEST_PRODUCTION,
        privacy_version: PRODUCTION_PRIVACY_VERSION,
        privacy_digest: DIGEST_PRODUCTION,
    };
    let (status, body) = post_consent(address, Some(&verified), &wrong_version).await?;
    if status != 409 || !is_rejected(&body, "operation_conflict") {
        bail!("consent must reject a version that is not current");
    }
    let (status, body) = read_policy(address, &verified).await?;
    if status != 200 || !is_consent_required(&body, true) {
        bail!("rejected consent must leave verified email insufficient");
    }
    if evidence_count(&pool).await? != 0 {
        bail!("inexact consent must not be stored");
    }

    let exact = current_attempt(OP_EXACT);
    let (status, body) = post_consent(address, Some(&verified), &exact).await?;
    if status != 200 || !is_eligible(&body) {
        bail!("exact current version and digest must satisfy consent");
    }
    let (status, body) = read_policy(address, &verified).await?;
    if status != 200 || !is_eligible(&body) {
        bail!("exact consent must remain eligible on a later read");
    }
    let payloads = evidence_payloads(&pool).await?;
    if payloads.len() != 1 || !binds_exact_current(&payloads[0]) {
        bail!("stored consent must bind the exact current version and digest");
    }

    let (status, body) = read_policy(address, &unverified).await?;
    if status != 200 || !is_consent_required(&body, false) {
        bail!("an unverified email must stay consent_required before consent");
    }
    let unverified_exact = current_attempt(OP_UNVERIFIED);
    let (status, body) = post_consent(address, Some(&unverified), &unverified_exact).await?;
    if status != 200 || !is_consent_required(&body, false) {
        bail!("verified email must stay required after exact consent");
    }
    let payloads = evidence_payloads(&pool).await?;
    if payloads.len() != 2 || !payloads.iter().all(binds_exact_current) {
        bail!("unverified exact consent must be stored without granting eligibility");
    }

    let log = redacted_log(&config.log_path);
    if log.contains("postgres://")
        || log.contains("postgresql://")
        || log.contains("Bearer ")
        || log.contains(VERIFIED_SUBJECT)
        || log.contains(UNVERIFIED_SUBJECT)
    {
        bail!("stand process log included connection, bearer, or subject material");
    }
    Ok(())
}
