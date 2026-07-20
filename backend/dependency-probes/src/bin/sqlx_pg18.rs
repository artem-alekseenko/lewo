//! Standalone SQLx / PostgreSQL 18.4 dependency probe.
//!
//! Clean bootstrap (runtime prepare, then macro probe):
//! ```bash
//! export DATABASE_URL='postgres://probe:probe@127.0.0.1:55432/probe'
//! cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18_prepare
//! cargo run --locked --manifest-path backend/dependency-probes/Cargo.toml --bin sqlx_pg18
//! ```
//!
//! Compile-time `query!` / `query_as!` macros require `DATABASE_URL` at compile time and
//! the probe schema prepared by `sqlx_pg18_prepare` on that database.

use anyhow::{Context, Result, bail};
use sqlx::postgres::{PgPoolOptions, PgRow};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, sqlx::FromRow, PartialEq, Eq)]
struct ProbeItem {
    id: i64,
    label: String,
    note: Option<String>,
    status: String,
    tags: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct MacroProbeRow {
    id: i64,
    label: String,
    note: Option<String>,
    status: String,
    tags: Vec<String>,
}

fn main() -> ExitCode {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(run())
    {
        Ok(()) => {
            println!("sqlx_pg18: PASS");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("sqlx_pg18: FAIL: {err:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://probe:probe@127.0.0.1:55432/probe".to_owned());

    println!("candidate_sqlx=0.9.0");
    println!("database_url_host_port={}", redact_url(&database_url));

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .context("connection establishment")?;
    pass("connection_establishment");

    let version: String = sqlx::query_scalar("SELECT version()")
        .fetch_one(&pool)
        .await
        .context("select version")?;
    println!("postgresql_version={version}");
    if !version.contains("PostgreSQL 18.4") {
        bail!("expected PostgreSQL 18.4, got: {version}");
    }
    pass("postgresql_18_4");

    run_migrations(&pool).await?;
    pass("migrations");

    exercise_nullable_enum_array(&pool).await?;
    pass("runtime_nullable_enum_array_typed_decode");

    exercise_transaction_commit_and_rollback(&pool).await?;
    pass("runtime_transactions_and_rollback");

    exercise_locking(&pool).await?;
    pass("runtime_for_update_and_skip_locked");

    exercise_compile_time_macros(&pool).await?;
    pass("compile_time_macros");

    Ok(())
}

async fn run_migrations(pool: &PgPool) -> Result<()> {
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
    sqlx::migrate::Migrator::new(migrations_dir)
        .await
        .context("load migrations")?
        .run(pool)
        .await
        .context("apply migrations")?;

    // Idempotent second run.
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
    sqlx::migrate::Migrator::new(migrations_dir)
        .await
        .context("reload migrations")?
        .run(pool)
        .await
        .context("re-apply migrations")?;
    Ok(())
}

async fn exercise_nullable_enum_array(pool: &PgPool) -> Result<()> {
    sqlx::query("TRUNCATE probe_items RESTART IDENTITY")
        .execute(pool)
        .await?;

    let id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO probe_items (label, note, status, tags)
        VALUES ($1, $2, $3::probe_status, $4)
        RETURNING id
        "#,
    )
    .bind("alpha")
    .bind(None::<String>)
    .bind("active")
    .bind(&["a".to_owned(), "b".to_owned()][..])
    .fetch_one(pool)
    .await?;

    let row: ProbeItem = sqlx::query_as(
        r#"
        SELECT id, label, note, status::text AS status, tags
        FROM probe_items
        WHERE id = $1
        "#,
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .context("typed query decoding")?;

    assert_eq!(row.label, "alpha");
    assert_eq!(row.note, None);
    assert_eq!(row.status, "active");
    assert_eq!(row.tags, vec!["a".to_owned(), "b".to_owned()]);

    let null_note: Option<String> =
        sqlx::query_scalar("SELECT note FROM probe_items WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await?;
    assert!(null_note.is_none());
    Ok(())
}

async fn exercise_transaction_commit_and_rollback(pool: &PgPool) -> Result<()> {
    {
        let mut tx: Transaction<'_, Postgres> = pool.begin().await?;
        sqlx::query(
            r#"
            INSERT INTO probe_items (label, note, status, tags)
            VALUES ('committed', 'ok', 'pending', ARRAY['tx']::text[])
            "#,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }

    let committed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM probe_items WHERE label = 'committed'")
            .fetch_one(pool)
            .await?;
    assert_eq!(committed, 1);

    {
        let mut tx = pool.begin().await?;
        sqlx::query(
            r#"
            INSERT INTO probe_items (label, note, status, tags)
            VALUES ('rolled_back', 'nope', 'closed', ARRAY['rb']::text[])
            "#,
        )
        .execute(&mut *tx)
        .await?;
        tx.rollback().await?;
    }

    let rolled: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM probe_items WHERE label = 'rolled_back'")
            .fetch_one(pool)
            .await?;
    assert_eq!(rolled, 0);
    Ok(())
}

async fn exercise_locking(pool: &PgPool) -> Result<()> {
    let mut tx1 = pool.begin().await?;
    let locked: PgRow = sqlx::query(
        r#"
        SELECT id, label
        FROM probe_items
        WHERE label = 'committed'
        FOR UPDATE
        "#,
    )
    .fetch_one(&mut *tx1)
    .await
    .context("FOR UPDATE")?;
    assert_eq!(locked.get::<String, _>("label"), "committed");

    let mut tx2 = pool.begin().await?;
    let skipped: Option<(i64, String)> = sqlx::query_as(
        r#"
        SELECT id, label
        FROM probe_items
        WHERE label = 'committed'
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .fetch_optional(&mut *tx2)
    .await
    .context("FOR UPDATE SKIP LOCKED")?;
    assert!(
        skipped.is_none(),
        "SKIP LOCKED must skip the row held by tx1"
    );

    // Unlock and confirm SKIP LOCKED can acquire afterward.
    tx1.commit().await?;
    let acquired: (i64, String) = sqlx::query_as(
        r#"
        SELECT id, label
        FROM probe_items
        WHERE label = 'committed'
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .fetch_one(&mut *tx2)
    .await?;
    assert_eq!(acquired.1, "committed");
    tx2.commit().await?;
    Ok(())
}

/// Compile-time macro coverage: `query!` and `query_as!` against PostgreSQL 18.4.
async fn exercise_compile_time_macros(pool: &PgPool) -> Result<()> {
    // Seed a dedicated row for macro queries (typed parameters + returned columns).
    let label = "macro_row";
    let tags = vec!["m1".to_owned(), "m2".to_owned()];
    let status_text = "active";
    let inserted = sqlx::query!(
        r#"
        INSERT INTO probe_items (label, note, status, tags)
        VALUES ($1, $2, ($3::text)::probe_status, $4)
        RETURNING id, label, note, status::text AS "status!", tags
        "#,
        label,
        None::<String>,
        status_text,
        &tags[..]
    )
    .fetch_one(pool)
    .await
    .context("query! insert with typed params / nullable / enum cast / array")?;

    assert_eq!(inserted.label, label);
    assert_eq!(inserted.note, None);
    assert_eq!(inserted.status, "active");
    assert_eq!(inserted.tags, tags);
    pass("compile_time_query_macro_nullable_enum_array_params");

    let row = sqlx::query_as!(
        MacroProbeRow,
        r#"
        SELECT
            id,
            label,
            note,
            status::text AS "status!",
            tags
        FROM probe_items
        WHERE id = $1 AND label = $2
        "#,
        inserted.id,
        label
    )
    .fetch_one(pool)
    .await
    .context("query_as! typed decode")?;

    assert_eq!(
        row,
        MacroProbeRow {
            id: inserted.id,
            label: label.to_owned(),
            note: None,
            status: "active".to_owned(),
            tags,
        }
    );
    pass("compile_time_query_as_macro_typed_columns");

    Ok(())
}

fn pass(name: &str) {
    println!("case={name} result=pass");
}

fn redact_url(url: &str) -> String {
    // Avoid printing credentials in probe logs.
    if let Some(at) = url.find('@') {
        format!("postgres://***@{}", &url[at + 1..])
    } else {
        url.to_owned()
    }
}
