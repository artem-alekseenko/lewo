//! T290 migration rollback rehearsal (`profile_postgres_*`).
//!
//! Authors the `profile_postgres_*` acceptance functions for
//! `deploy/scripts/migration-rollback-rehearsal.sh`. The suite covers fixture
//! family `migration/rollback-restore` for FR-SCR-010 and Migration Requirements:
//! empty-database compatibility, preservation of accepted LanguageSet versions,
//! operation outcomes, assignments, and exposures, and a real language_sets
//! write-pause control when a prior runtime cannot read accepted state.
//!
//! Execution of archived evidence at `artifacts/recovery/rollback-report.md`
//! remains a later task.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use serde::Deserialize;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, require_pass, run_bounded_command,
};
use url::Url;

const REHEARSAL_SCRIPT: &str = "deploy/scripts/migration-rollback-rehearsal.sh";
const TOPOLOGY_TIMEOUT: Duration = Duration::from_secs(60);
const REHEARSAL_TIMEOUT: Duration = Duration::from_secs(600);
const REQUIRED_POSTGRES_MAJOR: u32 = 18;
const REQUIRED_CONTRACT_MAJOR: u32 = 1;
const TOPOLOGY_MARKER: &str = "topology-only checks complete";
const PRESERVE_MARKER: &str =
    "accepted LanguageSet versions, operations, assignments, and exposures preserved";
const WRITE_PAUSE_MARKER: &str =
    "writes paused before rollback because prior runtime cannot read accepted state";
const WRITE_DENIED_MARKER: &str =
    "paused profile writes fail closed via language_sets write-pause control";
const WRITE_RESUMED_MARKER: &str =
    "profile writes resume through the open language_sets write-pause control";
const WRITE_PAUSE_ERROR: &str =
    "profile writes are paused because prior runtime cannot read accepted state";
const EMPTY_MARKER: &str = "empty-database migration compatibility";
const REPORT_SCHEMA: &str = "lewo-language-profile-rollback-rehearsal/v1";

struct IsolatedLibpq {
    host: String,
    port: String,
    user: String,
    password: String,
    database: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RollbackRehearsalReport {
    schema_version: String,
    result: String,
    postgres_major: u32,
    contract_major: u32,
    empty_database_compatible: bool,
    accepted_state_preserved: bool,
    writes_paused_before_rollback: bool,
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

fn hook_text(output: &str, key: &str) -> Result<String> {
    let prefix = format!("ROLLBACK_REHEARSAL_HOOK {key}=");
    for line in output.lines() {
        if let Some(value) = line.trim().strip_prefix(&prefix) {
            return Ok(value.to_owned());
        }
    }
    bail!("missing rollback rehearsal hook {key}");
}

fn hook_value(output: &str, key: &str) -> Result<u64> {
    hook_text(output, key)?
        .parse::<u64>()
        .with_context(|| format!("parse rollback rehearsal hook {key}"))
}

fn report_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "lewo-rollback-rehearsal-{}-{nanos}.json",
        std::process::id()
    ))
}

fn read_report(path: &Path) -> Result<RollbackRehearsalReport> {
    let body = std::fs::read_to_string(path).context("read rollback rehearsal report")?;
    serde_json::from_str(&body).context("parse rollback rehearsal report JSON")
}

fn ensure_script_present(root: &Path) -> Result<PathBuf> {
    let script = root.join(REHEARSAL_SCRIPT);
    ensure!(
        script.is_file(),
        "rollback rehearsal script missing at {}",
        script.display()
    );
    Ok(script)
}

#[tokio::test]
async fn profile_postgres_rollback_rehearsal_script_topology() -> Result<()> {
    let root = repo_root()?;
    let script = ensure_script_present(&root)?;
    let invoked = run_bounded_command(
        REHEARSAL_SCRIPT,
        &["--topology-only"],
        &[],
        Some(&root),
        TOPOLOGY_TIMEOUT,
    )
    .await
    .context("invoke deploy/scripts/migration-rollback-rehearsal.sh --topology-only")?;
    ensure!(
        invoked.program == REHEARSAL_SCRIPT,
        "topology harness must execute exact command {REHEARSAL_SCRIPT}"
    );
    let passed = require_pass(invoked, TOPOLOGY_MARKER).map_err(anyhow::Error::from)?;
    let combined = format!("{}\n{}", passed.stdout, passed.stderr);
    ensure!(
        combined
            .contains("write-pause control is attached to the profile language_sets write path"),
        "topology must require a language_sets write-pause control"
    );

    let script_body = std::fs::read_to_string(script)
        .context("read rollback rehearsal script for write-pause policy")?;
    ensure!(
        !script_body.contains("SET default_transaction_read_only = on"),
        "write-denial probe must not independently enable default_transaction_read_only"
    );
    ensure!(
        script_body.contains("BEFORE INSERT ON language_profile.language_sets"),
        "write-pause control must attach to language_profile.language_sets inserts"
    );
    ensure!(
        script_body.contains(WRITE_PAUSE_ERROR),
        "write-pause control must reject writes with a distinctive pause error"
    );
    Ok(())
}

#[tokio::test]
async fn profile_postgres_rollback_rehearsal_preserves_accepted_versions_operations_assignments_exposures()
-> Result<()> {
    let root = repo_root()?;
    ensure_script_present(&root)?;

    let env = PostgresTestEnv::start()
        .await
        .context("start isolated PostgreSQL 18.4 for rollback rehearsal")?;
    let db = env
        .create_isolated_database("rollback_rehearsal")
        .await
        .context("create isolated rollback rehearsal database")?;
    migrate(&db).await?;

    let libpq = isolated_libpq(&db)?;
    let report = report_path();
    let report_display = report
        .to_str()
        .context("rollback report path must be UTF-8")?
        .to_owned();

    let envs = [
        ("LEWO_ROLLBACK_PGHOST", libpq.host.as_str()),
        ("LEWO_ROLLBACK_PGPORT", libpq.port.as_str()),
        ("LEWO_ROLLBACK_PGUSER", libpq.user.as_str()),
        ("LEWO_ROLLBACK_PGDATABASE", libpq.database.as_str()),
        ("LEWO_POSTGRES_PASSWORD", libpq.password.as_str()),
        ("PGPASSWORD", libpq.password.as_str()),
        ("LEWO_ROLLBACK_REPORT_PATH", report_display.as_str()),
    ];

    let invoked = run_bounded_command(REHEARSAL_SCRIPT, &[], &envs, Some(&root), REHEARSAL_TIMEOUT)
        .await
        .context("invoke deploy/scripts/migration-rollback-rehearsal.sh")?;
    ensure!(
        invoked.program == REHEARSAL_SCRIPT,
        "rollback harness must execute exact command {REHEARSAL_SCRIPT}"
    );
    let passed = require_pass(invoked, PRESERVE_MARKER).map_err(anyhow::Error::from)?;
    let combined = format!("{}\n{}", passed.stdout, passed.stderr);
    ensure!(
        combined.contains(EMPTY_MARKER),
        "rehearsal must prove empty-database migration compatibility"
    );
    ensure!(
        combined.contains(WRITE_PAUSE_MARKER),
        "rehearsal must pause writes before rollback when the prior runtime cannot read accepted state"
    );
    ensure!(
        combined.contains(WRITE_DENIED_MARKER),
        "rehearsal must reject a normal language_sets insert because the write-pause control is active"
    );
    ensure!(
        combined.contains(WRITE_PAUSE_ERROR),
        "write denial must cite the profile write-pause control error"
    );
    ensure!(
        combined.contains(WRITE_RESUMED_MARKER),
        "rehearsal must resume profile writes only after rollback compatibility and accepted-state preservation"
    );
    ensure!(
        !combined
            .to_ascii_lowercase()
            .contains("read-only transaction"),
        "write denial must not use an independent session read-only probe"
    );

    let result = hook_text(&combined, "result")?;
    let postgres_major = hook_value(&combined, "postgres_major")?;
    let contract_major = hook_value(&combined, "contract_major")?;
    let empty_compatible = hook_text(&combined, "empty_compatible")?;
    let preserved = hook_text(&combined, "accepted_state_preserved")?;
    let writes_paused = hook_text(&combined, "writes_paused_before_rollback")?;
    let versions_digest = hook_text(&combined, "versions_digest")?;
    let operations_digest = hook_text(&combined, "operations_digest")?;
    let assignments_digest = hook_text(&combined, "assignments_digest")?;
    let exposures_digest = hook_text(&combined, "exposures_digest")?;

    ensure!(
        result == "pass",
        "rollback rehearsal hook result must be pass"
    );
    ensure!(
        postgres_major == u64::from(REQUIRED_POSTGRES_MAJOR),
        "rollback hook postgres_major must be {REQUIRED_POSTGRES_MAJOR}, got {postgres_major}"
    );
    ensure!(
        contract_major == u64::from(REQUIRED_CONTRACT_MAJOR),
        "FR-SCR-010 contract major must remain {REQUIRED_CONTRACT_MAJOR}, got {contract_major}"
    );
    ensure!(
        empty_compatible == "true",
        "empty-database compatibility hook must be true"
    );
    ensure!(
        preserved == "true",
        "accepted-state preservation hook must be true"
    );
    ensure!(writes_paused == "true", "write-pause hook must be true");
    ensure!(
        versions_digest.len() == 32
            && operations_digest.len() == 32
            && assignments_digest.len() == 32
            && exposures_digest.len() == 32,
        "accepted-state fingerprints must be MD5 hex digests"
    );

    let report_body = read_report(&report)?;
    let _ = std::fs::remove_file(&report);
    ensure!(
        report_body.schema_version == REPORT_SCHEMA,
        "rollback report schema must be {REPORT_SCHEMA}"
    );
    ensure!(
        report_body.result == "pass",
        "rollback report result must be pass"
    );
    ensure!(
        report_body.postgres_major == REQUIRED_POSTGRES_MAJOR,
        "rollback report postgresMajor must be {REQUIRED_POSTGRES_MAJOR}"
    );
    ensure!(
        report_body.contract_major == REQUIRED_CONTRACT_MAJOR,
        "rollback report contractMajor must be {REQUIRED_CONTRACT_MAJOR}"
    );
    ensure!(
        report_body.empty_database_compatible
            && report_body.accepted_state_preserved
            && report_body.writes_paused_before_rollback,
        "rollback report must record empty compatibility, preservation, and write pause"
    );

    db.cleanup()
        .await
        .context("cleanup isolated rollback rehearsal database")?;
    drop(env);
    Ok(())
}
