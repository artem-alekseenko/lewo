//! Feature 030 T035 (FR-011, AC-US4-001): `deploy/scripts/language-leftovers.sql`
//! counts the stored rows outside the active language catalogue.
//!
//! After the embedded catalogue is published every count is 0. After one lexeme,
//! lookup record, learning unit, selection and active translation row in `de` and one
//! of each in `ru`, the five kinds count 1 and the two profile kinds count 0.

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::import_catalogue::ImportCatalogueResult;
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use sqlx::PgPool;
use test_support::PostgresTestEnv;

const LEFTOVER_QUERY: &str = include_str!("../../../../deploy/scripts/language-leftovers.sql");

const KINDS: [&str; 7] = [
    "language_sets",
    "language_set_targets",
    "learning_units",
    "unit_selections",
    "lexemes",
    "lookup_records",
    "active_translations",
];

const SOURCE_VERSION: &str = "0a350000-0000-4000-8000-000000000001";
const OWNER: &str = "0a350000-0000-4000-8000-0000000000aa";

async fn leftovers(pool: &PgPool) -> Result<Vec<(String, i64)>> {
    sqlx::query_as(LEFTOVER_QUERY)
        .fetch_all(pool)
        .await
        .context("run the leftover query")
}

fn expected(counts: [i64; 7]) -> Vec<(String, i64)> {
    KINDS
        .iter()
        .zip(counts)
        .map(|(kind, count)| ((*kind).to_owned(), count))
        .collect()
}

/// One row of each of the five kinds in `lang`; `n` keeps the identifiers apart.
async fn insert_rows(pool: &PgPool, lang: &str, n: u8) -> Result<()> {
    let unit = format!("0a350000-0000-4000-8000-0000000001{n:02}");
    let concept = format!("0a350000-0000-4000-8000-0000000002{n:02}");
    let lexeme = format!("0a350000-0000-4000-8000-0000000003{n:02}");
    let lookup = format!("0a350000-0000-4000-8000-0000000004{n:02}");
    let sense = format!("0a350000-0000-4000-8000-0000000005{n:02}");
    let language_set = format!("0a350000-0000-4000-8000-0000000006{n:02}");

    sqlx::query(
        "INSERT INTO knowledge.lexemes
             (lexeme_id, lang, normalized_form, subject_type, display_form)
         VALUES ($1::uuid, $2, 'form', 'word', 'form')",
    )
    .bind(&lexeme)
    .bind(lang)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.lookup_records
             (lookup_record_id, source_version_id, lang, lookup_key, requested_langs,
              outcome, created_at)
         VALUES ($1::uuid, $2::uuid, $3, 'form', ARRAY[$3], 'not_found', now())",
    )
    .bind(&lookup)
    .bind(SOURCE_VERSION)
    .bind(lang)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO learning.learning_units
             (unit_id, product_user_id, concept_id, language_set_id, language_set_version,
              typed_lang, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 1, $5, now())",
    )
    .bind(&unit)
    .bind(OWNER)
    .bind(&concept)
    .bind(&language_set)
    .bind(lang)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO learning.unit_selections (unit_id, lang, sense_id)
         VALUES ($1::uuid, $2, $3::uuid)",
    )
    .bind(&unit)
    .bind(lang)
    .bind(&sense)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         VALUES ($1::uuid, 'concept', $2, 'form', 'form', '{}')",
    )
    .bind(SOURCE_VERSION)
    .bind(lang)
    .execute(pool)
    .await?;
    Ok(())
}

#[test]
fn language_leftovers_query_names_no_language() {
    for tag in ["en", "ru", "sr", "sr-Cyrl", "sr-Latn", "de"] {
        assert!(
            !LEFTOVER_QUERY.contains(&format!("'{tag}'")),
            "the leftover query lists the language {tag}"
        );
    }
}

#[tokio::test]
async fn language_leftovers_counts_rows_outside_the_active_catalogue() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("language_leftovers").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;

    let published = CatalogueRuntime::new(owner.clone())
        .import_approved()
        .await
        .context("publish the embedded catalogue")?;
    ensure!(
        matches!(published, ImportCatalogueResult::Published { .. }),
        "the embedded catalogue must be published, got {published:?}"
    );
    assert_eq!(leftovers(&owner).await?, expected([0; 7]));

    sqlx::query(
        "INSERT INTO knowledge.source_versions
             (source_version_id, source_id, declaration_version, version_label, file_digest,
              status, imported_at, activated_at)
         VALUES ($1::uuid, 'wiktionary-en-wiktextract', 1, 'leftovers', sha256('leftovers'),
                 'active', now(), now())",
    )
    .bind(SOURCE_VERSION)
    .execute(&owner)
    .await
    .context("insert the active dictionary version")?;
    insert_rows(&owner, "de", 1).await?;
    insert_rows(&owner, "ru", 2).await?;

    assert_eq!(leftovers(&owner).await?, expected([0, 0, 1, 1, 1, 1, 1]));

    owner.close().await;
    db.cleanup().await?;
    Ok(())
}
