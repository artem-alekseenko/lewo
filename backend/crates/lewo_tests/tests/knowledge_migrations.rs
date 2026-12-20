//! Feature 018 `knowledge` migration replay (T005), L2 natural keys (T006) and the
//! absence of user identifier columns (T007, DM-006).
//!
//! Spec Migration Requirements: forward replay of the 6xxx band on an empty database and
//! on a database that already holds feature 001/004 data, with globally unique versions.
//! The 6xxx migrations are appended to the reviewed 1xxx–5xxx ledger in one SQLx
//! migrator, the same way the reviewed runner combines its directories.

use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{
    MigrationConnection, reviewed_migrator, run_reviewed_migrations,
};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgQueryResult;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const KNOWLEDGE_TABLES: &[&str] = &[
    "concepts",
    "inbox_processed_events",
    "l0_entry_senses",
    "l0_translations",
    "lexemes",
    "lookup_records",
    "provenance_entries",
    "sense_references",
    "senses",
    "source_declarations",
    "source_quota_ledger",
    "source_versions",
];

/// Reviewed ledger plus the `knowledge` 6xxx band, rejecting duplicate versions.
fn knowledge_ledger_migrator() -> Result<Migrator> {
    let reviewed = reviewed_migrator().context("reviewed migrator")?;
    let knowledge = sqlx::migrate!("../../migrations/knowledge");
    let mut migrations: Vec<_> = reviewed.migrations.iter().cloned().collect();
    migrations.extend(knowledge.migrations.iter().cloned());
    migrations.sort();
    let mut seen = BTreeSet::new();
    for migration in &migrations {
        ensure!(
            seen.insert(migration.version),
            "duplicate migration version {}",
            migration.version
        );
    }
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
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

async fn assert_knowledge_schema(pool: &PgPool) -> Result<()> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = 'knowledge' ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(tables, KNOWLEDGE_TABLES, "unexpected knowledge table set");

    let foreign_fks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM pg_catalog.pg_constraint c
           JOIN pg_catalog.pg_namespace own ON own.oid = c.connamespace
           JOIN pg_catalog.pg_class ref ON ref.oid = c.confrelid
           JOIN pg_catalog.pg_namespace refns ON refns.oid = ref.relnamespace
          WHERE c.contype = 'f' AND own.nspname = 'knowledge'
            AND refns.nspname <> 'knowledge'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(foreign_fks, 0, "knowledge must not reference other schemas");

    // DM-006 / FR-014: no knowledge table holds a user identifier column.
    let user_columns: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text || '.' || column_name::text
           FROM information_schema.columns
          WHERE table_schema = 'knowledge'
            AND (column_name ILIKE '%user%' OR column_name ILIKE '%owner%'
                 OR column_name ILIKE '%account%' OR column_name ILIKE '%subject_id%')
          ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    assert!(
        user_columns.is_empty(),
        "knowledge tables must hold no user id (DM-006): {user_columns:?}"
    );

    let seed: (
        String,
        i32,
        String,
        String,
        String,
        String,
        Vec<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT source_id, declaration_version, licence_spdx, storage_permission,
                    source_kind, privacy_class, languages, quota_unit
               FROM knowledge.source_declarations",
    )
    .fetch_one(pool)
    .await
    .context("exactly one seeded source declaration")?;
    assert_eq!(seed.0, "wiktionary-en-wiktextract");
    assert_eq!(seed.1, 1);
    assert_eq!(seed.2, "CC-BY-SA-4.0");
    assert_eq!(seed.3, "store");
    assert_eq!(seed.4, "dictionary");
    assert_eq!(seed.5, "local");
    assert!(seed.6.iter().any(|lang| lang == "en"));
    assert!(seed.6.iter().any(|lang| lang == "he"));
    assert_eq!(seed.7, None, "a local snapshot declares no quota");

    let l0_rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM knowledge.source_versions)
              + (SELECT COUNT(*) FROM knowledge.l0_entry_senses)
              + (SELECT COUNT(*) FROM knowledge.l0_translations)",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(
        l0_rows, 0,
        "the snapshot is loaded by the operator, not migrations"
    );
    Ok(())
}

fn assert_unique_violation(result: sqlx::Result<PgQueryResult>, what: &str) {
    let err = result.expect_err(what);
    let code = err.as_database_error().and_then(|e| e.code());
    assert_eq!(code.as_deref(), Some("23505"), "{what}: {err}");
}

async fn insert_lexeme(
    pool: &PgPool,
    id: &str,
    lang: &str,
    subject_type: &str,
    category: Option<&str>,
) -> sqlx::Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO knowledge.lexemes (lexeme_id, lang, normalized_form, subject_type,
             lexical_category, display_form)
         VALUES ($1::uuid, $2, 'bank', $3, $4, 'bank')",
    )
    .bind(id)
    .bind(lang)
    .bind(subject_type)
    .bind(category)
    .execute(pool)
    .await
}

/// DM-005: the Lexeme identity tuple is unique. DM-001: one Sense per (Lexeme, Concept).
async fn assert_knowledge_base_natural_keys(pool: &PgPool) -> Result<()> {
    // Homographs: another language, subject type or category is another Lexeme.
    for (id, lang, subject_type, category) in [
        (
            "0190f5d2-0000-7000-8000-000000000101",
            "en",
            "word",
            Some("noun"),
        ),
        (
            "0190f5d2-0000-7000-8000-000000000102",
            "en",
            "word",
            Some("verb"),
        ),
        (
            "0190f5d2-0000-7000-8000-000000000103",
            "en",
            "expression",
            Some("noun"),
        ),
        (
            "0190f5d2-0000-7000-8000-000000000104",
            "fr",
            "word",
            Some("noun"),
        ),
        ("0190f5d2-0000-7000-8000-000000000105", "en", "word", None),
    ] {
        insert_lexeme(pool, id, lang, subject_type, category)
            .await
            .with_context(|| format!("distinct lexeme {lang}/{subject_type}/{category:?}"))?;
    }
    for (id, category) in [
        ("0190f5d2-0000-7000-8000-000000000106", Some("noun")),
        ("0190f5d2-0000-7000-8000-000000000107", None),
    ] {
        assert_unique_violation(
            insert_lexeme(pool, id, "en", "word", category).await,
            "a duplicate lexeme identity must be rejected",
        );
    }

    let concept_sql = "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 'bank|noun|edge of a river', 'candidate')";
    sqlx::query(concept_sql)
        .bind("0190f5d2-0000-7000-8000-000000000201")
        .execute(pool)
        .await
        .context("first concept")?;
    assert_unique_violation(
        sqlx::query(concept_sql)
            .bind("0190f5d2-0000-7000-8000-000000000202")
            .execute(pool)
            .await,
        "a duplicate concept key must be rejected",
    );

    let sense_sql = "INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
         VALUES ($1::uuid, '0190f5d2-0000-7000-8000-000000000101'::uuid,
                 '0190f5d2-0000-7000-8000-000000000201'::uuid, 'edge of a river', 'candidate')";
    sqlx::query(sense_sql)
        .bind("0190f5d2-0000-7000-8000-000000000301")
        .execute(pool)
        .await
        .context("first sense")?;
    assert_unique_violation(
        sqlx::query(sense_sql)
            .bind("0190f5d2-0000-7000-8000-000000000302")
            .execute(pool)
            .await,
        "a second sense for the same lexeme and concept must be rejected",
    );
    Ok(())
}

async fn migrate_with_knowledge(db: &IsolatedDatabase) -> Result<PgPool> {
    let pool = db.connect_pool().await?;
    knowledge_ledger_migrator()?
        .run(&pool)
        .await
        .context("apply reviewed and knowledge migrations")?;
    Ok(pool)
}

#[test]
fn knowledge_migrations_versions_are_unique_and_in_6xxx_band() -> Result<()> {
    let knowledge = sqlx::migrate!("../../migrations/knowledge");
    ensure!(!knowledge.migrations.is_empty(), "no knowledge migrations");
    for migration in knowledge.migrations.iter() {
        assert_eq!(
            migration.version / 1000,
            6,
            "{} outside 6xxx",
            migration.version
        );
    }
    let combined = knowledge_ledger_migrator()?;
    assert!(combined.migrations.iter().any(|m| m.version == 6001));
    assert!(combined.migrations.iter().any(|m| m.version == 6002));
    assert!(combined.migrations.iter().any(|m| m.version == 6003));
    Ok(())
}

#[tokio::test]
async fn knowledge_migrations_replay_on_empty_database() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_empty").await?;
    let pool = migrate_with_knowledge(&db).await?;

    let expected: Vec<i64> = knowledge_ledger_migrator()?
        .migrations
        .iter()
        .map(|m| m.version)
        .collect();
    assert_eq!(applied_versions(&pool).await?, expected);
    assert_knowledge_schema(&pool).await?;

    // Re-running is a no-op that keeps the ledger and the seed unchanged.
    knowledge_ledger_migrator()?.run(&pool).await?;
    assert_eq!(applied_versions(&pool).await?, expected);
    assert_knowledge_schema(&pool).await?;

    // At most one active version per source.
    for (id, label) in [
        ("0190f5d2-0000-7000-8000-000000000001", "a"),
        ("0190f5d2-0000-7000-8000-000000000002", "b"),
    ] {
        let insert = sqlx::query(
            "INSERT INTO knowledge.source_versions (source_version_id, source_id,
                 declaration_version, version_label, file_digest, status, imported_at,
                 activated_at)
             VALUES ($1::uuid, 'wiktionary-en-wiktextract', 1, $2, decode(repeat('ab', 32), 'hex'),
                     'active', now(), now())",
        )
        .bind(id)
        .bind(label)
        .execute(&pool)
        .await;
        if label == "a" {
            insert.context("first active version")?;
        } else {
            let err = insert.expect_err("second active version must be rejected");
            let code = err.as_database_error().and_then(|e| e.code());
            assert_eq!(code.as_deref(), Some("23505"), "{err}");
        }
    }

    assert_knowledge_base_natural_keys(&pool).await?;

    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn knowledge_migrations_replay_on_database_with_001_004_data() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_prior").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed 001/004 migrations")?;
    let pool = db.connect_pool().await?;

    // Representative 001 (identity, language profile) and 004 (account policy) rows.
    sqlx::query(
        "INSERT INTO identity_access.product_users (product_user_id, created_at)
         VALUES ('0190f5d2-0000-7000-8000-0000000000aa', now())",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO language_profile.language_catalogue_versions
             (catalogue_version, status, published_at, content_digest)
         VALUES (1, 'draft', NULL, decode(repeat('cd', 32), 'hex'))",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO account_policy.beta_revisions (ends_at, operator_id, reason)
         VALUES (1798664400000001, 'test:018', 'knowledge migration replay fixture')",
    )
    .execute(&pool)
    .await?;

    let fingerprint_sql = "SELECT
            (SELECT string_agg(product_user_id::text, ',' ORDER BY product_user_id)
               FROM identity_access.product_users),
            (SELECT string_agg(catalogue_version::text || ':' || status, ','
                               ORDER BY catalogue_version)
               FROM language_profile.language_catalogue_versions),
            (SELECT string_agg(ends_at::text || ':' || operator_id, ',' ORDER BY revision)
               FROM account_policy.beta_revisions),
            (SELECT string_agg(feature_key, ',' ORDER BY feature_key)
               FROM onboarding.onboarding_feature_configurations)";
    let before: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(fingerprint_sql).fetch_one(&pool).await?;
    let reviewed_before = applied_versions(&pool).await?;
    assert!(!reviewed_before.iter().any(|v| *v >= 6000));

    knowledge_ledger_migrator()?
        .run(&pool)
        .await
        .context("apply knowledge migrations over 001/004 data")?;

    let after: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(fingerprint_sql).fetch_one(&pool).await?;
    assert_eq!(before, after, "001/004 data must be unchanged");
    assert!(before.0.is_some() && before.1.is_some() && before.2.is_some());

    let reviewed_after = applied_versions(&pool).await?;
    let added: Vec<i64> = reviewed_after
        .iter()
        .copied()
        .filter(|v| !reviewed_before.contains(v))
        .collect();
    assert!(
        added.contains(&6001) && added.contains(&6002) && added.contains(&6003),
        "6001, 6002 and 6003 must be newly applied: {added:?}"
    );
    assert!(added.iter().all(|v| *v / 1000 == 6), "{added:?}");
    assert_knowledge_schema(&pool).await?;

    pool.close().await;
    db.cleanup().await
}
