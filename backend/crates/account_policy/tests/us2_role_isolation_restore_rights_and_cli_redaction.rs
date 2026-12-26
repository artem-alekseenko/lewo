//! US2 role isolation, foreign SQL denial, own-schema restore/rights, and CLI redaction.
//!
//! Covers the runtime/admin/migration privilege matrix, denial of foreign-schema SQL,
//! isolated `account_policy` backup/restore with two-owner export/erase, and captured
//! admin CLI/log output (FR-008, FR-009, FR-014, FR-016, SC-004).
//!
//! Production sources must not contain foreign schema-qualified SQL. Statements in this
//! test probe that denial and are not product queries.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use account_policy::application::PolicyError;
use account_policy::application::admin::parse;
use account_policy::application::rights::{
    CleanupRetentionCommand, DeletionCleanupOutcome, PolicyDataRights,
};
use account_policy::interface::{administer, cleanup_retention, data_rights};
use anyhow::{Context, Result, bail};
use shared_kernel::{ServerClock, ServerInstant};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};
use url::Url;

/// Same PostgreSQL 19.0 pin as `test_support::postgres::PG_IMAGE_TAG`.
const PG_IMAGE_TAG: &str =
    "19.0@sha256:f8f9045d6c44914ba11f543c384de341695e210d2af440c6b82a409de20a80c6";
const READY_TIMEOUT: Duration = Duration::from_secs(90);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const DUMP_PATH: &str = "/tmp/account_policy_restore.sql";

const OWNER_A: &str = "ap1:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OWNER_B: &str = "ap1:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DISPOSABLE: &str = "ap1:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const SECRET_A: &str = "hmac-secret-bytes";
const SECRET_B: &str = "other-secret";
const TOKEN: &str = "secret-token-value";
const UID: &str = "private-firebase-uid";
const EMAIL: &str = "owner@example.test";
const PASSWORD: &str = "password-reset-token";
const KEY_MATERIAL: &str = "hmac-key-material-value";
const OPERATOR_A: &str = "operator-a";
const OPERATOR_B: &str = "operator-b";
const REASON_A: &str = "reason-for-owner-a";
const REASON_B: &str = "reason-for-owner-b";
const CLI_OPERATOR: &str = "operator-cli";
const ONE_DAY_MICROS: i64 = 86_400 * 1_000_000;
const CLEANUP_NOW_MICROS: i64 = 1_800_000_000_000_000;

const FOREIGN_SCHEMAS: [&str; 3] = ["identity_access", "language_profile", "onboarding"];
const OWNED_TABLES: [&str; 6] = [
    "beta_revisions",
    "documents",
    "evidence_events",
    "entitlement_revisions",
    "decision_revisions",
    "application_attempts",
];
const TABLE_VERBS: [&str; 5] = ["SELECT", "INSERT", "UPDATE", "DELETE", "TRUNCATE"];

const SENSITIVE: [&str; 7] = [
    UID,
    EMAIL,
    TOKEN,
    PASSWORD,
    KEY_MATERIAL,
    SECRET_A,
    SECRET_B,
];

struct PgEnv {
    container: ContainerAsync<Postgres>,
    admin_url: Url,
}

struct IsolatedDb {
    name: String,
    url: String,
}

struct CapabilityLogins {
    runtime_login: String,
    runtime_url: String,
    admin_url: String,
    migration_url: String,
    identity_url: String,
    profile_url: String,
    onboarding_url: String,
}

struct FixedClock(i64);

impl ServerClock for FixedClock {
    fn now(&self) -> ServerInstant {
        ServerInstant::from_unix_micros(self.0)
    }
}

struct ForeignProbe {
    label: &'static str,
    select_sql: &'static str,
    insert_sql: &'static str,
    update_sql: &'static str,
    delete_sql: &'static str,
}

fn foreign_probes() -> [ForeignProbe; 3] {
    [
        ForeignProbe {
            label: "identity_access",
            select_sql: "SELECT 1 FROM identity_access.product_users LIMIT 1",
            insert_sql: "INSERT INTO identity_access.product_users(product_user_id, created_at)
                         VALUES ('19191919-1111-1111-1111-111111111111'::uuid, now())",
            update_sql: "UPDATE identity_access.product_users SET created_at = created_at WHERE false",
            delete_sql: "DELETE FROM identity_access.product_users WHERE false",
        },
        ForeignProbe {
            label: "language_profile",
            select_sql: "SELECT 1 FROM language_profile.language_profiles LIMIT 1",
            insert_sql: "INSERT INTO language_profile.language_profiles(
                             product_user_id, account_binding_id, active_language_set_id,
                             active_version, updated_at)
                         VALUES ('19191919-2222-2222-2222-222222222222'::uuid,
                                 'a4000000-0000-4000-8000-000000000001'::uuid, NULL, 0, now())",
            update_sql: "UPDATE language_profile.language_profiles SET updated_at = updated_at WHERE false",
            delete_sql: "DELETE FROM language_profile.language_profiles WHERE false",
        },
        ForeignProbe {
            label: "onboarding",
            select_sql: "SELECT 1 FROM onboarding.onboarding_sessions LIMIT 1",
            insert_sql: "INSERT INTO onboarding.onboarding_sessions(
                             onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
                         VALUES ('19191919-3333-3333-3333-333333333333'::uuid,
                                 '19191919-4444-4444-4444-444444444444'::uuid,
                                 '19191919-5555-5555-5555-555555555555'::uuid,
                                 'open', now(), now() + interval '1 day')",
            update_sql: "UPDATE onboarding.onboarding_sessions SET status = status WHERE false",
            delete_sql: "DELETE FROM onboarding.onboarding_sessions WHERE false",
        },
    ]
}

fn redact_text(text: &str) -> String {
    let mut redacted = text.to_owned();
    for secret in SENSITIVE {
        redacted = redacted.replace(secret, "[REDACTED]");
    }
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
    redacted = redacted.replace("lewo_test", "[REDACTED]");
    if redacted.len() > 600 {
        redacted.truncate(600);
        redacted.push('…');
    }
    redacted
}

fn assert_redacted(text: &str, label: &str) {
    for secret in SENSITIVE {
        assert!(!text.contains(secret), "{label} leaked sensitive material");
    }
    assert!(!text.contains("ap1:"), "{label} leaked a principal digest");
    assert!(
        !text.contains("postgres://"),
        "{label} leaked a database URL"
    );
}

fn repo_join(relative: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn read_repo(relative: &str) -> String {
    fs::read_to_string(repo_join(relative))
        .unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

fn rust_sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()));
    for entry in entries {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Schema-qualified SQL (`other_schema.relation`), not a Rust module path (`crate::item`).
fn foreign_schema_qualifier(source: &str) -> Option<&'static str> {
    let lower = source.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for schema in FOREIGN_SCHEMAS {
        let needle = format!("{schema}.");
        let pattern = needle.as_bytes();
        let mut index = 0;
        while index + pattern.len() < bytes.len() {
            if bytes[index..].starts_with(pattern)
                && (index == 0 || !is_ident_byte(bytes[index - 1]))
                && is_ident_byte(bytes[index + pattern.len()])
            {
                return Some(schema);
            }
            index += 1;
        }
    }
    None
}

fn macro_count(source: &str, name: &str) -> usize {
    source
        .match_indices(name)
        .filter(|(index, _)| *index == 0 || !source.as_bytes()[*index - 1].is_ascii_alphabetic())
        .count()
}

fn statement_starts_with_revoke(statement: &str) -> bool {
    let mut trimmed = String::new();
    for line in statement.lines() {
        let code = line.split("--").next().unwrap_or("");
        if !code.trim().is_empty() {
            trimmed = code.trim().to_ascii_lowercase();
            break;
        }
    }
    trimmed.starts_with("revoke")
}

#[test]
fn account_policy_sources_do_not_query_foreign_schemas() {
    let mut sources = Vec::new();
    rust_sources(&repo_join("src"), &mut sources);
    assert!(
        !sources.is_empty(),
        "account_policy sources must be scanned"
    );
    for path in sources {
        let source = fs::read_to_string(&path).expect("read source");
        if let Some(schema) = foreign_schema_qualifier(&source) {
            panic!(
                "{} contains foreign schema-qualified SQL {schema}.",
                path.display()
            );
        }
    }

    let migration_dir = repo_join("../../migrations/account_policy");
    let mut migrations = fs::read_dir(&migration_dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", migration_dir.display()))
        .map(|entry| entry.expect("migration entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect::<Vec<_>>();
    migrations.sort();
    assert!(
        !migrations.is_empty(),
        "reviewed account_policy migrations must be scanned"
    );
    for path in migrations {
        let sql = fs::read_to_string(&path).expect("read migration");
        for statement in sql.split(';') {
            let lower = statement.to_ascii_lowercase();
            let mentions_foreign = FOREIGN_SCHEMAS.iter().any(|schema| lower.contains(schema));
            if mentions_foreign {
                assert!(
                    statement_starts_with_revoke(statement),
                    "{} foreign-schema mention is not a REVOKE denial: {}",
                    path.display(),
                    statement.trim()
                );
            }
        }
    }
}

fn arguments(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn capture_parse(args: &[String]) -> (String, String) {
    match parse(args) {
        Ok(command) => (format!("{command:?}"), String::new()),
        Err(error) => (String::new(), format!("{error:?} {error}")),
    }
}

#[test]
fn cli_capture_redacts_uid_email_token_password_and_key_material() {
    let source = read_repo("../api_runtime/src/bin/account_policy_admin.rs");
    assert_eq!(macro_count(&source, "println!"), 1);
    assert_eq!(macro_count(&source, "eprintln!"), 1);
    assert!(source.contains("println!(\"{result}\")"));
    assert!(source.contains("eprintln!(\"{error}\")"));
    assert!(source.contains("disable_statement_logging"));
    for secret in SENSITIVE {
        assert!(
            !source.contains(secret),
            "admin binary source embeds {secret}"
        );
    }

    let valid = [
        "open-beta status",
        "open-beta set-end --ends-at secret-token-value --reason hmac-key-material-value",
        "grant --firebase-uid private-firebase-uid --starts-at secret-token-value --ends-at hmac-key-material-value --reason password-reset-token",
        "grant --firebase-uid owner@example.test --starts-at secret-token-value --indefinite --reason password-reset-token",
        "revoke --firebase-uid private-firebase-uid --reason secret-token-value",
        "status --firebase-uid owner@example.test",
    ];
    for command in valid {
        let (debug, error) = capture_parse(&arguments(command));
        assert!(error.is_empty(), "quickstart command must parse");
        if command == "open-beta status" {
            assert_eq!(debug, "BetaStatus");
        } else {
            assert!(
                debug.contains("REDACTED"),
                "debug log must redact arguments"
            );
        }
        assert_redacted(&debug, "admin command debug");
    }

    let invalid = [
        "grant --firebase-uid private-firebase-uid --starts-at secret-token-value --ends-at hmac-key-material-value --indefinite --reason password-reset-token",
        "grant --firebase-uid owner@example.test --starts-at secret-token-value --reason password-reset-token",
        "revoke --firebase-uid private-firebase-uid",
        "status --firebase-uid owner@example.test --firebase-uid private-firebase-uid",
        "open-beta status --reason secret-token-value",
    ];
    for command in invalid {
        let (debug, error) = capture_parse(&arguments(command));
        assert!(
            debug.is_empty(),
            "invalid command must not produce a loggable command"
        );
        assert!(error.contains("invalid policy request"));
        assert_redacted(&error, "admin command error");
    }

    let oversize_uid = "u".repeat(129);
    let error = parse(&[
        "status".into(),
        "--firebase-uid".into(),
        oversize_uid,
        "--reason".into(),
        TOKEN.into(),
    ])
    .expect_err("oversize uid");
    let rendered = format!("{error:?} {error}");
    assert_redacted(&rendered, "oversize uid error");
    assert!(!rendered.contains(&"u".repeat(40)));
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
            .context("start PostgreSQL 19.0 testcontainer")?;
        let host = container.get_host().await?.to_string();
        let port = container.get_host_port_ipv4(5432).await?;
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

    fn id(&self) -> &str {
        self.container.id()
    }

    async fn wait_ready(&self) -> Result<()> {
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
        let mut last = String::from("not attempted");
        while tokio::time::Instant::now() < deadline {
            match connect(self.admin_url.as_str()).await {
                Ok(pool) => match sqlx::query_scalar::<_, String>("SELECT version()")
                    .fetch_one(&pool)
                    .await
                {
                    Ok(version) => {
                        if version.contains("PostgreSQL 19.0") {
                            return Ok(());
                        }
                        bail!("expected PostgreSQL 19.0, got {}", redact_text(&version));
                    }
                    Err(error) => last = redact_text(&error.to_string()),
                },
                Err(error) => last = redact_text(&format!("{error:#}")),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        bail!("PostgreSQL 19.0 was not ready: {last}");
    }

    async fn database(&self, prefix: &str) -> Result<IsolatedDb> {
        let name = format!("{prefix}_{}", unique_suffix());
        let pool = connect(self.admin_url.as_str()).await?;
        exec_ok(&pool, &format!("CREATE DATABASE \"{name}\"")).await?;
        let mut url = self.admin_url.clone();
        url.set_path(&format!("/{name}"));
        Ok(IsolatedDb {
            name,
            url: url.to_string(),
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

async fn connect(url: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect(url)
        .await
        .map_err(|error| anyhow::anyhow!("connect failed: {}", redact_text(&error.to_string())))
}

async fn exec(pool: &PgPool, sql: &str) -> Result<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|error| anyhow::anyhow!("SQL failed: {}", redact_text(&error.to_string())))
}

async fn exec_ok(pool: &PgPool, sql: &str) -> Result<()> {
    exec(pool, sql).await
}

async fn exec_denied(pool: &PgPool, sql: &str) -> Result<()> {
    match sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
    {
        Ok(_) => bail!("SQL was allowed and must be denied"),
        Err(_) => Ok(()),
    }
}

async fn exec_valid_then_denied(superuser: &PgPool, role: &PgPool, sql: &str) -> Result<()> {
    let mut transaction = superuser.begin().await.context("begin probe")?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *transaction)
        .await
        .map_err(|error| {
            anyhow::anyhow!("probe SQL is invalid: {}", redact_text(&error.to_string()))
        })?;
    transaction.rollback().await.context("roll back probe")?;
    exec_denied(role, sql).await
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
    migrator.run(pool).await.map_err(|error| {
        anyhow::anyhow!("reviewed migrations: {}", redact_text(&error.to_string()))
    })?;
    Ok(())
}

async fn count_table(pool: &PgPool, table: &str) -> Result<i64> {
    let sql = match table {
        "beta_revisions" => "SELECT COUNT(*)::bigint FROM account_policy.beta_revisions",
        "documents" => "SELECT COUNT(*)::bigint FROM account_policy.documents",
        "evidence_events" => "SELECT COUNT(*)::bigint FROM account_policy.evidence_events",
        "entitlement_revisions" => {
            "SELECT COUNT(*)::bigint FROM account_policy.entitlement_revisions"
        }
        "decision_revisions" => "SELECT COUNT(*)::bigint FROM account_policy.decision_revisions",
        "application_attempts" => {
            "SELECT COUNT(*)::bigint FROM account_policy.application_attempts"
        }
        "product_users" => "SELECT COUNT(*)::bigint FROM identity_access.product_users",
        _ => bail!("unknown count table"),
    };
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .map_err(|error| anyhow::anyhow!("count failed: {}", redact_text(&error.to_string())))
}

async fn count_principal(pool: &PgPool, table: &str, principal: &str) -> Result<i64> {
    let sql = match table {
        "evidence_events" => {
            "SELECT COUNT(*)::bigint FROM account_policy.evidence_events WHERE principal_key = $1"
        }
        "entitlement_revisions" => {
            "SELECT COUNT(*)::bigint FROM account_policy.entitlement_revisions WHERE principal_key = $1"
        }
        "decision_revisions" => {
            "SELECT COUNT(*)::bigint FROM account_policy.decision_revisions WHERE principal_key = $1"
        }
        _ => bail!("unknown principal table"),
    };
    sqlx::query_scalar(sql)
        .bind(principal)
        .fetch_one(pool)
        .await
        .map_err(|error| {
            anyhow::anyhow!(
                "principal count failed: {}",
                redact_text(&error.to_string())
            )
        })
}

fn role_url(base: &str, username: &str, password: &str) -> Result<String> {
    let mut url = Url::parse(base).context("parse database URL")?;
    url.set_username(username)
        .map_err(|()| anyhow::anyhow!("set role username"))?;
    url.set_password(Some(password))
        .map_err(|()| anyhow::anyhow!("set role password"))?;
    Ok(url.to_string())
}

async fn create_logins(admin: &PgPool, database: &str, base_url: &str) -> Result<CapabilityLogins> {
    let suffix = unique_suffix();
    let specs = [
        ("runtime", "lewo_account_policy_runtime"),
        ("admin", "lewo_account_policy_admin"),
        ("migration", "lewo_account_policy_migration"),
        ("identity", "lewo_identity_access"),
        ("profile", "lewo_language_profile"),
        ("onboarding", "lewo_onboarding"),
    ];
    let mut urls = Vec::with_capacity(specs.len());
    let mut runtime_login = String::new();
    for (name, capability) in specs {
        let login = format!("ap_{name}_{suffix}");
        let password = format!("pw_{suffix}");
        if name == "runtime" {
            runtime_login = login.clone();
        }
        exec_ok(
            admin,
            &format!("CREATE ROLE {login} LOGIN PASSWORD '{password}' IN ROLE {capability}"),
        )
        .await?;
        exec_ok(
            admin,
            &format!("GRANT CONNECT ON DATABASE \"{database}\" TO {login}"),
        )
        .await?;
        urls.push(role_url(base_url, &login, &password)?);
    }
    Ok(CapabilityLogins {
        runtime_login,
        runtime_url: urls.remove(0),
        admin_url: urls.remove(0),
        migration_url: urls.remove(0),
        identity_url: urls.remove(0),
        profile_url: urls.remove(0),
        onboarding_url: urls.remove(0),
    })
}

fn admin_can(table: &str, verb: &str) -> bool {
    let owned_business = matches!(
        table,
        "beta_revisions" | "documents" | "entitlement_revisions"
    );
    matches!(verb, "SELECT" | "INSERT") && owned_business
}

fn runtime_can(table: &str, verb: &str) -> bool {
    match verb {
        "SELECT" => true,
        "INSERT" => matches!(
            table,
            "evidence_events" | "decision_revisions" | "application_attempts"
        ),
        // Table-level UPDATE/DELETE/TRUNCATE stay revoked. Column UPDATE on
        // applied_at and superseded_at is asserted separately.
        _ => false,
    }
}

async fn assert_privilege_matrix(pool: &PgPool) -> Result<()> {
    for table in OWNED_TABLES {
        let qualified = format!("account_policy.{table}");
        for verb in TABLE_VERBS {
            let runtime: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('lewo_account_policy_runtime', $1, $2)",
            )
            .bind(&qualified)
            .bind(verb)
            .fetch_one(pool)
            .await?;
            let admin: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('lewo_account_policy_admin', $1, $2)",
            )
            .bind(&qualified)
            .bind(verb)
            .fetch_one(pool)
            .await?;
            let migration: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('lewo_account_policy_migration', $1, $2)",
            )
            .bind(&qualified)
            .bind(verb)
            .fetch_one(pool)
            .await?;
            assert_eq!(
                runtime,
                runtime_can(table, verb),
                "runtime {verb} on {table}"
            );
            assert_eq!(admin, admin_can(table, verb), "admin {verb} on {table}");
            assert!(migration, "migration owner must retain {verb} on {table}");
        }
    }

    let runtime_applied: bool = sqlx::query_scalar(
        "SELECT has_column_privilege('lewo_account_policy_runtime', 'account_policy.decision_revisions', 'applied_at', 'UPDATE')",
    )
    .fetch_one(pool)
    .await?;
    let runtime_version: bool = sqlx::query_scalar(
        "SELECT has_column_privilege('lewo_account_policy_runtime', 'account_policy.decision_revisions', 'policy_version', 'UPDATE')",
    )
    .fetch_one(pool)
    .await?;
    let admin_applied: bool = sqlx::query_scalar(
        "SELECT has_column_privilege('lewo_account_policy_admin', 'account_policy.decision_revisions', 'applied_at', 'UPDATE')",
    )
    .fetch_one(pool)
    .await?;
    assert!(runtime_applied, "runtime stamps applied_at");
    assert!(!runtime_version, "runtime cannot rewrite policy_version");
    assert!(!admin_applied, "admin cannot stamp decision bookkeeping");

    for function in [
        "account_policy.erase_principal(text)",
        "account_policy.expire_security_audit(bigint, integer)",
    ] {
        let runtime: bool = sqlx::query_scalar(
            "SELECT has_function_privilege('lewo_account_policy_runtime', $1, 'EXECUTE')",
        )
        .bind(function)
        .fetch_one(pool)
        .await?;
        let admin: bool = sqlx::query_scalar(
            "SELECT has_function_privilege('lewo_account_policy_admin', $1, 'EXECUTE')",
        )
        .bind(function)
        .fetch_one(pool)
        .await?;
        assert!(runtime, "runtime executes {function}");
        assert!(!admin, "admin must not execute {function}");
    }

    for role in [
        "lewo_account_policy_runtime",
        "lewo_account_policy_admin",
        "lewo_account_policy_migration",
    ] {
        for schema in FOREIGN_SCHEMAS {
            let allowed: bool = sqlx::query_scalar("SELECT has_schema_privilege($1, $2, 'USAGE')")
                .bind(role)
                .bind(schema)
                .fetch_one(pool)
                .await?;
            assert!(!allowed, "{role} must not use schema {schema}");
        }
        let ledger: bool = sqlx::query_scalar(
            "SELECT has_table_privilege($1, 'public._sqlx_migrations', 'SELECT')",
        )
        .bind(role)
        .fetch_one(pool)
        .await?;
        assert!(!ledger, "{role} must not read the migration ledger");
    }

    for prior in [
        "lewo_identity_access",
        "lewo_language_profile",
        "lewo_onboarding",
    ] {
        let allowed: bool =
            sqlx::query_scalar("SELECT has_schema_privilege($1, 'account_policy', 'USAGE')")
                .bind(prior)
                .fetch_one(pool)
                .await?;
        assert!(!allowed, "{prior} must not use account_policy");
    }
    Ok(())
}

async fn assert_role_attributes_and_search_path(pool: &PgPool) -> Result<()> {
    let unsafe_roles: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM pg_roles
          WHERE rolname IN (
                    'lewo_account_policy_runtime',
                    'lewo_account_policy_admin',
                    'lewo_account_policy_migration'
                )
            AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                 OR rolreplication OR rolbypassrls)",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(
        unsafe_roles, 0,
        "capability roles must stay NOLOGIN and non-superuser"
    );

    for role in [
        "lewo_account_policy_runtime",
        "lewo_account_policy_admin",
        "lewo_account_policy_migration",
    ] {
        let config: String = sqlx::query_scalar(
            "SELECT COALESCE(array_to_string(settings.setconfig, ','), '')
               FROM pg_db_role_setting AS settings
               JOIN pg_roles AS roles ON roles.oid = settings.setrole
              WHERE roles.rolname = $1
                AND settings.setdatabase = 0",
        )
        .bind(role)
        .fetch_one(pool)
        .await?;
        assert!(
            config.contains("search_path=account_policy, pg_catalog"),
            "{role} search_path is not limited to the owned schema"
        );
    }
    Ok(())
}

async fn assert_live_denials(
    superuser: &PgPool,
    runtime: &PgPool,
    admin: &PgPool,
    migration: &PgPool,
    identity: &PgPool,
    profile: &PgPool,
    onboarding: &PgPool,
) -> Result<()> {
    for probe in foreign_probes() {
        exec_ok(superuser, probe.select_sql).await?;
        for (role, name) in [
            (runtime, "runtime"),
            (admin, "admin"),
            (migration, "migration"),
        ] {
            exec_denied(role, probe.select_sql)
                .await
                .with_context(|| format!("{name} SELECT {}", probe.label))?;
            exec_valid_then_denied(superuser, role, probe.insert_sql)
                .await
                .with_context(|| format!("{name} INSERT {}", probe.label))?;
            exec_valid_then_denied(superuser, role, probe.update_sql)
                .await
                .with_context(|| format!("{name} UPDATE {}", probe.label))?;
            exec_valid_then_denied(superuser, role, probe.delete_sql)
                .await
                .with_context(|| format!("{name} DELETE {}", probe.label))?;
        }
    }

    let owned_select = "SELECT 1 FROM account_policy.beta_revisions LIMIT 1";
    exec_ok(superuser, owned_select).await?;
    for (role, name) in [
        (identity, "identity_access"),
        (profile, "language_profile"),
        (onboarding, "onboarding"),
    ] {
        exec_denied(role, owned_select)
            .await
            .with_context(|| format!("{name} must not read account_policy"))?;
    }

    exec_ok(superuser, "SELECT COUNT(*) FROM public._sqlx_migrations").await?;
    for role in [runtime, admin, migration] {
        exec_valid_then_denied(
            superuser,
            role,
            "CREATE TEMP TABLE account_policy_temp_denied(id int)",
        )
        .await?;
        exec_valid_then_denied(superuser, role, "CREATE SCHEMA account_policy_forbidden").await?;
        exec_denied(role, "CREATE ROLE account_policy_forbidden_role NOLOGIN").await?;
        exec_denied(role, "SELECT COUNT(*) FROM public._sqlx_migrations").await?;
        exec_valid_then_denied(
            superuser,
            role,
            "INSERT INTO public._sqlx_migrations(version, description, installed_on, success, checksum, execution_time) VALUES (909001, 'x', now(), true, '\\x00', 1)",
        )
        .await?;
    }

    exec_denied(runtime, "SET ROLE lewo_account_policy_admin").await?;
    exec_denied(runtime, "SET ROLE lewo_account_policy_migration").await?;
    exec_denied(admin, "SET ROLE lewo_account_policy_runtime").await?;
    exec_denied(admin, "SET ROLE lewo_account_policy_migration").await?;
    exec_denied(migration, "SET ROLE lewo_account_policy_runtime").await?;
    exec_denied(migration, "SET ROLE lewo_account_policy_admin").await?;

    exec_valid_then_denied(
        superuser,
        runtime,
        "INSERT INTO account_policy.beta_revisions(ends_at, operator_id, reason) VALUES (2, 'operator-1', 'runtime-must-not-write')",
    )
    .await?;
    exec_valid_then_denied(
        superuser,
        admin,
        "INSERT INTO account_policy.evidence_events(principal_key, operation_id, payload) VALUES ('ap1:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd', '00000000-0000-4000-8000-0000000000d1', '{\"kind\":\"accept\"}')",
    )
    .await?;
    exec_valid_then_denied(
        superuser,
        runtime,
        "INSERT INTO account_policy.documents(purpose, version, digest, effective_at, locale, source, applicability, required, approved, controller, contact, operator_id, reason) VALUES ('terms', 'probe-v', 'abababababababababababababababababababababababababababababababab', 1, 'en', 'https://lewo.app/legal/terms', 'all', true, false, 'controller', 'contact', 'operator-1', 'probe')",
    )
    .await?;

    let mut admin_document = admin.begin().await?;
    sqlx::query(
        "INSERT INTO account_policy.documents(purpose, version, digest, effective_at, locale, source, applicability, required, approved, controller, contact, operator_id, reason) VALUES ('terms', 'admin-probe', 'abababababababababababababababababababababababababababababababab', 2, 'en', 'https://lewo.app/legal/terms', 'all', true, false, 'controller', 'contact', 'operator-1', 'probe')",
    )
    .execute(&mut *admin_document)
    .await
    .context("admin must be able to append a document")?;
    admin_document.rollback().await?;
    assert_eq!(count_table(superuser, "documents").await?, 0);

    exec_ok(
        migration,
        &format!(
            "INSERT INTO account_policy.evidence_events(principal_key, operation_id, payload) VALUES ('{DISPOSABLE}', '00000000-0000-4000-8000-0000000000c1', '{{\"kind\":\"probe\"}}')"
        ),
    )
    .await?;
    exec_denied(runtime, "DELETE FROM account_policy.evidence_events").await?;
    exec_denied(admin, "DELETE FROM account_policy.evidence_events").await?;
    exec_ok(
        migration,
        &format!("DELETE FROM account_policy.evidence_events WHERE principal_key = '{DISPOSABLE}'"),
    )
    .await?;
    assert_eq!(
        count_principal(superuser, "evidence_events", DISPOSABLE).await?,
        0
    );
    Ok(())
}

#[derive(Clone, Copy)]
struct OwnerSeed<'a> {
    principal: &'a str,
    policy_version: &'a str,
    operation_id: &'a str,
    payload: &'a str,
    operator: &'a str,
    reason: &'a str,
}

async fn seed_owner(
    admin: &PgPool,
    runtime: &PgPool,
    superuser: &PgPool,
    seed: &OwnerSeed<'_>,
) -> Result<()> {
    let OwnerSeed {
        principal,
        policy_version,
        operation_id,
        payload,
        operator,
        reason,
    } = *seed;
    sqlx::query(
        "INSERT INTO account_policy.entitlement_revisions(principal_key, status, starts_at, ends_at, operator_id, reason) VALUES ($1, 'granted', 1, 2, $2, $3)",
    )
    .bind(principal)
    .bind(operator)
    .bind(reason)
    .execute(admin)
    .await
    .map_err(|error| anyhow::anyhow!("admin entitlement insert: {}", redact_text(&error.to_string())))?;
    sqlx::query(
        "INSERT INTO account_policy.evidence_events(principal_key, operation_id, payload) VALUES ($1, $2::uuid, $3::jsonb)",
    )
    .bind(principal)
    .bind(operation_id)
    .bind(payload)
    .execute(runtime)
    .await
    .map_err(|error| anyhow::anyhow!("runtime evidence insert: {}", redact_text(&error.to_string())))?;
    let decision: i64 = sqlx::query_scalar(
        "INSERT INTO account_policy.decision_revisions(principal_key, policy_version, product_access, required_consent, decided_at, valid_until) VALUES ($1, $2, 'denied', 'unsatisfied', 1000000, 2000000) RETURNING revision",
    )
    .bind(principal)
    .bind(policy_version)
    .fetch_one(runtime)
    .await
    .map_err(|error| anyhow::anyhow!("runtime decision insert: {}", redact_text(&error.to_string())))?;
    let attempt: i64 = sqlx::query_scalar(
        "INSERT INTO account_policy.application_attempts(decision_revision, outcome) VALUES ($1, 'applied') RETURNING revision",
    )
    .bind(decision)
    .fetch_one(runtime)
    .await
    .map_err(|error| anyhow::anyhow!("runtime attempt insert: {}", redact_text(&error.to_string())))?;
    exec_denied(
        runtime,
        "UPDATE account_policy.application_attempts SET recorded_at = clock_timestamp() WHERE false",
    )
    .await?;
    sqlx::query(
        "UPDATE account_policy.application_attempts SET recorded_at = TIMESTAMPTZ '2000-01-01+00' WHERE revision = $1",
    )
    .bind(attempt)
    .execute(superuser)
    .await
    .map_err(|error| anyhow::anyhow!("backdate attempt: {}", redact_text(&error.to_string())))?;
    sqlx::query(
        "UPDATE account_policy.decision_revisions SET applied_at = clock_timestamp() WHERE principal_key = $1",
    )
    .bind(principal)
    .execute(runtime)
    .await
    .map_err(|error| anyhow::anyhow!("runtime applied_at stamp: {}", redact_text(&error.to_string())))?;
    exec_denied(
        runtime,
        "UPDATE account_policy.decision_revisions SET policy_version = 'hijack' WHERE false",
    )
    .await?;
    exec_denied(
        admin,
        "UPDATE account_policy.decision_revisions SET applied_at = clock_timestamp() WHERE false",
    )
    .await?;
    Ok(())
}

fn hmac_secret() -> Vec<u8> {
    let secret = b"cli-hmac-secret-must-not-print!!".to_vec();
    assert_eq!(secret.len(), 32);
    secret
}

fn capture_administer_text(result: Result<serde_json::Value, PolicyError>) -> String {
    match result {
        Ok(value) => value.to_string(),
        Err(error) => format!("{error}"),
    }
}

async fn assert_cli_administer_output(
    admin: &PgPool,
    runtime: &PgPool,
    superuser: &PgPool,
) -> Result<()> {
    let secret = hmac_secret();
    let beta = parse(&arguments(
        "open-beta set-end --ends-at 2026-12-30T21:00:00Z --reason secret-token-value",
    ))
    .expect("set-end parses");
    let recorded = administer(admin, secret.clone(), CLI_OPERATOR, beta)
        .await
        .map_err(|error| anyhow::anyhow!("set-end: {error}"))?;
    let recorded_text = recorded.to_string();
    assert_eq!(recorded_text, "{\"status\":\"recorded\"}");
    assert_redacted(&recorded_text, "set-end stdout");

    let status = parse(&arguments("open-beta status")).expect("beta status parses");
    let beta_status = administer(admin, secret.clone(), CLI_OPERATOR, status)
        .await
        .map_err(|error| anyhow::anyhow!("beta status: {error}"))?;
    let beta_text = beta_status.to_string();
    assert!(beta_text.contains("endsAtUnixMicros"));
    assert!(!beta_text.contains("operator"));
    assert!(!beta_text.contains("migration:004"));
    assert_redacted(&beta_text, "beta status stdout");

    let grant = parse(&[
        "grant".into(),
        "--firebase-uid".into(),
        UID.into(),
        "--starts-at".into(),
        "2026-01-01T00:00:00Z".into(),
        "--indefinite".into(),
        "--reason".into(),
        "operator-grant".into(),
    ])
    .expect("grant parses");
    let granted = administer(admin, secret.clone(), CLI_OPERATOR, grant)
        .await
        .map_err(|error| anyhow::anyhow!("grant: {error}"))?;
    let granted_text = granted.to_string();
    assert_eq!(granted_text, "{\"status\":\"granted\"}");
    assert_redacted(&granted_text, "grant stdout");

    let principal_status =
        parse(&["status".into(), "--firebase-uid".into(), EMAIL.into()]).expect("status parses");
    let absent = administer(admin, secret.clone(), CLI_OPERATOR, principal_status)
        .await
        .map_err(|error| anyhow::anyhow!("status: {error}"))?;
    let absent_text = absent.to_string();
    assert!(absent_text.contains("absent"));
    assert_redacted(&absent_text, "status stdout");

    let rejected = parse(&[
        "grant".into(),
        "--firebase-uid".into(),
        UID.into(),
        "--starts-at".into(),
        "2026-01-01T00:00:00Z".into(),
        "--indefinite".into(),
        "--reason".into(),
        TOKEN.into(),
    ])
    .expect("runtime rejection command parses");
    let runtime_text =
        capture_administer_text(administer(runtime, secret.clone(), CLI_OPERATOR, rejected).await);
    assert_eq!(runtime_text, "policy unavailable");
    assert_redacted(&runtime_text, "runtime administer stderr");

    let migration_member = parse(&arguments("open-beta status")).expect("beta status parses");
    let superuser_text = capture_administer_text(
        administer(superuser, secret, CLI_OPERATOR, migration_member).await,
    );
    assert_eq!(superuser_text, "policy unavailable");
    assert_redacted(&superuser_text, "migration-member administer stderr");
    Ok(())
}

async fn assert_export_isolated(
    rights: &PolicyDataRights,
    principal: &str,
    own_kind: &str,
    other_kind: &str,
) -> Result<()> {
    let export = rights
        .export(principal)
        .await
        .map_err(|error| anyhow::anyhow!("export failed: {error}"))?;
    let rendered = export.to_string();
    assert_redacted(&rendered, "owner export");
    assert!(!rendered.contains(OPERATOR_A) && !rendered.contains(OPERATOR_B));
    assert!(!rendered.contains(REASON_A) && !rendered.contains(REASON_B));
    assert!(
        rendered.contains(own_kind),
        "export must keep the owner's payload"
    );
    assert!(
        !rendered.contains(other_kind),
        "export must not include the other owner"
    );
    let evidence = export
        .get("evidence")
        .and_then(|value| value.as_array())
        .context("evidence array")?;
    assert_eq!(evidence.len(), 1);
    Ok(())
}

fn docker(args: &[&str]) -> Result<std::process::Output> {
    let output = Command::new("docker")
        .args(args)
        .output()
        .context("invoke docker")?;
    if output.status.success() {
        Ok(output)
    } else {
        bail!(
            "docker command failed: {}",
            redact_text(&String::from_utf8_lossy(&output.stderr))
        )
    }
}

fn dump_owned_schema(container_id: &str, database: &str) -> Result<()> {
    docker(&[
        "exec",
        "-e",
        "PGPASSWORD=lewo_test",
        container_id,
        "pg_dump",
        "-U",
        "lewo_test",
        "-d",
        database,
        "--schema=account_policy",
        "--format=plain",
        "--file",
        DUMP_PATH,
    ])?;
    let output = docker(&["exec", container_id, "cat", DUMP_PATH])?;
    let dump = String::from_utf8(output.stdout).context("dump is not utf-8")?;
    for schema in FOREIGN_SCHEMAS {
        assert!(
            !dump.contains(schema),
            "owned-schema dump referenced foreign schema {schema}"
        );
    }
    assert!(dump.contains("account_policy.evidence_events"));
    assert!(
        dump.contains(OWNER_A) && dump.contains(OWNER_B),
        "owned-schema dump must contain both owners"
    );
    Ok(())
}

fn restore_owned_schema(container_id: &str, database: &str) -> Result<()> {
    docker(&[
        "exec",
        "-e",
        "PGPASSWORD=lewo_test",
        container_id,
        "psql",
        "-U",
        "lewo_test",
        "-d",
        database,
        "-v",
        "ON_ERROR_STOP=1",
        "-f",
        DUMP_PATH,
    ])?;
    Ok(())
}

#[tokio::test]
async fn runtime_admin_migration_isolation_restore_and_rights() -> Result<()> {
    let env = PgEnv::start().await?;
    let primary = env.database("ap_roles").await?;
    let superuser = connect(&primary.url).await?;
    apply_reviewed(&superuser).await?;
    let beta_before = count_table(&superuser, "beta_revisions").await?;
    let documents_before = count_table(&superuser, "documents").await?;
    assert_eq!(
        documents_before, 0,
        "migration must not seed legal documents"
    );
    assert!(
        beta_before >= 1,
        "migration records the initial beta revision"
    );
    apply_reviewed(&superuser).await?;
    assert_eq!(
        count_table(&superuser, "beta_revisions").await?,
        beta_before
    );
    assert_eq!(count_table(&superuser, "documents").await?, 0);

    assert_role_attributes_and_search_path(&superuser).await?;
    assert_privilege_matrix(&superuser).await?;

    let logins = create_logins(&superuser, &primary.name, &primary.url).await?;
    let runtime = connect(&logins.runtime_url).await?;
    let admin = connect(&logins.admin_url).await?;
    let migration = connect(&logins.migration_url).await?;
    let identity = connect(&logins.identity_url).await?;
    let profile = connect(&logins.profile_url).await?;
    let onboarding = connect(&logins.onboarding_url).await?;
    assert_live_denials(
        &superuser,
        &runtime,
        &admin,
        &migration,
        &identity,
        &profile,
        &onboarding,
    )
    .await?;

    assert_cli_administer_output(&admin, &runtime, &superuser).await?;
    exec_denied(
        &admin,
        &format!("SELECT account_policy.erase_principal('{OWNER_A}')"),
    )
    .await?;

    let payload_a = format!(
        "{{\"kind\":\"accept\",\"secret\":\"{SECRET_A}\",\"token\":\"{TOKEN}\",\"principal_key\":\"{OWNER_B}\"}}"
    );
    let payload_b =
        format!("{{\"kind\":\"withdraw\",\"secret\":\"{SECRET_B}\",\"hmac\":\"{KEY_MATERIAL}\"}}");
    seed_owner(
        &admin,
        &runtime,
        &superuser,
        &OwnerSeed {
            principal: OWNER_A,
            policy_version: "policy-owner-a",
            operation_id: "00000000-0000-4000-8000-0000000000a1",
            payload: &payload_a,
            operator: OPERATOR_A,
            reason: REASON_A,
        },
    )
    .await?;
    seed_owner(
        &admin,
        &runtime,
        &superuser,
        &OwnerSeed {
            principal: OWNER_B,
            policy_version: "policy-owner-b",
            operation_id: "00000000-0000-4000-8000-0000000000b2",
            payload: &payload_b,
            operator: OPERATOR_B,
            reason: REASON_B,
        },
    )
    .await?;

    let source_rights = data_rights(runtime.clone());
    assert_export_isolated(&source_rights, OWNER_A, "accept", "withdraw").await?;
    assert_export_isolated(&source_rights, OWNER_B, "withdraw", "accept").await?;

    let evidence_before = count_table(&superuser, "evidence_events").await?;
    let cleanup = cleanup_retention(
        runtime.clone(),
        Arc::new(FixedClock(CLEANUP_NOW_MICROS)),
        ONE_DAY_MICROS,
    )
    .expect("retention horizon");
    let expired = cleanup
        .cleanup(CleanupRetentionCommand::new(10))
        .await
        .map_err(|error| anyhow::anyhow!("retention cleanup: {error}"))?;
    assert_eq!(expired.audits().deleted_count(), 2);
    assert_eq!(count_table(&superuser, "application_attempts").await?, 0);
    assert_eq!(
        count_table(&superuser, "evidence_events").await?,
        evidence_before
    );
    assert_eq!(
        count_principal(&superuser, "evidence_events", OWNER_A).await?,
        1
    );
    assert_eq!(
        count_principal(&superuser, "evidence_events", OWNER_B).await?,
        1
    );

    let snapshot = [
        count_table(&superuser, "beta_revisions").await?,
        count_table(&superuser, "documents").await?,
        count_table(&superuser, "evidence_events").await?,
        count_table(&superuser, "entitlement_revisions").await?,
        count_table(&superuser, "decision_revisions").await?,
        count_table(&superuser, "application_attempts").await?,
    ];
    dump_owned_schema(env.id(), &primary.name)?;

    let restored = env.database("ap_restore").await?;
    let restore_admin = connect(&restored.url).await?;
    apply_reviewed(&restore_admin).await?;
    exec_ok(
        &restore_admin,
        "INSERT INTO identity_access.product_users(product_user_id, created_at) VALUES ('00000000-0000-4000-8000-000000000010'::uuid, now())",
    )
    .await?;
    exec_ok(&restore_admin, "DROP SCHEMA account_policy CASCADE").await?;
    restore_owned_schema(env.id(), &restored.name)?;
    assert_eq!(count_table(&restore_admin, "product_users").await?, 1);
    exec_ok(
        &restore_admin,
        &format!(
            "GRANT CONNECT ON DATABASE \"{}\" TO {}",
            restored.name, logins.runtime_login
        ),
    )
    .await?;

    let restored_counts = [
        count_table(&restore_admin, "beta_revisions").await?,
        count_table(&restore_admin, "documents").await?,
        count_table(&restore_admin, "evidence_events").await?,
        count_table(&restore_admin, "entitlement_revisions").await?,
        count_table(&restore_admin, "decision_revisions").await?,
        count_table(&restore_admin, "application_attempts").await?,
    ];
    assert_eq!(restored_counts, snapshot);
    assert_eq!(
        restored_counts[1], 0,
        "restore must not invent legal documents"
    );

    let restore_runtime = connect(&role_url(
        &restored.url,
        &logins.runtime_login,
        &url_password(&logins.runtime_url)?,
    )?)
    .await?;
    let restored_rights = data_rights(restore_runtime);
    assert_export_isolated(&restored_rights, OWNER_A, "accept", "withdraw").await?;
    assert_export_isolated(&restored_rights, OWNER_B, "withdraw", "accept").await?;
    assert_eq!(
        restored_rights
            .erase(OWNER_A)
            .await
            .map_err(|error| anyhow::anyhow!("erase owner A: {error}"))?,
        DeletionCleanupOutcome::Cleaned
    );
    assert_eq!(
        count_principal(&restore_admin, "evidence_events", OWNER_A).await?,
        0
    );
    assert_eq!(
        count_principal(&restore_admin, "entitlement_revisions", OWNER_A).await?,
        0
    );
    assert_eq!(
        count_principal(&restore_admin, "decision_revisions", OWNER_A).await?,
        0
    );
    assert_eq!(
        count_principal(&restore_admin, "evidence_events", OWNER_B).await?,
        1
    );
    assert_eq!(
        count_principal(&restore_admin, "entitlement_revisions", OWNER_B).await?,
        1
    );
    assert_eq!(
        restored_rights
            .erase(OWNER_A)
            .await
            .map_err(|error| anyhow::anyhow!("repeat erase: {error}"))?,
        DeletionCleanupOutcome::AlreadyCleaned
    );
    let other = restored_rights
        .export(OWNER_B)
        .await
        .map_err(|error| anyhow::anyhow!("export owner B after erase: {error}"))?;
    let other_text = other.to_string();
    assert!(other_text.contains("withdraw"));
    assert_redacted(&other_text, "surviving owner export");
    assert_eq!(count_table(&restore_admin, "product_users").await?, 1);
    Ok(())
}

fn url_password(value: &str) -> Result<String> {
    Url::parse(value)?
        .password()
        .map(str::to_owned)
        .context("role URL is missing a password")
}
