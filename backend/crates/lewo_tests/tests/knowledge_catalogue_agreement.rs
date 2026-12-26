//! Feature 030 T032 (FR-008, AC-US3-002, DM-003, FM-005): the dictionary parts
//! agree with the embedded language catalogue.
//!
//! (a) Every tag of the embedded catalogue normalises a form under
//! `lexeme-normalization/2`; the check is a function over a tag list, and a tag
//! list with `de` added fails and names `de`.
//! (b) The declared languages of the dictionary source equal the catalogue tags,
//! and an import of `fixtures/wiktextract/v1.jsonl.gz` stores rows only in
//! catalogue tags, with at least one row in each of en, ru, sr-Cyrl and sr-Latn.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::domain::normalization::normalize;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use language_profile::domain::catalogue::ValidatedCatalogue;
use language_profile::interface::catalogue_source::{approved_source_bytes, parse_source_bytes};
use lewo_tests::dictionary_source;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// The tags of the embedded catalogue in the order of its options.
fn catalogue_tags() -> Result<Vec<String>> {
    let input = parse_source_bytes(approved_source_bytes())
        .map_err(|error| anyhow!("embedded catalogue: {error}"))?;
    let catalogue = ValidatedCatalogue::try_from_input(input)
        .map_err(|error| anyhow!("embedded catalogue: {error:?}"))?;
    Ok(catalogue
        .options()
        .iter()
        .map(|option| option.bcp47_tag().as_str().to_owned())
        .collect())
}

/// The tags of `tags` in which `lexeme-normalization/2` does not normalise a form.
fn tags_without_normalisation<S: AsRef<str>>(tags: &[S]) -> Vec<String> {
    tags.iter()
        .map(AsRef::as_ref)
        .filter(|tag| normalize(tag, "a").is_err())
        .map(str::to_owned)
        .collect()
}

#[test]
fn knowledge_catalogue_agreement_every_catalogue_tag_normalises_a_form() -> Result<()> {
    let tags = catalogue_tags()?;
    assert_eq!(tags, ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"]);
    assert_eq!(tags_without_normalisation(&tags), Vec::<String>::new());
    Ok(())
}

#[test]
fn knowledge_catalogue_agreement_names_an_added_tag_without_normalisation() -> Result<()> {
    // FM-005: a language added to the catalogue without its rules fails and is named.
    let mut tags = catalogue_tags()?;
    tags.push("de".to_owned());
    assert_eq!(tags_without_normalisation(&tags), ["de"]);
    Ok(())
}

#[test]
fn knowledge_catalogue_agreement_declared_languages_equal_catalogue_tags() -> Result<()> {
    let declared = dictionary_source::declaration()
        .map_err(|error| anyhow!("declaration: {error:?}"))?
        .languages;
    assert_eq!(declared, catalogue_tags()?);
    Ok(())
}

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
}

/// Pool whose single session runs as the operator import role.
async fn import_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge_import")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect import role pool")
}

#[tokio::test]
async fn knowledge_catalogue_agreement_import_stores_rows_only_in_catalogue_tags() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_catalogue_agreement")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let digest_text = String::from_utf8(fixture("v1.sha256")?)?;
    let digest =
        SnapshotDigest::parse_hex(digest_text.trim()).map_err(|error| anyhow!("{error}"))?;
    let label = VersionLabel::parse("fixture-v1").map_err(|error| anyhow!("{error}"))?;
    let mut audit = Vec::new();
    runtime
        .import_wiktextract(
            fixture("v1.jsonl.gz")?.as_slice(),
            label,
            digest,
            &mut audit,
        )
        .await
        .context("import fixture v1")?;

    // Every stored row of the import, in either table, counted by its tag.
    let stored: Vec<(String, i64)> = sqlx::query_as(
        "SELECT lang, COUNT(*) FROM (
             SELECT lang FROM knowledge.l0_entry_senses
             UNION ALL
             SELECT lang FROM knowledge.l0_translations
         ) AS rows
         GROUP BY lang ORDER BY lang",
    )
    .fetch_all(&owner)
    .await?;
    let catalogue: BTreeSet<String> = catalogue_tags()?.into_iter().collect();
    let outside: Vec<&str> = stored
        .iter()
        .map(|(lang, _)| lang.as_str())
        .filter(|lang| !catalogue.contains(*lang))
        .collect();
    assert!(
        outside.is_empty(),
        "rows outside the catalogue: {outside:?}"
    );
    for lang in ["en", "ru", "sr-Cyrl", "sr-Latn"] {
        assert!(
            stored
                .iter()
                .any(|(stored_lang, count)| stored_lang == lang && *count > 0),
            "no row in {lang}: {stored:?}"
        );
    }
    Ok(())
}
