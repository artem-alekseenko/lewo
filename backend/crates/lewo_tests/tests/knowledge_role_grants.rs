//! Feature 018 `knowledge` capability roles (T008, feature ADR 0001 section 2,
//! data-model.md Roles).
//!
//! The runtime role `lewo_knowledge` reads L0 but cannot write it; the operator role
//! `lewo_knowledge_import` writes L0 and source versions. Both are NOLOGIN.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use sqlx::PgPool;
use sqlx::postgres::{PgPoolOptions, PgQueryResult};
use test_support::{IsolatedDatabase, PostgresTestEnv};

const RUNTIME: &str = "lewo_knowledge";
const IMPORT: &str = "lewo_knowledge_import";
const L0_TABLES: &[&str] = &[
    "knowledge.source_declarations",
    "knowledge.source_versions",
    "knowledge.l0_entry_senses",
    "knowledge.l0_translations",
];
const VERSION_ID: &str = "0190f5d2-0000-7000-8000-000000000a01";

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

fn assert_insufficient_privilege(result: sqlx::Result<PgQueryResult>, what: &str) {
    let err = result.expect_err(what);
    let code = err.as_database_error().and_then(|e| e.code());
    assert_eq!(code.as_deref(), Some("42501"), "{what}: {err}");
}

async fn insert_version(pool: &PgPool, id: &str, label: &str) -> sqlx::Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 1, $2,
                 decode(repeat('ab', 32), 'hex'), 'imported', now())",
    )
    .bind(id)
    .bind(label)
    .execute(pool)
    .await
}

async fn insert_entry_sense(pool: &PgPool, sense_key: &str) -> sqlx::Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
             lookup_key, display_form, pos, gloss, concept_key)
         VALUES ($1::uuid, $2, 'en', 'bank', 'bank', 'noun', 'edge of a river', 'bank|noun')",
    )
    .bind(VERSION_ID)
    .bind(sense_key)
    .execute(pool)
    .await
}

#[tokio::test]
async fn knowledge_role_grants_runtime_cannot_write_l0() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_role_grants")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;

    let unsafe_roles: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM pg_catalog.pg_roles
          WHERE rolname = ANY($1)
            AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                 OR rolreplication OR rolbypassrls)",
    )
    .bind(vec![RUNTIME, IMPORT])
    .fetch_one(&owner)
    .await?;
    assert_eq!(
        unsafe_roles, 0,
        "knowledge roles must be plain NOLOGIN roles"
    );

    // Privilege matrix: runtime reads L0 and holds no write verb on any L0 table.
    for table in L0_TABLES {
        for (privilege, expected) in [
            ("SELECT", true),
            ("INSERT", false),
            ("UPDATE", false),
            ("DELETE", false),
            ("TRUNCATE", false),
        ] {
            let granted: bool = sqlx::query_scalar("SELECT has_table_privilege($1, $2, $3)")
                .bind(RUNTIME)
                .bind(*table)
                .bind(privilege)
                .fetch_one(&owner)
                .await?;
            assert_eq!(granted, expected, "{RUNTIME} {privilege} on {table}");
        }
    }

    // The operator role writes a source version and L0 rows.
    let import = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    insert_version(&import, VERSION_ID, "2026-12-01")
        .await
        .context("import role inserts a source version")?;
    insert_entry_sense(&import, "bank/en/noun/1")
        .await
        .context("import role inserts an L0 entry sense")?;

    // The runtime role reads that L0 data and writes L1, but every L0 write is refused.
    let runtime = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let l0_rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM knowledge.source_versions)
              + (SELECT COUNT(*) FROM knowledge.l0_entry_senses)",
    )
    .fetch_one(&runtime)
    .await?;
    assert_eq!(l0_rows, 2);
    sqlx::query(
        "INSERT INTO knowledge.lookup_records (lookup_record_id, source_version_id, lang,
             lookup_key, requested_langs, outcome, created_at)
         VALUES ('0190f5d2-0000-7000-8000-000000000b01'::uuid, $1::uuid, 'en', 'bank',
                 ARRAY['fr'], 'found', now())",
    )
    .bind(VERSION_ID)
    .execute(&runtime)
    .await
    .context("runtime role writes an L1 lookup record")?;

    assert_insufficient_privilege(
        insert_version(&runtime, "0190f5d2-0000-7000-8000-000000000a02", "x").await,
        "runtime must not insert a source version",
    );
    assert_insufficient_privilege(
        insert_entry_sense(&runtime, "bank/en/noun/2").await,
        "runtime must not insert an L0 entry sense",
    );
    assert_insufficient_privilege(
        sqlx::query(
            "INSERT INTO knowledge.l0_translations (source_version_id, concept_key, lang,
                 lookup_key, display_form, variant_tags)
             VALUES ($1::uuid, 'bank|noun', 'fr', 'rive', 'rive', ARRAY[]::text[])",
        )
        .bind(VERSION_ID)
        .execute(&runtime)
        .await,
        "runtime must not insert an L0 translation",
    );
    assert_insufficient_privilege(
        sqlx::query("UPDATE knowledge.source_versions SET status = 'active', activated_at = now()")
            .execute(&runtime)
            .await,
        "runtime must not activate a source version",
    );
    assert_insufficient_privilege(
        sqlx::query("DELETE FROM knowledge.l0_entry_senses")
            .execute(&runtime)
            .await,
        "runtime must not delete L0 entry senses",
    );
    assert_insufficient_privilege(
        sqlx::query("UPDATE knowledge.source_declarations SET source_name = 'x'")
            .execute(&runtime)
            .await,
        "runtime must not change a source declaration",
    );

    runtime.close().await;
    import.close().await;
    owner.close().await;
    db.cleanup().await
}
