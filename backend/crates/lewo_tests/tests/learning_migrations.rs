//! Feature 018 `learning` migrations (T009): forward replay of the 7xxx band through the
//! reviewed migrator, and the absence of any `learning` grant on schema `knowledge`.
//!
//! Spec Migration Requirements: replay on an empty database and on a database that
//! already holds the reviewed 1xxx–6xxx ledger with data. ADR 0002: `learning` reaches
//! `knowledge` only through the Rust port and the outbox, never through SQL.

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::reviewed_migrator;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgPoolOptions, PgQueryResult};
use test_support::{IsolatedDatabase, PostgresTestEnv};

const LEARNING_ROLE: &str = "lewo_learning";
const LEARNING_TABLES: &[&str] = &[
    "learning_audit_records",
    "learning_outbox",
    "learning_units",
    "unit_selections",
    "vocabulary_operations",
];
const OWNER: &str = "0190f5d2-0000-7000-8000-0000000000aa";
const CONCEPT: &str = "0190f5d2-0000-7000-8000-000000000201";

fn full_migrator() -> Result<Migrator> {
    reviewed_migrator().context("reviewed migrator")
}

/// Reviewed ledger before the `learning` band: 1xxx–6xxx only.
fn prior_ledger_migrator() -> Result<Migrator> {
    let migrations: Vec<_> = full_migrator()?
        .migrations
        .iter()
        .filter(|migration| migration.version < 7000)
        .cloned()
        .collect();
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_locking(true);
    Ok(migrator)
}

async fn applied_versions(pool: &PgPool) -> Result<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT version FROM public._sqlx_migrations ORDER BY version")
            .fetch_all(pool)
            .await?,
    )
}

/// Pool whose sessions run as one capability role (`set_role` is a fixed statement).
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                sqlx::query(set_role).execute(&mut *connection).await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect pool after {set_role}"))
}

fn assert_sql_state(result: sqlx::Result<PgQueryResult>, state: &str, what: &str) {
    let err = result.expect_err(what);
    let code = err.as_database_error().and_then(|e| e.code());
    assert_eq!(code.as_deref(), Some(state), "{what}: {err}");
}

async fn insert_unit(pool: &PgPool, unit_id: &str) -> sqlx::Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO learning.learning_units (unit_id, product_user_id, concept_id,
             language_set_id, language_set_version, typed_lang, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid,
                 '0190f5d2-0000-7000-8000-000000000301'::uuid, 1, 'en', now())",
    )
    .bind(unit_id)
    .bind(OWNER)
    .bind(CONCEPT)
    .execute(pool)
    .await
}

/// Snapshot of every ACL on schema `knowledge` and its relations.
async fn knowledge_acl(pool: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT 'schema:' || COALESCE(n.nspacl::text, '')
           FROM pg_catalog.pg_namespace n WHERE n.nspname = 'knowledge'
         UNION ALL
         SELECT c.relname::text || ':' || COALESCE(c.relacl::text, '')
           FROM pg_catalog.pg_class c
           JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = 'knowledge'
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await?)
}

async fn assert_learning_schema(pool: &PgPool) -> Result<()> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = 'learning' ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(tables, LEARNING_TABLES, "unexpected learning table set");

    let foreign_fks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM pg_catalog.pg_constraint c
           JOIN pg_catalog.pg_namespace own ON own.oid = c.connamespace
           JOIN pg_catalog.pg_class ref ON ref.oid = c.confrelid
           JOIN pg_catalog.pg_namespace refns ON refns.oid = ref.relnamespace
          WHERE c.contype = 'f' AND own.nspname = 'learning'
            AND refns.nspname <> 'learning'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(foreign_fks, 0, "learning must not reference other schemas");

    let unsafe_role: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM pg_catalog.pg_roles
          WHERE rolname = $1
            AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                 OR rolreplication OR rolbypassrls)",
    )
    .bind(LEARNING_ROLE)
    .fetch_one(pool)
    .await?;
    assert_eq!(unsafe_role, 0, "lewo_learning must be a plain NOLOGIN role");
    Ok(())
}

/// No privilege of `lewo_learning` on schema `knowledge`, its tables or their columns,
/// and no privilege of the knowledge roles on schema `learning`.
async fn assert_no_cross_schema_grants(pool: &PgPool) -> Result<()> {
    for (role, schema) in [
        (LEARNING_ROLE, "knowledge"),
        ("lewo_knowledge", "learning"),
        ("lewo_knowledge_import", "learning"),
    ] {
        for privilege in ["USAGE", "CREATE"] {
            let granted: bool = sqlx::query_scalar("SELECT has_schema_privilege($1, $2, $3)")
                .bind(role)
                .bind(schema)
                .bind(privilege)
                .fetch_one(pool)
                .await?;
            assert!(
                !granted,
                "{role} must not hold {privilege} on schema {schema}"
            );
        }
        let table_grants: Vec<String> = sqlx::query_scalar(
            "SELECT c.relname::text || ':' || p.privilege
               FROM pg_catalog.pg_class c
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
              CROSS JOIN unnest(ARRAY['SELECT', 'INSERT', 'UPDATE', 'DELETE', 'TRUNCATE',
                                      'REFERENCES', 'TRIGGER']) AS p(privilege)
              WHERE n.nspname = $2 AND c.relkind IN ('r', 'p')
                AND (has_table_privilege($1, c.oid, p.privilege)
                     OR CASE WHEN p.privilege IN ('SELECT', 'INSERT', 'UPDATE', 'REFERENCES')
                             THEN has_any_column_privilege($1, c.oid, p.privilege)
                             ELSE false END)
              ORDER BY 1",
        )
        .bind(role)
        .bind(schema)
        .fetch_all(pool)
        .await?;
        assert!(
            table_grants.is_empty(),
            "{role} must hold no privilege in schema {schema}: {table_grants:?}"
        );
    }
    Ok(())
}

#[test]
fn learning_migrations_versions_are_in_7xxx_band_and_registered() -> Result<()> {
    let learning = sqlx::migrate!("../../migrations/learning");
    ensure!(!learning.migrations.is_empty(), "no learning migrations");
    for migration in learning.migrations.iter() {
        assert_eq!(
            migration.version / 1000,
            7,
            "{} outside 7xxx",
            migration.version
        );
    }
    let reviewed: Vec<i64> = full_migrator()?
        .migrations
        .iter()
        .map(|m| m.version)
        .filter(|v| v / 1000 == 7)
        .collect();
    assert_eq!(reviewed, [7001, 7002]);
    Ok(())
}

#[tokio::test]
async fn learning_migrations_replay_on_empty_database() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("learning_mig_empty").await?;
    let pool = db.connect_pool().await?;
    full_migrator()?
        .run(&pool)
        .await
        .context("apply reviewed migrations")?;

    let expected: Vec<i64> = full_migrator()?
        .migrations
        .iter()
        .map(|m| m.version)
        .collect();
    assert_eq!(applied_versions(&pool).await?, expected);
    assert_learning_schema(&pool).await?;
    assert_no_cross_schema_grants(&pool).await?;

    // Re-running is a no-op that keeps the ledger unchanged.
    full_migrator()?.run(&pool).await?;
    assert_eq!(applied_versions(&pool).await?, expected);
    assert_learning_schema(&pool).await?;

    // The runtime role writes its own tables; one unit per owner and Concept.
    let learning = role_pool(&db, "SET ROLE lewo_learning").await?;
    insert_unit(&learning, "0190f5d2-0000-7000-8000-000000000401")
        .await
        .context("learning role inserts a unit")?;
    assert_sql_state(
        insert_unit(&learning, "0190f5d2-0000-7000-8000-000000000402").await,
        "23505",
        "a second unit for the same owner and concept must be rejected",
    );

    // Even with rows present, the learning role cannot read or write knowledge.
    assert_sql_state(
        sqlx::query("SELECT 1 FROM knowledge.senses LIMIT 1")
            .execute(&learning)
            .await,
        "42501",
        "learning role must not read knowledge",
    );
    assert_sql_state(
        sqlx::query(
            "INSERT INTO knowledge.sense_references (sense_id, unit_id)
             VALUES (gen_random_uuid(), gen_random_uuid())",
        )
        .execute(&learning)
        .await,
        "42501",
        "learning role must not write knowledge references",
    );

    learning.close().await;
    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn learning_migrations_replay_on_database_with_prior_ledger() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("learning_mig_prior").await?;
    let pool = db.connect_pool().await?;
    prior_ledger_migrator()?
        .run(&pool)
        .await
        .context("apply reviewed 1xxx-6xxx migrations")?;

    // Representative earlier-feature rows (001 identity, 018 knowledge L2).
    sqlx::query(
        "INSERT INTO identity_access.product_users (product_user_id, created_at)
         VALUES ($1::uuid, now())",
    )
    .bind(OWNER)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 'bank|noun|edge of a river',
                 'candidate')",
    )
    .bind(CONCEPT)
    .execute(&pool)
    .await?;

    let fingerprint_sql = "SELECT
            (SELECT string_agg(product_user_id::text, ',' ORDER BY product_user_id)
               FROM identity_access.product_users),
            (SELECT string_agg(concept_id::text || ':' || concept_key, ',' ORDER BY concept_id)
               FROM knowledge.concepts)";
    let before: (Option<String>, Option<String>) =
        sqlx::query_as(fingerprint_sql).fetch_one(&pool).await?;
    let acl_before = knowledge_acl(&pool).await?;
    let reviewed_before = applied_versions(&pool).await?;
    assert!(!reviewed_before.iter().any(|v| *v >= 7000));

    full_migrator()?
        .run(&pool)
        .await
        .context("apply learning migrations over prior data")?;

    let after: (Option<String>, Option<String>) =
        sqlx::query_as(fingerprint_sql).fetch_one(&pool).await?;
    assert_eq!(before, after, "prior data must be unchanged");
    assert!(before.0.is_some() && before.1.is_some());
    assert_eq!(
        knowledge_acl(&pool).await?,
        acl_before,
        "the learning band must not change any grant on schema knowledge"
    );

    let added: Vec<i64> = applied_versions(&pool)
        .await?
        .into_iter()
        .filter(|v| !reviewed_before.contains(v))
        .collect();
    assert_eq!(added, [7001, 7002]);
    assert_learning_schema(&pool).await?;
    assert_no_cross_schema_grants(&pool).await?;

    pool.close().await;
    db.cleanup().await
}
