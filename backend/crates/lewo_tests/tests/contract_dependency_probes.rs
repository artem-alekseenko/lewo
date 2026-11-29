//! Retained Phase 2 dependency-probe regressions (`contract_*`).
//!
//! Invokes the standalone probe binaries instead of copying their implementations.
//! Firebase web SDK regression remains the Vitest probe (see `lewo_tests` README).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use test_support::{FixtureLoader, PostgresTestEnv, ensure_dir, require_pass, run_bounded_command};

const PROBE_MANIFEST: &str = "backend/dependency-probes/Cargo.toml";
const PROBE_TIMEOUT: Duration = Duration::from_secs(600);
const LIGHT_PROBE_TIMEOUT: Duration = Duration::from_secs(180);

/// Serializes retained Cargo probe subprocesses that share `target-regression`.
static PROBE_CARGO_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn repo_root() -> Result<PathBuf> {
    Ok(FixtureLoader::from_repo_root()?.repo_root().to_path_buf())
}

fn probe_manifest(root: &Path) -> PathBuf {
    root.join(PROBE_MANIFEST)
}

fn cargo_bin() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned())
}

async fn reset_regression_target(target_dir: &Path) -> Result<()> {
    if tokio::fs::try_exists(target_dir)
        .await
        .with_context(|| format!("check exists {}", target_dir.display()))?
    {
        tokio::fs::remove_dir_all(target_dir)
            .await
            .with_context(|| format!("remove regression target {}", target_dir.display()))?;
    }
    ensure_dir(target_dir).await?;
    Ok(())
}

#[tokio::test]
async fn contract_dependency_probe_sqlx_pg19_clean_bootstrap() -> Result<()> {
    let _probe_cargo_guard = PROBE_CARGO_LOCK.lock().await;

    let root = repo_root()?;
    let manifest = probe_manifest(&root);
    let target_dir = root.join("backend/dependency-probes/target-regression");
    reset_regression_target(&target_dir).await?;

    let env = PostgresTestEnv::start()
        .await
        .context("start isolated PostgreSQL 19.0 for SQLx probe")?;
    let db = env
        .create_isolated_database("sqlx_probe")
        .await
        .context("create isolated database for SQLx probe")?;

    let database_url = db.database_url();
    let target_dir_str = target_dir
        .to_str()
        .context("target-regression path must be UTF-8")?;
    let manifest_str = manifest
        .to_str()
        .context("probe manifest path must be UTF-8")?;

    let envs = [
        ("DATABASE_URL", database_url.as_str()),
        ("CARGO_TARGET_DIR", target_dir_str),
    ];

    let prepare = run_bounded_command(
        cargo_bin(),
        &[
            "run",
            "--locked",
            "--manifest-path",
            manifest_str,
            "--bin",
            "sqlx_pg19_prepare",
        ],
        &envs,
        Some(&root),
        PROBE_TIMEOUT,
    )
    .await
    .context("invoke sqlx_pg19_prepare")?;
    require_pass(prepare, "sqlx_pg19_prepare: PASS").map_err(anyhow::Error::from)?;

    let probe = run_bounded_command(
        cargo_bin(),
        &[
            "run",
            "--locked",
            "--manifest-path",
            manifest_str,
            "--bin",
            "sqlx_pg19",
        ],
        &envs,
        Some(&root),
        PROBE_TIMEOUT,
    )
    .await
    .context("invoke sqlx_pg19")?;
    require_pass(probe, "sqlx_pg19: PASS").map_err(anyhow::Error::from)?;

    db.cleanup().await.context("cleanup isolated database")?;
    // `env` drop stops the testcontainer; no leftover container after success.
    drop(env);
    Ok(())
}

#[tokio::test]
async fn contract_dependency_probe_jwt_rs256() -> Result<()> {
    let _probe_cargo_guard = PROBE_CARGO_LOCK.lock().await;

    let root = repo_root()?;
    let manifest = probe_manifest(&root);
    let target_dir = root.join("backend/dependency-probes/target-regression");
    ensure_dir(&target_dir).await?;

    let manifest_str = manifest
        .to_str()
        .context("probe manifest path must be UTF-8")?;
    let target_dir_str = target_dir
        .to_str()
        .context("target-regression path must be UTF-8")?;

    let result = run_bounded_command(
        cargo_bin(),
        &[
            "run",
            "--locked",
            "--manifest-path",
            manifest_str,
            "--bin",
            "jwt_rs256",
        ],
        &[("CARGO_TARGET_DIR", target_dir_str)],
        Some(&root),
        LIGHT_PROBE_TIMEOUT,
    )
    .await
    .context("invoke jwt_rs256")?;
    require_pass(result, "jwt_rs256: PASS").map_err(anyhow::Error::from)?;
    Ok(())
}

#[tokio::test]
async fn contract_dependency_probe_json_schema_draft2020() -> Result<()> {
    let _probe_cargo_guard = PROBE_CARGO_LOCK.lock().await;

    let root = repo_root()?;
    let manifest = probe_manifest(&root);
    let target_dir = root.join("backend/dependency-probes/target-regression");
    ensure_dir(&target_dir).await?;

    let schema_dir =
        root.join("specs/001-language-profile-onboarding/contracts/generated/json-schema");
    if !schema_dir.is_dir() {
        bail!(
            "contract JSON Schema directory missing at {} (cwd-independent path from repo root)",
            schema_dir.display()
        );
    }

    let manifest_str = manifest
        .to_str()
        .context("probe manifest path must be UTF-8")?;
    let target_dir_str = target_dir
        .to_str()
        .context("target-regression path must be UTF-8")?;
    let schema_dir_str = schema_dir
        .to_str()
        .context("schema dir path must be UTF-8")?;

    let result = run_bounded_command(
        cargo_bin(),
        &[
            "run",
            "--locked",
            "--manifest-path",
            manifest_str,
            "--bin",
            "json_schema_draft2020",
        ],
        &[
            ("CARGO_TARGET_DIR", target_dir_str),
            ("CONTRACTS_JSON_SCHEMA_DIR", schema_dir_str),
        ],
        Some(&root),
        LIGHT_PROBE_TIMEOUT,
    )
    .await
    .context("invoke json_schema_draft2020")?;
    require_pass(result, "json_schema_draft2020: PASS").map_err(anyhow::Error::from)?;
    Ok(())
}
