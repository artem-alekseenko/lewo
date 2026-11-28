//! Runtime-only SQLx schema preparation for the PostgreSQL 18.4 probe.
//!
//! Exact command:
//! `cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare`
//!
//! This binary MUST NOT use `query!`, `query_as!`, or other compile-time database macros.
//! It prepares a fresh (or existing) probe database so `sqlx_pg18` can compile its macros.

use anyhow::{Context, Result, bail};
use sqlx::postgres::PgPoolOptions;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(run())
    {
        Ok(()) => {
            println!("sqlx_pg18_prepare: PASS");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("sqlx_pg18_prepare: FAIL: {err:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://probe:probe@127.0.0.1:55432/probe".to_owned());

    println!("candidate_sqlx=0.9.1");
    println!("database_url_host_port={}", redact_url(&database_url));

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&database_url)
        .await
        .context("connection establishment")?;
    pass("connection_establishment");

    // Runtime-only query API (no compile-time macros).
    let version: (String,) = sqlx::query_as("SELECT version()")
        .fetch_one(&pool)
        .await
        .context("select version")?;
    println!("postgresql_version={}", version.0);
    if !version.0.contains("PostgreSQL 18.4") {
        bail!("expected PostgreSQL 18.4, got: {}", version.0);
    }
    pass("postgresql_18_4");

    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
    sqlx::migrate::Migrator::new(migrations_dir.clone())
        .await
        .context("load migrations")?
        .run(&pool)
        .await
        .context("apply migrations")?;
    pass("migrations_applied");

    // Idempotent second run on the same database.
    sqlx::migrate::Migrator::new(migrations_dir)
        .await
        .context("reload migrations")?
        .run(&pool)
        .await
        .context("re-apply migrations")?;
    pass("migrations_idempotent");

    Ok(())
}

fn pass(name: &str) {
    println!("case={name} result=pass");
}

fn redact_url(url: &str) -> String {
    if let Some(at) = url.find('@') {
        format!("postgres://***@{}", &url[at + 1..])
    } else {
        url.to_owned()
    }
}
