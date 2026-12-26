//! Feature 018 `knowledge` migration replay (T005), L2 natural keys (T006) and the
//! absence of user identifier columns (T007, DM-006).
//!
//! Spec Migration Requirements: forward replay of the 6xxx band on an empty database and
//! on a database that already holds feature 001/004 data, with globally unique versions.
//! The 6xxx band is registered in the reviewed migrator (T008), which rejects duplicate
//! versions; the prior-data case first applies only the reviewed 1xxx–5xxx ledger.

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::reviewed_migrator;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgQueryResult;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Tables of feature 018 (6001–6007).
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

/// Tables added by 6009 (020, data-model.md "New tables (6009)").
const FREQUENCY_TABLES: &[&str] = &[
    "form_frequencies",
    "frequency_builds",
    "frequency_sources",
    "meaning_ranks",
    "queue_units",
    "sense_counts",
];

/// Reviewed ledger up to and including the `knowledge` 6xxx band (later bands excluded).
fn knowledge_ledger_migrator() -> Result<Migrator> {
    let migrations: Vec<_> = reviewed_migrator()
        .context("reviewed migrator")?
        .migrations
        .iter()
        .filter(|migration| migration.version < 7000)
        .cloned()
        .collect();
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_locking(true);
    Ok(migrator)
}

/// Reviewed ledger before the `knowledge` band: features 001 to 004 only.
fn prior_ledger_migrator() -> Result<Migrator> {
    let migrations: Vec<_> = knowledge_ledger_migrator()?
        .migrations
        .iter()
        .filter(|migration| migration.version < 6000)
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

async fn assert_knowledge_schema(pool: &PgPool) -> Result<()> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = 'knowledge' ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    let mut expected: Vec<&str> = KNOWLEDGE_TABLES
        .iter()
        .chain(FREQUENCY_TABLES)
        .copied()
        .collect();
    expected.sort_unstable();
    assert_eq!(tables, expected, "unexpected knowledge table set");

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

    let seed: (String, i32, String, String, String, String, Option<String>) = sqlx::query_as(
        "SELECT source_id, declaration_version, licence_spdx, storage_permission,
                    source_kind, privacy_class, quota_unit
               FROM knowledge.source_declarations",
    )
    .fetch_one(pool)
    .await
    .context("exactly one seeded source declaration")?;
    assert_eq!(seed.0, "wiktionary-en-wiktextract");
    assert_eq!(seed.1, 1, "6014 keeps the declaration version");
    assert_eq!(seed.2, "CC-BY-SA-4.0");
    assert_eq!(seed.3, "store");
    assert_eq!(seed.4, "dictionary");
    assert_eq!(seed.5, "local");
    assert_eq!(seed.6, None, "a local snapshot declares no quota");

    // 030 FR-005: 6014 drops the declared language list and its check.
    let declared_languages: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM information_schema.columns
                  WHERE table_schema = 'knowledge' AND table_name = 'source_declarations'
                    AND column_name = 'languages')
              + (SELECT COUNT(*) FROM pg_catalog.pg_constraint
                  WHERE conname = 'source_declarations_languages_chk')",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(
        declared_languages, 0,
        "source declarations hold no language list"
    );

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
    let band: Vec<i64> = combined
        .migrations
        .iter()
        .map(|m| m.version)
        .filter(|v| v / 1000 == 6)
        .collect();
    assert_eq!(
        band,
        [
            6001, 6002, 6003, 6004, 6005, 6006, 6007, 6008, 6009, 6010, 6011, 6012, 6013, 6014
        ]
    );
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
    let pool = db.connect_pool().await?;
    prior_ledger_migrator()?
        .run(&pool)
        .await
        .context("apply reviewed 001/004 migrations")?;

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

/// Columns added by 6008 (020, data-model.md "Changed tables (6008)").
const SEARCH_KEY_COLUMNS: &[&str] = &[
    "l0_translations.derivation",
    "l0_translations.derived_from",
    "l0_translations.search_key",
    "lexemes.search_key",
    "provenance_entries.derivation",
    "provenance_entries.derived_from",
];

/// Every knowledge row as JSON without the 6008 columns, so rows before and after compare.
async fn knowledge_rows(pool: &PgPool) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    // Table names come from the constant list above, not from input.
    for table in KNOWLEDGE_TABLES {
        let sql = format!(
            "SELECT '{table}:' || (to_jsonb(t) - 'search_key' - 'derivation' - 'derived_from')::text
               FROM knowledge.{table} t ORDER BY 1"
        );
        rows.extend(
            sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
                .fetch_all(pool)
                .await?,
        );
    }
    Ok(rows)
}

/// The reviewed ledger up to and including `last`.
fn ledger_through(last: i64) -> Result<Migrator> {
    let migrations: Vec<_> = knowledge_ledger_migrator()?
        .migrations
        .iter()
        .filter(|migration| migration.version <= last)
        .cloned()
        .collect();
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_locking(true);
    Ok(migrator)
}

/// Columns with type, nullability, default and collation, and constraints with definitions.
async fn knowledge_shape(pool: &PgPool) -> Result<(Vec<String>, Vec<String>)> {
    let columns = sqlx::query_scalar(
        "SELECT table_name::text || '.' || column_name::text || ' ' || data_type::text || ' '
                || is_nullable::text || ' ' || coalesce(column_default::text, '-') || ' '
                || coalesce(collation_name::text, '-')
           FROM information_schema.columns
          WHERE table_schema = 'knowledge' ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    let constraints = sqlx::query_scalar(
        "SELECT c.conname::text || ' ' || pg_get_constraintdef(c.oid)
           FROM pg_catalog.pg_constraint c
           JOIN pg_catalog.pg_namespace n ON n.oid = c.connamespace
          WHERE n.nspname = 'knowledge' ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    Ok((columns, constraints))
}

/// T001: 6008 applies to a database holding 018 rows, keeps them, and changes no key or
/// existing column; it only adds nullable columns, their checks and indexes.
#[tokio::test]
async fn knowledge_migration_6008_keeps_018_rows_and_existing_columns() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_6008").await?;
    let pool = db.connect_pool().await?;
    ledger_through(6007)?
        .run(&pool)
        .await
        .context("apply the ledger up to 6007")?;
    assert!(!applied_versions(&pool).await?.contains(&6008));

    // Representative 018 rows: an L0 image, a lexeme, concept, sense and provenance.
    for sql in [
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at, activated_at)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'wiktionary-en-wiktextract', 1, 'a',
                 decode(repeat('ab', 32), 'hex'), 'active', now(), now())",
        "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang, lookup_key,
             display_form, pos, gloss, concept_key, base_form)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'dog-1', 'en', 'dog', 'dog', 'noun',
                 'a domestic animal', 'dog|noun|a domestic animal', NULL)",
        "INSERT INTO knowledge.l0_translations (source_version_id, concept_key, lang, lookup_key,
             display_form, variant_tags, position)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'dog|noun|a domestic animal', 'ru',
                 'собака', 'соба́ка', '{}', 0)",
        "INSERT INTO knowledge.lexemes (lexeme_id, lang, normalized_form, subject_type,
             lexical_category, display_form)
         VALUES ('0190f5d2-0000-7000-8000-000000000101', 'ru', 'собака', 'word', 'noun',
                 'соба́ка')",
        "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
         VALUES ('0190f5d2-0000-7000-8000-000000000201', 'wiktionary-en-wiktextract',
                 'dog|noun|a domestic animal', 'candidate')",
        "INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
         VALUES ('0190f5d2-0000-7000-8000-000000000301', '0190f5d2-0000-7000-8000-000000000101',
                 '0190f5d2-0000-7000-8000-000000000201', 'a domestic animal', 'candidate')",
        "INSERT INTO knowledge.provenance_entries (record_kind, record_id, source_id,
             declaration_version, source_version_id, licence_spdx, attribution_url, retrieved_at,
             normalization_rule_version, mapping_rule_version, combining_rule_version)
         VALUES ('sense', '0190f5d2-0000-7000-8000-000000000301', 'wiktionary-en-wiktextract', 1,
                 '0190f5d2-0000-7000-8000-000000000001', 'CC-BY-SA-4.0',
                 'https://en.wiktionary.org/wiki/dog', now(), 'n/1', 'm/1', 'c/1')",
    ] {
        sqlx::query(sql)
            .execute(&pool)
            .await
            .context("018 fixture row")?;
    }
    let rows_before = knowledge_rows(&pool).await?;
    let (columns_before, constraints_before) = knowledge_shape(&pool).await?;

    // Only 6008: later migrations add tables and keys of their own (tested below).
    ledger_through(6008)?
        .run(&pool)
        .await
        .context("apply 6008 over 018 rows")?;
    assert!(applied_versions(&pool).await?.contains(&6008));

    assert_eq!(
        knowledge_rows(&pool).await?,
        rows_before,
        "018 rows must be kept"
    );
    let new_values: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM knowledge.l0_translations
                  WHERE search_key IS NOT NULL OR derivation IS NOT NULL
                     OR derived_from IS NOT NULL)
              + (SELECT COUNT(*) FROM knowledge.lexemes WHERE search_key IS NOT NULL)
              + (SELECT COUNT(*) FROM knowledge.provenance_entries
                  WHERE derivation IS NOT NULL OR derived_from IS NOT NULL)",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(new_values, 0, "no row is backfilled");

    let (columns_after, constraints_after) = knowledge_shape(&pool).await?;
    let added_columns: Vec<&String> = columns_after
        .iter()
        .filter(|column| !columns_before.contains(column))
        .collect();
    let added_names: Vec<&str> = added_columns
        .iter()
        .map(|column| column.split(' ').next().unwrap_or_default())
        .collect();
    assert_eq!(
        added_names, SEARCH_KEY_COLUMNS,
        "only the 6008 columns are added"
    );
    assert!(
        added_columns.iter().all(|c| c.contains(" text YES - ")),
        "6008 columns are nullable text without default: {added_columns:?}"
    );
    assert!(
        columns_before.iter().all(|c| columns_after.contains(c)),
        "existing columns must be unchanged"
    );
    assert!(
        constraints_before
            .iter()
            .all(|c| constraints_after.contains(c)),
        "existing keys and constraints must be unchanged"
    );
    let added_constraints: Vec<&String> = constraints_after
        .iter()
        .filter(|c| !constraints_before.contains(c))
        .collect();
    assert!(
        !added_constraints.is_empty() && added_constraints.iter().all(|c| c.contains(" CHECK ")),
        "6008 adds only checks: {added_constraints:?}"
    );

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexname::text FROM pg_catalog.pg_indexes
          WHERE schemaname = 'knowledge' AND indexname::text IN (
              'l0_translations_search_key_idx', 'lexemes_search_key_idx',
              'lexemes_search_key_missing_idx')
          ORDER BY 1",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        indexes,
        [
            "l0_translations_search_key_idx",
            "lexemes_search_key_idx",
            "lexemes_search_key_missing_idx"
        ]
    );

    // A derivation needs its source form: both or neither.
    let err = sqlx::query(
        "UPDATE knowledge.l0_translations SET derivation = 'sr-cyrl-latn/1'
          WHERE lookup_key = 'собака'",
    )
    .execute(&pool)
    .await
    .expect_err("a derivation without derived_from must be rejected");
    let code = err.as_database_error().and_then(|e| e.code());
    assert_eq!(code.as_deref(), Some("23514"), "{err}");

    pool.close().await;
    db.cleanup().await
}

fn assert_check_violation(result: sqlx::Result<PgQueryResult>, what: &str) {
    let err = result.expect_err(what);
    let code = err.as_database_error().and_then(|e| e.code());
    assert_eq!(code.as_deref(), Some("23514"), "{what}: {err}");
}

async fn row_count(pool: &PgPool, table: &str) -> Result<i64> {
    // Table names come from FREQUENCY_TABLES, not from input.
    let sql = format!("SELECT COUNT(*)::bigint FROM knowledge.{table}");
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await?)
}

/// T002: 6009 tables refuse zero counts and values (DM-004), require exactly one of a
/// position and a lemma for a queue unit, and cascade from their source or build.
#[tokio::test]
async fn knowledge_migration_6009_checks_and_cascades() -> Result<()> {
    const VERSION: &str = "0190f5d2-0000-7000-8000-000000000001";
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_6009").await?;
    let pool = migrate_with_knowledge(&db).await?;
    assert!(applied_versions(&pool).await?.contains(&6009));

    for sql in [
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at, activated_at)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'wiktionary-en-wiktextract', 1, 'a',
                 decode(repeat('ab', 32), 'hex'), 'active', now(), now())",
        "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
             file_digest, licence_spdx, licence_url, change_notice, imported_at)
         VALUES ('wordfreq-en', 'Wordfreq', '3.1.1', decode(repeat('cd', 32), 'hex'),
                 'CC-BY-SA-4.0', 'https://github.com/rspeer/wordfreq', 'unchanged', now()),
                ('wordnet-3', 'WordNet', '3.0', decode(repeat('ef', 32), 'hex'),
                 'LicenseRef-WordNet', 'https://wordnet.princeton.edu/license-and-commercial-use',
                 'unchanged', now())",
        "INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
         VALUES ('wordfreq-en', 'run', 5.30)",
        "INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
             tag_count)
         VALUES ('wordnet-3', 'run%2:38:00::', 'run', 'v', 'move fast', 12),
                ('wordnet-3', 'run%1:04:00::', 'run', 'n', 'a race', NULL)",
        "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
             wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', decode(repeat('cd', 32), 'hex'),
                 decode(repeat('ef', 32), 'hex'), 'lexeme-normalization/2',
                 'frequency-queue/1', 'wordnet-link/1', now())",
        "INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
             form_zipf, lemma_zipf, position, folded_into)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'run', 'run', 5.30, 5.40, 1, NULL),
                ('0190f5d2-0000-7000-8000-000000000001', 'runs', 'runs', 4.20, NULL, NULL,
                 'run'),
                ('0190f5d2-0000-7000-8000-000000000001', 'zyx', 'zyx', NULL, NULL, 2, NULL)",
        "INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
             wordnet_sense_key, tag_count, prefix_rank)
         VALUES ('0190f5d2-0000-7000-8000-000000000001', 'run|verb|move fast', 'run',
                 'run%2:38:00::', 12, 1)",
    ] {
        sqlx::query(sql)
            .execute(&pool)
            .await
            .context("6009 fixture row")?;
    }

    // DM-004: unknown is absent, never zero.
    assert_check_violation(
        sqlx::query(
            "INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
             VALUES ('wordfreq-en', 'the', 0)",
        )
        .execute(&pool)
        .await,
        "a zero Zipf value must be rejected",
    );
    assert_check_violation(
        sqlx::query(
            "INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
                 tag_count)
             VALUES ('wordnet-3', 'run%2:38:01::', 'run', 'v', 'flow', 0)",
        )
        .execute(&pool)
        .await,
        "a zero WordNet count must be rejected",
    );
    assert_check_violation(
        sqlx::query(
            "INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
                 wordnet_sense_key, tag_count, prefix_rank)
             VALUES ($1::uuid, 'run|noun|a race', 'run', 'run%1:04:00::', 0, NULL)",
        )
        .bind(VERSION)
        .execute(&pool)
        .await,
        "a zero rank count must be rejected",
    );
    assert_check_violation(
        sqlx::query("UPDATE knowledge.queue_units SET form_zipf = 0 WHERE lookup_key = 'run'")
            .execute(&pool)
            .await,
        "a zero form Zipf must be rejected",
    );

    // A unit has exactly one of a position and a lemma it is folded into.
    for (key, position, folded_into) in [("both", Some(3), Some("run")), ("neither", None, None)] {
        assert_check_violation(
            sqlx::query(
                "INSERT INTO knowledge.queue_units (source_version_id, lookup_key,
                     display_form, position, folded_into)
                 VALUES ($1::uuid, $2, $2, $3, $4)",
            )
            .bind(VERSION)
            .bind(key)
            .bind(position)
            .bind(folded_into)
            .execute(&pool)
            .await,
            "a unit needs exactly one of position and folded_into",
        );
    }
    assert_unique_violation(
        sqlx::query(
            "INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
                 position)
             VALUES ($1::uuid, 'walk', 'walk', 1)",
        )
        .bind(VERSION)
        .execute(&pool)
        .await,
        "a position is unique within a build",
    );

    // Deleting a source deletes its rows; deleting a dictionary version deletes its build.
    sqlx::query("DELETE FROM knowledge.frequency_sources WHERE source_id = 'wordnet-3'")
        .execute(&pool)
        .await?;
    assert_eq!(row_count(&pool, "sense_counts").await?, 0);
    assert_eq!(row_count(&pool, "form_frequencies").await?, 1);
    sqlx::query("DELETE FROM knowledge.source_versions WHERE source_version_id = $1::uuid")
        .bind(VERSION)
        .execute(&pool)
        .await?;
    for table in ["frequency_builds", "queue_units", "meaning_ranks"] {
        assert_eq!(
            row_count(&pool, table).await?,
            0,
            "{table} follows its version"
        );
    }

    pool.close().await;
    db.cleanup().await
}

/// 025 T001: 6012 applies over existing L0 senses, keeps them without a backfilled
/// `alternative_of`, and limits the new column to 1 to 512 characters like `base_form`.
#[tokio::test]
async fn knowledge_migration_6012_adds_alternative_of_over_filled_senses() -> Result<()> {
    const VERSION: &str = "0190f5d2-0000-7000-8000-000000000001";
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_6012").await?;
    let pool = db.connect_pool().await?;
    ledger_through(6011)?
        .run(&pool)
        .await
        .context("apply the ledger up to 6011")?;
    assert!(!applied_versions(&pool).await?.contains(&6012));

    sqlx::query(
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at, activated_at)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 1, 'a',
                 decode(repeat('ab', 32), 'hex'), 'active', now(), now())",
    )
    .bind(VERSION)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang, lookup_key,
             display_form, pos, gloss, concept_key, base_form)
         VALUES ($1::uuid, 'dogs-1', 'en', 'dogs', 'dogs', 'noun', 'plural of dog',
                 'dogs|noun|plural of dog', 'dog')",
    )
    .bind(VERSION)
    .execute(&pool)
    .await?;
    let rows_before = knowledge_rows(&pool).await?;

    ledger_through(6012)?
        .run(&pool)
        .await
        .context("apply 6012 over filled senses")?;
    assert!(applied_versions(&pool).await?.contains(&6012));
    // Re-running is a no-op.
    ledger_through(6012)?.run(&pool).await?;

    let rows_after: Vec<String> = knowledge_rows(&pool)
        .await?
        .into_iter()
        .map(|row| row.replace(", \"alternative_of\": null", ""))
        .collect();
    assert_eq!(rows_after, rows_before, "existing rows must be kept");
    let filled: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM knowledge.l0_entry_senses WHERE alternative_of IS NOT NULL",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(filled, 0, "no row is backfilled");

    let set = |value: String| {
        sqlx::query("UPDATE knowledge.l0_entry_senses SET alternative_of = $1")
            .bind(value)
            .execute(&pool)
    };
    assert_check_violation(set(String::new()).await, "an empty alternative_of");
    assert_check_violation(set("a".repeat(513)).await, "a 513-character alternative_of");
    set("a".repeat(512)).await.context("512 characters fit")?;
    set("doggo".to_owned()).await.context("a full word fits")?;

    pool.close().await;
    db.cleanup().await
}

/// 027 T001: 6013 applies over existing L0 senses with and without a link, backfills no
/// `alternative_rule`, limits it to 1 to 64 characters and rejects a rule without a link.
#[tokio::test]
async fn knowledge_migration_6013_adds_alternative_rule_over_filled_senses() -> Result<()> {
    const VERSION: &str = "0190f5d2-0000-7000-8000-000000000001";
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_mig_6013").await?;
    let pool = db.connect_pool().await?;
    ledger_through(6012)?
        .run(&pool)
        .await
        .context("apply the ledger up to 6012")?;
    assert!(!applied_versions(&pool).await?.contains(&6013));

    sqlx::query(
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at, activated_at)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 1, 'a',
                 decode(repeat('ab', 32), 'hex'), 'active', now(), now())",
    )
    .bind(VERSION)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang, lookup_key,
             display_form, pos, gloss, concept_key, base_form, alternative_of)
         VALUES ($1::uuid, 'dogs-1', 'en', 'dogs', 'dogs', 'noun', 'plural of dog',
                 'dogs|noun|plural of dog', 'dog', NULL),
                ($1::uuid, 'tarp-1', 'en', 'tarp', 'tarp', 'noun', 'Clipping of tarpaulin.',
                 NULL, NULL, 'tarpaulin')",
    )
    .bind(VERSION)
    .execute(&pool)
    .await?;
    let rows_before = knowledge_rows(&pool).await?;

    // Only 6013: later migrations change other tables (6014 drops a declaration column).
    ledger_through(6013)?
        .run(&pool)
        .await
        .context("apply 6013 over filled senses")?;
    assert!(applied_versions(&pool).await?.contains(&6013));
    // Re-running is a no-op.
    ledger_through(6013)?.run(&pool).await?;

    let rows_after: Vec<String> = knowledge_rows(&pool)
        .await?
        .into_iter()
        .map(|row| row.replace(", \"alternative_rule\": null", ""))
        .collect();
    assert_eq!(rows_after, rows_before, "existing rows must be kept");
    let filled: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM knowledge.l0_entry_senses WHERE alternative_rule IS NOT NULL",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(filled, 0, "no row is backfilled");

    let set = |key: &'static str, value: String| {
        sqlx::query(
            "UPDATE knowledge.l0_entry_senses SET alternative_rule = $2 WHERE sense_key = $1",
        )
        .bind(key)
        .bind(value)
        .execute(&pool)
    };
    assert_check_violation(
        set("dogs-1", "alt-of/1".to_owned()).await,
        "a rule without a link",
    );
    assert_check_violation(
        set("tarp-1", String::new()).await,
        "an empty alternative_rule",
    );
    assert_check_violation(set("tarp-1", "a".repeat(65)).await, "a 65-character rule");
    set("tarp-1", "a".repeat(64))
        .await
        .context("64 characters fit")?;
    set("tarp-1", "alt-of/1".to_owned())
        .await
        .context("a rule with a link fits")?;
    assert_check_violation(
        sqlx::query(
            "UPDATE knowledge.l0_entry_senses SET alternative_of = NULL WHERE sense_key = 'tarp-1'",
        )
        .execute(&pool)
        .await,
        "removing the link under a rule",
    );

    pool.close().await;
    db.cleanup().await
}
