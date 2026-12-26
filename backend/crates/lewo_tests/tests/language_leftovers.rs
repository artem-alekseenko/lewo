//! Feature 030 T035 (FR-011, AC-US4-001): `deploy/scripts/language-leftovers.sql`
//! counts the stored rows outside the active language catalogue.
//!
//! After the embedded catalogue is published every count is 0. After one lexeme,
//! lookup record, learning unit, selection and active translation row in `de` and one
//! of each in `ru`, the five kinds count 1 and the two profile kinds count 0.
//!
//! Feature 030 T036 (FR-011, spec User Story 4 scenario 2): a profile saved against
//! the fixture catalogue version 1 with a native and a target option that version 2
//! lacks counts once in each profile kind. A saved entry of that profile typed in a
//! retained language with a selection in the removed target counts once as a
//! selection, and the statement changes no table.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use language_profile::application::import_catalogue::ImportCatalogueResult;
use language_profile::application::{
    AuthorizeProfileOperationCommand, MutateLanguageProfileCommand, MutateLanguageProfileResult,
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use language_profile::domain::catalogue::{LanguageOptionId, ValidatedCatalogue};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::catalogue_source::parse_source_bytes;
use language_profile::interface::profile_runtime::ProfileRuntime;
use shared_kernel::{ProductUserId, ServerClock, ServerInstant};
use sqlx::PgPool;
use test_support::PostgresTestEnv;

const LEFTOVER_QUERY: &str = include_str!("../../../../deploy/scripts/language-leftovers.sql");
const BOOTSTRAP_V1: &[u8] = include_bytes!("../fixtures/catalogue/bootstrap-v1.json");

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

/// One digest per table outside the system schemas, ordered by table name.
async fn table_digests(pool: &PgPool) -> Result<Vec<(String, String)>> {
    sqlx::query_as(
        "SELECT format('%I.%I', schemaname, tablename),
                (xpath('/row/d/text()', query_to_xml(
                    format('SELECT md5(coalesce(string_agg(t::text, chr(10) ORDER BY t::text), %L))
                              AS d FROM %I.%I AS t', '', schemaname, tablename),
                    false, true, '')))[1]::text
           FROM pg_catalog.pg_tables
          WHERE schemaname NOT IN ('pg_catalog', 'information_schema')
          ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .context("digest every table")
}

/// Operations are stamped with PostgreSQL `clock_timestamp()`, so the profile runtime
/// needs a clock aligned with the server time for its operation-key window.
#[derive(Debug, Clone, Copy)]
struct WallClock;

impl ServerClock for WallClock {
    fn now(&self) -> ServerInstant {
        let micros = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("wall clock after epoch")
                .as_micros(),
        )
        .expect("epoch micros fit i64");
        ServerInstant::from_unix_micros(micros)
    }
}

fn bootstrap_option(catalogue: &ValidatedCatalogue, tag: &str) -> Result<LanguageOptionId> {
    catalogue
        .options()
        .iter()
        .find(|option| option.bcp47_tag().as_str() == tag)
        .map(|option| option.language_option_id())
        .with_context(|| format!("option {tag} in bootstrap-v1.json"))
}

#[tokio::test]
async fn language_leftovers_counts_a_profile_and_changes_no_table() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("language_leftovers_profile")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;

    let source = parse_source_bytes(BOOTSTRAP_V1).map_err(|error| anyhow::anyhow!("{error}"))?;
    let bootstrap = ValidatedCatalogue::try_from_input(source).context("validate bootstrap-v1")?;
    CatalogueRuntime::new(owner.clone())
        .repository()
        .publish(&bootstrap)
        .await
        .context("publish bootstrap-v1.json")?;

    // fr and it are in version 1 only; en stays in version 2.
    let native = bootstrap_option(&bootstrap, "fr")?;
    let learning = bootstrap_option(&bootstrap, "en")?;
    let target = bootstrap_option(&bootstrap, "it")?;
    let runtime = ProfileRuntime::new(owner.clone(), vec![0x5a; 32], Arc::new(WallClock))
        .context("construct profile runtime")?;
    let user = ProductUserId::from_bytes(uuid_bytes(0xa0));
    let operation = ProfileOperationId::from_bytes(uuid_bytes(0xa1));
    let session = OnboardingSessionId::from_bytes(uuid_bytes(0xa2));
    let document = ScreenDocumentId::from_bytes(uuid_bytes(0xa3));
    let correlation = ProfileCorrelationId::from_bytes(uuid_bytes(0xa4));
    runtime
        .authorize_profile_operation()
        .authorize(AuthorizeProfileOperationCommand::new(
            user,
            operation,
            session,
            document,
            correlation,
        ))
        .await
        .context("authorize the profile save")?;
    let saved = runtime
        .mutate_language_profile()
        .mutate(MutateLanguageProfileCommand::new(
            user,
            operation,
            session,
            document,
            correlation,
            None,
            native,
            learning,
            vec![target],
        ))
        .await;
    if !matches!(saved, Ok(MutateLanguageProfileResult::Accepted { .. })) {
        bail!("the profile must be saved against version 1, got {saved:?}");
    }

    // A saved entry of that profile typed in en with a selection in en and one in it.
    sqlx::query(
        "INSERT INTO learning.learning_units
             (unit_id, product_user_id, concept_id, language_set_id, language_set_version,
              typed_lang, created_at)
         SELECT '0a360000-0000-4000-8000-000000000101'::uuid, product_user_id,
                '0a360000-0000-4000-8000-000000000201'::uuid, language_set_id, version,
                'en', now()
           FROM language_profile.language_sets",
    )
    .execute(&owner)
    .await
    .context("insert the saved entry")?;
    sqlx::query(
        "INSERT INTO learning.unit_selections (unit_id, lang, sense_id)
         VALUES ('0a360000-0000-4000-8000-000000000101'::uuid, 'en',
                 '0a360000-0000-4000-8000-000000000501'::uuid),
                ('0a360000-0000-4000-8000-000000000101'::uuid, 'it',
                 '0a360000-0000-4000-8000-000000000502'::uuid)",
    )
    .execute(&owner)
    .await
    .context("insert the selections")?;

    let published = CatalogueRuntime::new(owner.clone())
        .import_approved()
        .await
        .context("publish the embedded catalogue")?;
    ensure!(
        matches!(
            published,
            ImportCatalogueResult::Published { catalogue_version }
                if catalogue_version.get() == 2
        ),
        "the embedded catalogue must become version 2, got {published:?}"
    );

    let before = table_digests(&owner).await?;
    ensure!(
        before
            .iter()
            .any(|(table, _)| table == "language_profile.language_sets"),
        "the digests must cover the profile tables"
    );
    assert_eq!(leftovers(&owner).await?, expected([1, 1, 0, 1, 0, 0, 0]));
    assert_eq!(table_digests(&owner).await?, before);

    owner.close().await;
    db.cleanup().await?;
    Ok(())
}

const fn uuid_bytes(kind: u8) -> [u8; 16] {
    [
        0x0a, 0x36, 0x00, 0x00, kind, 0x00, 0x40, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, 0x01,
    ]
}
