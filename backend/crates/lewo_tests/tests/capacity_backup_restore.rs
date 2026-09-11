//! T289 backup/restore RPO/RTO integration (`retention_*`).
//!
//! Executes the exact command `deploy/scripts/restore-test.sh` against an isolated
//! PostgreSQL 18.4 database after reviewed migrations (fixture family
//! `migration/rollback-restore`) and asserts the script's measurement hooks for
//! RPO ≤ 24h and RTO ≤ 4h (quickstart §11, ADR-0006).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use serde::Deserialize;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, require_pass, run_bounded_command,
};
use url::Url;

const RESTORE_SCRIPT: &str = "deploy/scripts/restore-test.sh";
const RESTORE_TIMEOUT: Duration = Duration::from_secs(600);
const RPO_MAX_SECONDS: u64 = 24 * 60 * 60;
const RTO_MAX_SECONDS: u64 = 4 * 60 * 60;
const REQUIRED_POSTGRES_MAJOR: u32 = 18;
const PASS_MARKER: &str = "RPO<=24h and RTO<=4h measurement hooks";
const REPORT_SCHEMA: &str = "lewo-language-profile-restore-test/v1";

struct IsolatedLibpq {
    host: String,
    port: String,
    user: String,
    password: String,
    database: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreTestReport {
    schema_version: String,
    result: String,
    postgres_major: u32,
    rpo_seconds: u64,
    rto_seconds: u64,
    rpo_max_seconds: u64,
    rto_max_seconds: u64,
    isolated_target: bool,
}

fn repo_root() -> Result<PathBuf> {
    Ok(FixtureLoader::from_repo_root()?.repo_root().to_path_buf())
}

fn isolated_libpq(db: &IsolatedDatabase) -> Result<IsolatedLibpq> {
    let url = Url::parse(&db.database_url()).context("parse isolated database URL")?;
    let host = url
        .host_str()
        .context("isolated database URL is missing a host")?
        .to_owned();
    let port = url.port().unwrap_or(5432).to_string();
    let user = url.username().to_owned();
    ensure!(
        !user.is_empty(),
        "isolated database URL is missing a username"
    );
    let password = url
        .password()
        .context("isolated database URL is missing a password")?
        .to_owned();
    let database = url.path().trim_start_matches('/').to_owned();
    ensure!(
        !database.is_empty(),
        "isolated database URL is missing a database name"
    );
    Ok(IsolatedLibpq {
        host,
        port,
        user,
        password,
        database,
    })
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations for migration/rollback-restore")?;
    Ok(())
}

fn hook_value(output: &str, key: &str) -> Result<u64> {
    let prefix = format!("RESTORE_TEST_HOOK {key}=");
    for line in output.lines() {
        if let Some(value) = line.trim().strip_prefix(&prefix) {
            return value
                .parse::<u64>()
                .with_context(|| format!("parse measurement hook {key}"));
        }
    }
    bail!("missing restore measurement hook {key}");
}

fn hook_text(output: &str, key: &str) -> Result<String> {
    let prefix = format!("RESTORE_TEST_HOOK {key}=");
    for line in output.lines() {
        if let Some(value) = line.trim().strip_prefix(&prefix) {
            return Ok(value.to_owned());
        }
    }
    bail!("missing restore measurement hook {key}");
}

fn report_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "lewo-restore-report-{}-{nanos}.json",
        std::process::id()
    ))
}

fn read_report(path: &Path) -> Result<RestoreTestReport> {
    let body = std::fs::read_to_string(path).context("read restore-test report")?;
    serde_json::from_str(&body).context("parse restore-test report JSON")
}

fn assert_rpo_rto_bounds(rpo_seconds: u64, rto_seconds: u64) -> Result<()> {
    ensure!(
        rpo_seconds <= RPO_MAX_SECONDS,
        "RPO {rpo_seconds}s exceeds {RPO_MAX_SECONDS}s (24h)"
    );
    ensure!(
        rto_seconds <= RTO_MAX_SECONDS,
        "RTO {rto_seconds}s exceeds {RTO_MAX_SECONDS}s (4h)"
    );
    Ok(())
}

#[tokio::test]
async fn retention_backup_restore_rpo_rto_hooks() -> Result<()> {
    let root = repo_root()?;
    let script = root.join(RESTORE_SCRIPT);
    ensure!(
        script.is_file(),
        "restore-test script missing at {}",
        script.display()
    );

    let env = PostgresTestEnv::start()
        .await
        .context("start isolated PostgreSQL 18.4 for backup/restore")?;
    let db = env
        .create_isolated_database("restore_rpo_rto")
        .await
        .context("create isolated restore target database")?;
    migrate(&db).await?;

    let libpq = isolated_libpq(&db)?;
    let report = report_path();
    let report_display = report
        .to_str()
        .context("restore report path must be UTF-8")?
        .to_owned();

    let envs = [
        ("LEWO_RESTORE_PGHOST", libpq.host.as_str()),
        ("LEWO_RESTORE_PGPORT", libpq.port.as_str()),
        ("LEWO_RESTORE_PGUSER", libpq.user.as_str()),
        ("LEWO_RESTORE_PGDATABASE", libpq.database.as_str()),
        ("LEWO_POSTGRES_PASSWORD", libpq.password.as_str()),
        ("PGPASSWORD", libpq.password.as_str()),
        ("LEWO_RESTORE_REPORT_PATH", report_display.as_str()),
    ];

    let invoked = run_bounded_command(RESTORE_SCRIPT, &[], &envs, Some(&root), RESTORE_TIMEOUT)
        .await
        .context("invoke deploy/scripts/restore-test.sh")?;
    ensure!(
        invoked.program == RESTORE_SCRIPT,
        "restore harness must execute exact command {RESTORE_SCRIPT}"
    );
    let passed = require_pass(invoked, PASS_MARKER).map_err(anyhow::Error::from)?;
    let combined = format!("{}\n{}", passed.stdout, passed.stderr);

    let rpo_seconds = hook_value(&combined, "rpo_seconds")?;
    let rto_seconds = hook_value(&combined, "rto_seconds")?;
    let rpo_max_seconds = hook_value(&combined, "rpo_max_seconds")?;
    let rto_max_seconds = hook_value(&combined, "rto_max_seconds")?;
    let postgres_major = hook_value(&combined, "postgres_major")?;
    let result = hook_text(&combined, "result")?;

    ensure!(
        rpo_max_seconds == RPO_MAX_SECONDS,
        "RPO hook ceiling must be {RPO_MAX_SECONDS}s, got {rpo_max_seconds}"
    );
    ensure!(
        rto_max_seconds == RTO_MAX_SECONDS,
        "RTO hook ceiling must be {RTO_MAX_SECONDS}s, got {rto_max_seconds}"
    );
    ensure!(
        postgres_major == u64::from(REQUIRED_POSTGRES_MAJOR),
        "restore hook postgres_major must be {REQUIRED_POSTGRES_MAJOR}, got {postgres_major}"
    );
    ensure!(
        result == "pass",
        "restore measurement hook result must be pass"
    );
    assert_rpo_rto_bounds(rpo_seconds, rto_seconds)?;

    let report_body = read_report(&report)?;
    let _ = std::fs::remove_file(&report);
    ensure!(
        report_body.schema_version == REPORT_SCHEMA,
        "restore report schema must be {REPORT_SCHEMA}"
    );
    ensure!(
        report_body.result == "pass",
        "restore report result must be pass"
    );
    ensure!(
        report_body.postgres_major == REQUIRED_POSTGRES_MAJOR,
        "restore report postgresMajor must be {REQUIRED_POSTGRES_MAJOR}"
    );
    ensure!(
        report_body.rpo_max_seconds == RPO_MAX_SECONDS
            && report_body.rto_max_seconds == RTO_MAX_SECONDS,
        "restore report must record RPO≤24h and RTO≤4h ceilings"
    );
    ensure!(
        report_body.rpo_seconds == rpo_seconds && report_body.rto_seconds == rto_seconds,
        "restore report timings must match measurement hooks"
    );
    ensure!(
        report_body.isolated_target,
        "restore report must record an isolated target"
    );
    assert_rpo_rto_bounds(report_body.rpo_seconds, report_body.rto_seconds)?;

    db.cleanup()
        .await
        .context("cleanup isolated restore database")?;
    drop(env);
    Ok(())
}
