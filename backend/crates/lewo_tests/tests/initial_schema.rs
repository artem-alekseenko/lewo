//! Feature 031 T005 (FR-007, AC-US2-001): a database built from the migrations as they were
//! before feature 031 (`fixtures/migrations-before-031`, a byte copy of the 44 files) must have
//! the same schema as one built by the reviewed migrator.
//!
//! Compared per object, by name: tables, columns with type, default and nullability (not their
//! order), constraints, indexes, functions and triggers. Comments are not compared.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const USER_SCHEMAS: &str = "n.nspname NOT IN ('pg_catalog', 'information_schema') \
     AND n.nspname NOT LIKE 'pg\\_toast%' AND n.nspname NOT LIKE 'pg\\_temp%'";

/// Migrator over the copy of the old files, in the same global order as the reviewed one.
fn migrator_before_031() -> Migrator {
    let parts = [
        sqlx::migrate!("fixtures/migrations-before-031/identity_access"),
        sqlx::migrate!("fixtures/migrations-before-031/language_profile"),
        sqlx::migrate!("fixtures/migrations-before-031/onboarding"),
        sqlx::migrate!("fixtures/migrations-before-031/_roles"),
        sqlx::migrate!("fixtures/migrations-before-031/account_policy"),
        sqlx::migrate!("fixtures/migrations-before-031/knowledge"),
        sqlx::migrate!("fixtures/migrations-before-031/learning"),
    ];
    let mut migrations = Vec::new();
    for part in parts {
        migrations.extend(part.migrations.iter().cloned());
    }
    migrations.sort();
    let versions: BTreeSet<i64> = migrations.iter().map(|m| m.version).collect();
    assert_eq!(versions.len(), migrations.len(), "duplicate old version");
    assert_eq!(migrations.len(), 44, "the copy holds the 44 old files");
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator
}

async fn build_before_031(env: &PostgresTestEnv) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database("schema_before_031").await?;
    let pool = db.connect_pool().await?;
    migrator_before_031()
        .run(&pool)
        .await
        .context("apply the migrations before 031")?;
    Ok((db, pool))
}

async fn build_reviewed(env: &PostgresTestEnv) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database("schema_reviewed").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply the reviewed migrations")?;
    let pool = db.connect_pool().await?;
    Ok((db, pool))
}

/// Object key → definition. Keys start with the object kind.
type Snapshot = BTreeMap<String, String>;

fn snapshot_queries() -> Vec<(&'static str, String)> {
    vec![
        (
            "table",
            format!(
                "SELECT n.nspname || '.' || c.relname, c.relkind::text
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {USER_SCHEMAS}"
            ),
        ),
        (
            "column",
            format!(
                "SELECT n.nspname || '.' || c.relname || '.' || a.attname,
                        'type=' || pg_catalog.format_type(a.atttypid, a.atttypmod)
                        || ' default=' || coalesce(pg_catalog.pg_get_expr(d.adbin, d.adrelid), '-')
                        || ' not_null=' || a.attnotnull::text
                        || ' identity=' || a.attidentity::text
                        || ' generated=' || a.attgenerated::text
                   FROM pg_catalog.pg_attribute a
                   JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                   LEFT JOIN pg_catalog.pg_attrdef d
                          ON d.adrelid = a.attrelid AND d.adnum = a.attnum
                  WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND a.attnum > 0
                    AND NOT a.attisdropped AND {USER_SCHEMAS}"
            ),
        ),
        (
            "constraint",
            format!(
                "SELECT n.nspname || '.' || coalesce(c.relname, '-') || '.' || k.conname,
                        k.contype::text || ' ' || pg_catalog.pg_get_constraintdef(k.oid)
                        || ' deferrable=' || k.condeferrable::text
                        || ' deferred=' || k.condeferred::text
                   FROM pg_catalog.pg_constraint k
                   JOIN pg_catalog.pg_namespace n ON n.oid = k.connamespace
                   LEFT JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
                  WHERE {USER_SCHEMAS}"
            ),
        ),
        (
            "index",
            format!(
                "SELECT n.nspname || '.' || c.relname, pg_catalog.pg_get_indexdef(c.oid)
                   FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE c.relkind IN ('i', 'I') AND {USER_SCHEMAS}"
            ),
        ),
        (
            "function",
            format!(
                "SELECT n.nspname || '.' || p.proname
                        || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')',
                        CASE WHEN p.prokind IN ('f', 'p')
                             THEN pg_catalog.pg_get_functiondef(p.oid)
                             ELSE p.prokind::text END
                   FROM pg_catalog.pg_proc p
                   JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                  WHERE {USER_SCHEMAS}"
            ),
        ),
        (
            "trigger",
            format!(
                "SELECT n.nspname || '.' || c.relname || '.' || t.tgname,
                        pg_catalog.pg_get_triggerdef(t.oid) || ' enabled=' || t.tgenabled::text
                   FROM pg_catalog.pg_trigger t
                   JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                  WHERE NOT t.tgisinternal AND {USER_SCHEMAS}"
            ),
        ),
    ]
}

async fn snapshot(pool: &PgPool) -> Result<Snapshot> {
    let mut out = Snapshot::new();
    for (kind, query) in snapshot_queries() {
        let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(query))
            .fetch_all(pool)
            .await
            .with_context(|| format!("read {kind} snapshot"))?;
        for (name, definition) in rows {
            let key = format!("{kind} {name}");
            anyhow::ensure!(
                out.insert(key.clone(), definition).is_none(),
                "duplicate key {key}"
            );
        }
    }
    Ok(out)
}

/// One line per object that exists on one side only or differs.
fn differences(before_031: &Snapshot, reviewed: &Snapshot) -> Vec<String> {
    let keys: BTreeSet<&String> = before_031.keys().chain(reviewed.keys()).collect();
    keys.into_iter()
        .filter_map(|key| match (before_031.get(key), reviewed.get(key)) {
            (Some(_), None) => Some(format!("only before 031: {key}")),
            (None, Some(_)) => Some(format!("only reviewed: {key}")),
            (Some(old), Some(new)) if old != new => Some(format!(
                "changed: {key}\n  before 031: {old}\n  reviewed:   {new}"
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn initial_schema_matches_migrations_before_031() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (old_db, old_pool) = build_before_031(&env).await?;
    let (new_db, new_pool) = build_reviewed(&env).await?;

    let before_031 = snapshot(&old_pool).await?;
    let reviewed = snapshot(&new_pool).await?;
    for kind in [
        "table",
        "column",
        "constraint",
        "index",
        "function",
        "trigger",
    ] {
        assert!(
            before_031
                .keys()
                .any(|key| key.starts_with(&format!("{kind} "))),
            "the snapshot reads at least one {kind}"
        );
    }
    let found = differences(&before_031, &reviewed);
    assert!(
        found.is_empty(),
        "schema differences:\n{}",
        found.join("\n")
    );

    old_pool.close().await;
    new_pool.close().await;
    old_db.cleanup().await?;
    new_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn initial_schema_finds_one_altered_object() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (old_db, old_pool) = build_before_031(&env).await?;
    let (new_db, new_pool) = build_reviewed(&env).await?;

    sqlx::query(
        "ALTER TABLE identity_access.product_users ALTER COLUMN created_at SET DEFAULT now()",
    )
    .execute(&old_pool)
    .await
    .context("alter one column")?;

    let found = differences(&snapshot(&old_pool).await?, &snapshot(&new_pool).await?);
    assert_eq!(found.len(), 1, "differences:\n{}", found.join("\n"));
    assert!(
        found[0].starts_with("changed: column identity_access.product_users.created_at\n"),
        "unexpected difference: {}",
        found[0]
    );
    assert!(found[0].contains("default=now()"), "{}", found[0]);

    old_pool.close().await;
    new_pool.close().await;
    old_db.cleanup().await?;
    new_db.cleanup().await?;
    Ok(())
}
