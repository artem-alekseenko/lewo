//! Phase 8 language-catalogue source, domain, import, and PostgreSQL acceptance.
//!
//! Every discoverable test intentionally uses the authoritative `profile_postgres_`
//! family, including source-only checks that protect the input to PostgreSQL publication.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use api_runtime::composition::catalogue_import::{
    CatalogueImportSession, CataloguePublisherConnection,
};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::http::{
    REASON_LANGUAGE_CATALOGUE_UNAVAILABLE, ReadinessHandle, ReadinessState,
    health_routes_with_catalogue,
};
use axum::body::Body;
use http_body_util::BodyExt;
use jsonschema::Draft;
use language_profile::application::import_catalogue::{
    ImportCatalogueError, ImportCatalogueResult,
};
use language_profile::application::ports::catalogue_repository::{
    CataloguePublicationResult, CatalogueRepositoryError,
};
use language_profile::domain::catalogue::{
    CatalogueDigest, CatalogueField, CatalogueInput, CatalogueValidationCategory, CatalogueVersion,
    LanguageOptionId, TextDirection, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::catalogue_source::{
    approved_schema_bytes, approved_source_bytes, parse_source_bytes,
};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tower::ServiceExt;
use url::Url;

/// Version, option count and digest of the embedded `catalogue.json` (030 data-model.md).
const EMBEDDED_CATALOGUE_VERSION: u64 = 2;
const EMBEDDED_OPTION_COUNT: usize = 5;
const EMBEDDED_CATALOGUE_DIGEST: &str =
    "247776e6fa7d11466b9657c7a2db66b0b9c57e394233ae6f12400b4dfbb92757";
const MIGRATE_OK: &str = r#"#!/bin/sh
set -eu
printf '%s\n' migrate >> "$LEWO_WRAPPER_TEST_LOG"
"#;
const MIGRATE_FAIL: &str = r#"#!/bin/sh
set -eu
printf '%s\n' migrate >> "$LEWO_WRAPPER_TEST_LOG"
exit 23
"#;
const IMPORT_OK: &str = r#"#!/bin/sh
set -eu
printf '%s\n' import >> "$LEWO_WRAPPER_TEST_LOG"
"#;
const CUSTOM_NOT_READY_REASON: &str = "phase8_custom_not_ready_fixture";

/// Fixture copy of the reviewed version 1 catalogue; the catalogue mechanism tests publish it
/// so that they do not depend on the embedded production source.
const BOOTSTRAP_V1: &[u8] = include_bytes!("../fixtures/catalogue/bootstrap-v1.json");

static TEMP_DIRECTORY_COUNTER: AtomicU64 = AtomicU64::new(0);
static IMPORT_BINARY: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();

#[test]
fn profile_postgres_catalogue_source_matches_schema() -> Result<()> {
    let schema: Value = serde_json::from_slice(approved_schema_bytes())?;
    let source: Value = serde_json::from_slice(approved_source_bytes())?;

    assert_eq!(
        schema.get("$schema").and_then(Value::as_str),
        Some("https://json-schema.org/draft/2020-12/schema")
    );
    assert_eq!(
        schema.get("$id").and_then(Value::as_str),
        Some("language-catalogue.schema.json")
    );
    assert_eq!(
        schema.get("additionalProperties").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        schema
            .pointer("/properties/options/items/additionalProperties")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        schema
            .pointer("/properties/options/maxItems")
            .and_then(Value::as_u64),
        Some(512)
    );

    let validator = jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .build(&schema)
        .context("build reviewed catalogue validator")?;
    if let Err(error) = validator.validate(&source) {
        bail!("approved catalogue source failed its reviewed schema: {error}");
    }

    // Exercise the production bounded adapter as well as the independent validator above.
    let parsed = parse_source_bytes(approved_source_bytes())?;
    assert_eq!(parsed.schema_version, 1);
    assert_eq!(parsed.catalogue_version, EMBEDDED_CATALOGUE_VERSION);
    assert_eq!(parsed.options.len(), EMBEDDED_OPTION_COUNT);
    Ok(())
}

#[test]
fn profile_postgres_catalogue_source_digest_matches() -> Result<()> {
    let input = embedded_input()?;
    let declared = CatalogueDigest::parse_lower_hex(&input.content_digest)?;
    let recomputed = input.recompute_digest()?;

    assert_eq!(declared, recomputed);
    assert_eq!(recomputed.to_hex(), EMBEDDED_CATALOGUE_DIGEST);
    assert_eq!(
        ValidatedCatalogue::try_from_input(input)?.digest(),
        recomputed
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_source_is_nfc() -> Result<()> {
    // `ValidatedCatalogue` rejects every non-NFC `autonymNfc`; successful reconstruction
    // therefore checks all user-visible strings whose wire contract promises NFC.
    let catalogue = embedded_catalogue()?;
    assert!(
        catalogue
            .options()
            .iter()
            .all(|option| !option.autonym_nfc().is_empty())
    );
    assert!(
        catalogue
            .options()
            .iter()
            .any(|option| option.autonym_nfc() == "Русский")
    );
    assert!(
        catalogue
            .options()
            .iter()
            .any(|option| option.autonym_nfc() == "Српски / Srpski")
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_source_has_required_script_coverage() -> Result<()> {
    let source = embedded_input()?;
    let source_ids: Vec<LanguageOptionId> = source
        .options
        .iter()
        .map(|option| LanguageOptionId::parse(&option.language_option_id))
        .collect::<std::result::Result<_, _>>()?;
    assert!(source_ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(source_ids.iter().all(|id| {
        let bytes = id.as_bytes();
        bytes[6] >> 4 == 4 && bytes[8] & 0xc0 == 0x80
    }));

    let catalogue = embedded_catalogue()?;
    assert_eq!(catalogue.options().len(), EMBEDDED_OPTION_COUNT);
    assert!(catalogue.has_required_role_coverage());

    let tags: Vec<&str> = catalogue
        .options()
        .iter()
        .map(|option| option.bcp47_tag().as_str())
        .collect();
    assert_eq!(tags, ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"]);

    // Every option of version 2 is left-to-right, has no region and supports every role
    // (030 data-model.md, Catalogue file).
    assert!(catalogue.options().iter().all(|option| {
        option.direction() == TextDirection::Ltr
            && option.region_subtag().is_none()
            && option.role_support().native()
            && option.role_support().learning()
            && option.role_support().target()
    }));

    let base = option_by_tag(&catalogue, "sr").context("ambiguous base option")?;
    assert!(base.requires_script_selection());
    assert!(base.script_subtag().is_none());
    for script_tag in ["sr-Cyrl", "sr-Latn"] {
        let sibling = option_by_tag(&catalogue, script_tag).context("script sibling")?;
        assert!(sibling.script_subtag().is_some());
        assert!(!sibling.requires_script_selection());
    }

    assert!(catalogue.options().iter().all(|option| {
        option.localized_name_key().starts_with("language.")
            && option.localized_name_key() != option.autonym_nfc()
    }));
    Ok(())
}

#[test]
fn profile_postgres_catalogue_domain_rejects_duplicate_id() -> Result<()> {
    let mut input = approved_input()?;
    input.options[1].language_option_id = input.options[0].language_option_id.clone();

    assert_validation_error(
        input,
        CatalogueField::LanguageOptionId,
        CatalogueValidationCategory::Duplicate,
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_domain_rejects_duplicate_identity() -> Result<()> {
    let mut input = approved_input()?;
    input.options[1].language_subtag = input.options[0].language_subtag.clone();
    input.options[1].script_subtag = input.options[0].script_subtag.clone();
    input.options[1].region_subtag = input.options[0].region_subtag.clone();
    input.options[1].bcp47_tag = input.options[0].bcp47_tag.clone();
    input.options[1].direction = input.options[0].direction.clone();
    input.options[1].requires_script_selection = input.options[0].requires_script_selection;

    assert_validation_error(
        input,
        CatalogueField::SemanticIdentity,
        CatalogueValidationCategory::Duplicate,
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_domain_rejects_noncanonical_bcp47() -> Result<()> {
    let mut input = approved_input()?;
    let english = input
        .options
        .iter_mut()
        .find(|option| option.bcp47_tag == "en")
        .context("English fixture")?;
    english.bcp47_tag = "EN".to_owned();

    assert_validation_error(
        input,
        CatalogueField::Bcp47Tag,
        CatalogueValidationCategory::Inconsistent,
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_domain_rejects_nfd_autonym() -> Result<()> {
    let mut input = approved_input()?;
    let portuguese = input
        .options
        .iter_mut()
        .find(|option| option.bcp47_tag == "pt-BR")
        .context("Portuguese fixture")?;
    portuguese.autonym_nfc = "Portugue\u{0302}s (Brasil)".to_owned();

    assert_validation_error(
        input,
        CatalogueField::AutonymNfc,
        CatalogueValidationCategory::NotNfc,
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_domain_rejects_invalid_script_selection() -> Result<()> {
    let mut qualified = approved_input()?;
    let serbian_cyrillic = qualified
        .options
        .iter_mut()
        .find(|option| option.bcp47_tag == "sr-Cyrl")
        .context("Serbian Cyrillic fixture")?;
    serbian_cyrillic.requires_script_selection = true;
    assert_validation_error(
        qualified,
        CatalogueField::ScriptSelection,
        CatalogueValidationCategory::Inconsistent,
    );

    let mut missing_siblings = approved_input()?;
    missing_siblings
        .options
        .retain(|option| !matches!(option.bcp47_tag.as_str(), "sr-Cyrl" | "sr-Latn"));
    assert_validation_error(
        missing_siblings,
        CatalogueField::ScriptSelection,
        CatalogueValidationCategory::MissingSibling,
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_orders_migrate_before_import() -> Result<()> {
    assert_ne!(
        fs::metadata(wrapper_path())?.permissions().mode() & 0o111,
        0,
        "wrapper must be executable"
    );
    let directory = TestDirectory::new("wrapper-order")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import_catalogue");
    write_executable(&migrate, MIGRATE_OK)?;
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert_process_success(&output)?;
    assert_eq!(read_optional(&log)?, "migrate\nimport\n");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_stops_after_migrate_failure() -> Result<()> {
    let directory = TestDirectory::new("wrapper-migrate-failure")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import_catalogue");
    write_executable(&migrate, MIGRATE_FAIL)?;
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(23));
    assert_eq!(read_optional(&log)?, "migrate\n");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_preserves_paths_with_spaces() -> Result<()> {
    let directory = TestDirectory::new("wrapper paths with spaces")?;
    let log = directory.path().join("order log");
    let migrate = directory.path().join("migrate program");
    let import = directory.path().join("import catalogue program");
    write_executable(&migrate, MIGRATE_OK)?;
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert_process_success(&output)?;
    assert_eq!(read_optional(&log)?, "migrate\nimport\n");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_rejects_relative_paths() -> Result<()> {
    let directory = TestDirectory::new("wrapper-relative")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import_catalogue");
    write_executable(&migrate, MIGRATE_OK)?;
    write_executable(&import, IMPORT_OK)?;

    let relative_migrate = run_wrapper(
        Path::new("relative-migrate"),
        &import,
        &log,
        directory.path(),
    )?;
    assert!(!relative_migrate.status.success());
    assert!(
        String::from_utf8_lossy(&relative_migrate.stderr)
            .contains("migration path must be absolute")
    );
    assert_eq!(read_optional(&log)?, "");

    let relative_import = run_wrapper(
        &migrate,
        Path::new("relative-import"),
        &log,
        directory.path(),
    )?;
    assert!(!relative_import.status.success());
    assert!(
        String::from_utf8_lossy(&relative_import.stderr)
            .contains("catalogue-import path must be absolute")
    );
    assert_eq!(read_optional(&log)?, "");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_rejects_missing_migrate_executable() -> Result<()> {
    let directory = TestDirectory::new("wrapper-missing-migrate")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("missing_migrate");
    let import = directory.path().join("import_catalogue");
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("migration executable is missing"));
    assert_eq!(read_optional(&log)?, "");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_rejects_non_executable_migrate_file() -> Result<()> {
    let directory = TestDirectory::new("wrapper-non-executable-migrate")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import_catalogue");
    fs::write(&migrate, MIGRATE_OK).with_context(|| format!("write {}", migrate.display()))?;
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("migration file is not executable"));
    assert_eq!(read_optional(&log)?, "");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_rejects_missing_import_executable() -> Result<()> {
    let directory = TestDirectory::new("wrapper-missing-import")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("missing_import_catalogue");
    write_executable(&migrate, MIGRATE_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("catalogue-import executable is missing")
    );
    assert_eq!(read_optional(&log)?, "");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_rejects_non_executable_import_file() -> Result<()> {
    let directory = TestDirectory::new("wrapper-non-executable-import")?;
    let log = directory.path().join("order.log");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import_catalogue");
    write_executable(&migrate, MIGRATE_OK)?;
    fs::write(&import, IMPORT_OK).with_context(|| format!("write {}", import.display()))?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("catalogue-import file is not executable")
    );
    assert_eq!(read_optional(&log)?, "");
    Ok(())
}

#[test]
fn profile_postgres_catalogue_wrapper_does_not_evaluate_paths() -> Result<()> {
    let directory = TestDirectory::new("wrapper-injection")?;
    let log = directory.path().join("order.log");
    let injected_marker = directory.path().join("injected_marker");
    let migrate = directory.path().join("migrate");
    let import = directory.path().join("import $(touch injected_marker)");
    write_executable(&migrate, MIGRATE_OK)?;
    write_executable(&import, IMPORT_OK)?;

    let output = run_wrapper(&migrate, &import, &log, directory.path())?;
    assert_process_success(&output)?;
    assert_eq!(read_optional(&log)?, "migrate\nimport\n");
    assert!(
        !injected_marker.exists(),
        "override path was evaluated as shell code"
    );
    Ok(())
}

#[test]
fn profile_postgres_catalogue_import_binary_failure_redacts_credentials() -> Result<()> {
    let binary = import_binary()?;
    let directory = TestDirectory::new("import-redaction")?;
    let output = Command::new(binary)
        .env_clear()
        .env(
            "LEWO_DATABASE_CATALOGUE_PUBLISH_URL",
            "postgresql://catalogue_secret_user:catalogue_secret_password@127.0.0.1:1/catalogue_secret_db",
        )
        .current_dir(directory.path())
        .output()
        .context("run import_catalogue outside source tree")?;

    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("catalogue import failed: publisher_unavailable"));
    for forbidden in [
        "postgresql://",
        "catalogue_secret_user",
        "catalogue_secret_password",
        "127.0.0.1",
        "catalogue_secret_db",
    ] {
        assert!(
            !combined.contains(forbidden),
            "credential marker leaked: {forbidden}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_migrations_alone_add_no_seed_rows() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-no-seed").await?;
    assert_eq!(catalogue_version_count(&admin).await?, 0);
    assert_eq!(catalogue_option_count(&admin).await?, 0);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_initial_bootstrap_publishes_one_active() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-initial").await?;
    assert_eq!(catalogue_version_count(&admin).await?, 0);

    let publisher_url = create_publisher_url(&admin, &database).await?;
    let session = publisher_session(&publisher_url).await?;
    assert_eq!(
        session.import_approved().await?,
        language_profile::application::import_catalogue::ImportCatalogueResult::Published {
            catalogue_version: language_profile::domain::catalogue::CatalogueVersion::new(
                EMBEDDED_CATALOGUE_VERSION
            )?,
        }
    );

    assert_active_source(&admin, approved_source_bytes()).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_exact_reload_is_noop() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-reload").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let session = publisher_session(&publisher_url).await?;
    let first = session.import_approved().await?;
    let before_versions = catalogue_version_count(&admin).await?;
    let before_options = catalogue_option_count(&admin).await?;
    let second = session.import_approved().await?;

    assert!(matches!(
        first,
        language_profile::application::import_catalogue::ImportCatalogueResult::Published { .. }
    ));
    assert!(matches!(
        second,
        language_profile::application::import_catalogue::ImportCatalogueResult::AlreadyCurrent { .. }
    ));
    assert_eq!(catalogue_version_count(&admin).await?, before_versions);
    assert_eq!(catalogue_option_count(&admin).await?, before_options);
    assert_active_source(&admin, approved_source_bytes()).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_embedded_replaces_bootstrap_v1() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-replace-v1").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    publish_v1(&publisher_runtime(&publisher_url).await?).await?;

    let session = publisher_session(&publisher_url).await?;
    assert_eq!(
        session.import_approved().await?,
        ImportCatalogueResult::Published {
            catalogue_version: CatalogueVersion::new(EMBEDDED_CATALOGUE_VERSION)?,
        }
    );

    let statuses: Vec<(i64, String)> = catalogue_version_rows(&admin)
        .await?
        .into_iter()
        .map(|(version, status, _)| (version, status))
        .collect();
    assert_eq!(
        statuses,
        [(1, "retired".to_owned()), (2, "active".to_owned())]
    );

    let fixture = approved_catalogue()?;
    let repository = CatalogueRuntime::new(admin.clone()).repository();
    let active = repository
        .load_active_published_catalogue()
        .await?
        .context("complete active catalogue")?;
    assert_eq!(active, embedded_catalogue()?);
    let tags: Vec<&str> = active
        .options()
        .iter()
        .map(|option| option.bcp47_tag().as_str())
        .collect();
    assert_eq!(tags, ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"]);
    // DM-001: each kept option names the same tag with the identifier of version 1.
    for option in active.options() {
        let previous = option_by_tag(&fixture, option.bcp47_tag().as_str())
            .context("kept option exists in the fixture")?;
        assert_eq!(option.language_option_id(), previous.language_option_id());
    }
    let active_options: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_option_revisions
          WHERE catalogue_version = 2",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(active_options, EMBEDDED_OPTION_COUNT as i64);

    // Identifiers of version 1 absent from version 2 have no current support in any role.
    let removed: Vec<LanguageOptionId> = fixture
        .options()
        .iter()
        .map(|option| option.language_option_id())
        .filter(|id| {
            !active
                .options()
                .iter()
                .any(|option| option.language_option_id() == *id)
        })
        .collect();
    assert_eq!(
        removed.len(),
        fixture.options().len() - EMBEDDED_OPTION_COUNT
    );
    for id in removed {
        assert_eq!(repository.load_current_option_support(id).await?, None);
    }

    // The retired version 1 stays readable unchanged.
    assert_eq!(
        repository
            .load_published_version(CatalogueVersion::new(1)?)
            .await?
            .context("retired v1 snapshot")?,
        fixture
    );
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_embedded_repeat_over_bootstrap_v1_is_noop() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-replace-v1-repeat").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    publish_v1(&publisher_runtime(&publisher_url).await?).await?;
    let session = publisher_session(&publisher_url).await?;
    assert!(matches!(
        session.import_approved().await?,
        ImportCatalogueResult::Published { .. }
    ));
    let versions_before = catalogue_version_rows(&admin).await?;
    let options_before = catalogue_option_rows(&admin).await?;

    assert_eq!(
        session.import_approved().await?,
        ImportCatalogueResult::AlreadyCurrent {
            catalogue_version: CatalogueVersion::new(EMBEDDED_CATALOGUE_VERSION)?,
        }
    );
    assert_eq!(catalogue_version_rows(&admin).await?, versions_before);
    assert_eq!(catalogue_option_rows(&admin).await?, options_before);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_same_version_changed_digest_rejected() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-same-version").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let before = active_database_state(&admin).await?;

    let candidate = candidate_catalogue(1, |input| {
        input.options[1].localized_name_key = "language.en.reviewed-change".to_owned();
    })?;
    let error = runtime
        .repository()
        .publish(&candidate)
        .await
        .expect_err("same version with changed content must fail");
    assert_eq!(error, CatalogueRepositoryError::DigestConflict);
    assert_eq!(active_database_state(&admin).await?, before);
    assert_eq!(catalogue_version_count(&admin).await?, 1);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_digest_reused_by_other_version_rejected() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-digest-reuse").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let before = active_database_state(&admin).await?;
    let candidate = candidate_catalogue(2, |_| {})?;

    sqlx::query(
        "INSERT INTO language_profile.language_catalogue_versions (
             catalogue_version, status, published_at, content_digest
         ) VALUES (99, 'draft', NULL, $1)",
    )
    .bind(candidate.digest().as_bytes().as_slice())
    .execute(&admin)
    .await?;

    let error = runtime
        .repository()
        .publish(&candidate)
        .await
        .expect_err("digest reuse must fail");
    assert_eq!(error, CatalogueRepositoryError::DigestConflict);
    assert_eq!(active_database_state(&admin).await?, before);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint
               FROM language_profile.language_catalogue_versions
              WHERE catalogue_version = 2",
        )
        .fetch_one(&admin)
        .await?,
        0
    );
    sqlx::query(
        "DELETE FROM language_profile.language_catalogue_versions
          WHERE catalogue_version = 99 AND status = 'draft'",
    )
    .execute(&admin)
    .await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_lower_version_rejected() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-lower-version").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let version_two = candidate_catalogue(2, |_| {})?;
    assert_eq!(
        runtime.repository().publish(&version_two).await?,
        CataloguePublicationResult::Published
    );
    let before = active_database_state(&admin).await?;

    assert_eq!(
        runtime
            .import_source_bytes(BOOTSTRAP_V1)
            .await
            .expect_err("retired lower version cannot reactivate"),
        ImportCatalogueError::VersionConflict
    );
    assert_eq!(active_database_state(&admin).await?, before);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_stable_option_id_rebinding_rejected() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-id-change").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let before = active_database_state(&admin).await?;

    let candidate = candidate_catalogue(2, |input| {
        let english = input
            .options
            .iter_mut()
            .find(|option| option.bcp47_tag == "en")
            .expect("reviewed English option");
        english.region_subtag = Some("GB".to_owned());
        english.bcp47_tag = "en-GB".to_owned();
    })?;
    assert_eq!(
        runtime
            .repository()
            .publish(&candidate)
            .await
            .expect_err("stable ID identity change must fail"),
        CatalogueRepositoryError::StableIdentityConflict
    );
    assert_eq!(active_database_state(&admin).await?, before);
    assert_no_candidate_rows(&admin, 2).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_existing_semantics_new_option_id_rejected() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-identity-id").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let before = active_database_state(&admin).await?;

    let candidate = candidate_catalogue(2, |input| {
        let english = input
            .options
            .iter_mut()
            .find(|option| option.bcp47_tag == "en")
            .expect("reviewed English option");
        english.language_option_id = "f2da5db2-45b7-4e09-97e9-16e942b14d45".to_owned();
    })?;
    assert_eq!(
        runtime
            .repository()
            .publish(&candidate)
            .await
            .expect_err("semantic identity cannot receive a different ID"),
        CatalogueRepositoryError::StableIdentityConflict
    );
    assert_eq!(active_database_state(&admin).await?, before);
    assert_no_candidate_rows(&admin, 2).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_unsupported_evolution_preserves_history() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-evolution").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;

    let v1 = approved_catalogue()?;
    let native = option_by_tag(&v1, "en").context("English option")?;
    let learning = option_by_tag(&v1, "ru").context("Russian option")?;
    let target = option_by_tag(&v1, "ar").context("Arabic option")?;
    let language_set_id = "f1000000-0000-4000-8000-000000000001";
    let product_user_id = "f1000000-0000-4000-8000-000000000002";
    let operation_id = "f1000000-0000-4000-8000-000000000003";

    let mut transaction = admin.begin().await?;
    sqlx::query(
        "INSERT INTO language_profile.language_sets (
             language_set_id, product_user_id, version, native_option_id,
             learning_option_id, catalogue_version, normalization_rule_version,
             accepted_operation_id, created_at
         ) VALUES ($1::uuid, $2::uuid, 1, $3::uuid, $4::uuid, 1, 'v1', $5::uuid,
                   pg_catalog.clock_timestamp())",
    )
    .bind(language_set_id)
    .bind(product_user_id)
    .bind(native.language_option_id().canonical())
    .bind(learning.language_option_id().canonical())
    .bind(operation_id)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO language_profile.language_set_targets (
             language_set_id, target_option_id
         ) VALUES ($1::uuid, $2::uuid)",
    )
    .bind(language_set_id)
    .bind(target.language_option_id().canonical())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;

    let historical_option_before =
        stored_option_bytes(&admin, 1, native.language_option_id()).await?;
    let language_set_before = language_set_bytes(&admin, language_set_id).await?;
    let targets_before = language_set_target_bytes(&admin, language_set_id).await?;

    let version_two = candidate_catalogue(2, |input| {
        let english = input
            .options
            .iter_mut()
            .find(|option| option.bcp47_tag == "en")
            .expect("reviewed English option");
        english.native_supported = false;
        english.learning_supported = false;
        english.target_supported = false;
        english.localized_name_key = "language.en.v2".to_owned();
    })?;
    assert_eq!(
        runtime.repository().publish(&version_two).await?,
        CataloguePublicationResult::Published
    );

    assert_eq!(
        stored_option_bytes(&admin, 1, native.language_option_id()).await?,
        historical_option_before
    );
    assert_eq!(
        language_set_bytes(&admin, language_set_id).await?,
        language_set_before
    );
    assert_eq!(
        language_set_target_bytes(&admin, language_set_id).await?,
        targets_before
    );
    assert_eq!(active_catalogue_version(&admin).await?, 2);

    let support = runtime
        .repository()
        .load_current_option_support(native.language_option_id())
        .await?
        .context("current support for stable English ID")?;
    assert!(!support.native());
    assert!(!support.learning());
    assert!(!support.target());

    let old_snapshot = runtime
        .repository()
        .load_published_version(language_profile::domain::catalogue::CatalogueVersion::new(
            1,
        )?)
        .await?
        .context("retired v1 snapshot")?;
    assert_eq!(old_snapshot, v1);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_publication_failure_rolls_back() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-rollback").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let before = active_database_state(&admin).await?;

    sqlx::raw_sql(
        "CREATE FUNCTION language_profile.fail_catalogue_v2_after_first_option()
         RETURNS trigger
         LANGUAGE plpgsql
         AS $$
         BEGIN
             IF NEW.catalogue_version = 2 AND NEW.bcp47_tag = 'en' THEN
                 RAISE EXCEPTION 'bounded catalogue rollback fixture';
             END IF;
             RETURN NEW;
         END
         $$;
         CREATE TRIGGER fail_catalogue_v2_after_first_option_trg
         BEFORE INSERT ON language_profile.language_option_revisions
         FOR EACH ROW
         EXECUTE PROCEDURE language_profile.fail_catalogue_v2_after_first_option();",
    )
    .execute(&admin)
    .await?;

    let candidate = candidate_catalogue(2, |_| {})?;
    let error = runtime
        .repository()
        .publish(&candidate)
        .await
        .expect_err("test trigger must abort publication");
    assert_eq!(error, CatalogueRepositoryError::PublicationConflict);
    assert_no_candidate_rows(&admin, 2).await?;
    assert_eq!(active_database_state(&admin).await?, before);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_concurrent_exact_import_serializes() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-concurrent-exact").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let first_runtime = publisher_runtime(&publisher_url).await?;
    let second_runtime = publisher_runtime(&publisher_url).await?;
    let version_one = CatalogueVersion::new(1)?;

    let (first, second) = tokio::join!(
        first_runtime.import_source_bytes(BOOTSTRAP_V1),
        second_runtime.import_source_bytes(BOOTSTRAP_V1)
    );
    let results = [first?, second?];
    assert_eq!(
        results
            .iter()
            .filter(|result| {
                **result
                    == ImportCatalogueResult::Published {
                        catalogue_version: version_one,
                    }
            })
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| {
                **result
                    == ImportCatalogueResult::AlreadyCurrent {
                        catalogue_version: version_one,
                    }
            })
            .count(),
        1
    );
    assert_active_source(&admin, BOOTSTRAP_V1).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_concurrent_different_versions_leave_one_active() -> Result<()> {
    let (_environment, database, admin) =
        migrated_database("catalogue-concurrent-versions").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let initial_runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&initial_runtime).await?;

    let version_two = candidate_catalogue(2, |_| {})?;
    let version_three = candidate_catalogue(3, |input| {
        let english = input
            .options
            .iter_mut()
            .find(|option| option.bcp47_tag == "en")
            .expect("reviewed English option");
        english.target_supported = false;
    })?;
    let first_runtime = publisher_runtime(&publisher_url).await?;
    let second_runtime = publisher_runtime(&publisher_url).await?;
    let first_repository = first_runtime.repository();
    let second_repository = second_runtime.repository();
    let (two_result, three_result) = tokio::join!(
        first_repository.publish(&version_two),
        second_repository.publish(&version_three)
    );

    assert_eq!(three_result?, CataloguePublicationResult::Published);
    assert!(matches!(
        two_result,
        Ok(CataloguePublicationResult::Published) | Err(CatalogueRepositoryError::VersionConflict)
    ));
    assert_eq!(active_catalogue_version(&admin).await?, 3);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint
               FROM language_profile.language_catalogue_versions
              WHERE status = 'active'",
        )
        .fetch_one(&admin)
        .await?,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint
               FROM language_profile.language_catalogue_versions
              WHERE status = 'draft'",
        )
        .fetch_one(&admin)
        .await?,
        0
    );
    let revision_counts: Vec<i64> = sqlx::query_scalar(
        "SELECT COUNT(o.language_option_id)::bigint
           FROM language_profile.language_catalogue_versions v
           LEFT JOIN language_profile.language_option_revisions o
             ON o.catalogue_version = v.catalogue_version
          GROUP BY v.catalogue_version
          ORDER BY v.catalogue_version",
    )
    .fetch_all(&admin)
    .await?;
    let expected_revisions =
        i64::try_from(version_two.options().len()).expect("catalogue option count fits i64");
    assert!(
        revision_counts
            .iter()
            .all(|count| *count == expected_revisions),
        "each published catalogue version must keep every option revision"
    );
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_publisher_role_is_least_privileged() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-role").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let publisher = publisher_pool(&publisher_url).await?;
    let runtime = CatalogueRuntime::new(publisher.clone());
    publish_v1(&runtime).await?;

    let role_attributes: (bool, bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT rolcanlogin, rolsuper, rolcreatedb, rolcreaterole, rolreplication, rolbypassrls
           FROM pg_catalog.pg_roles
          WHERE rolname = 'lewo_catalogue_publisher'",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(role_attributes, (false, false, false, false, false, false));

    for forbidden_sql in [
        "UPDATE language_profile.language_option_revisions
            SET native_supported = false WHERE catalogue_version = 1",
        "UPDATE language_profile.language_catalogue_versions
            SET catalogue_version = 2 WHERE catalogue_version = 1",
        "UPDATE language_profile.language_catalogue_versions
            SET content_digest = decode(repeat('01', 32), 'hex') WHERE catalogue_version = 1",
        "DELETE FROM language_profile.language_option_revisions WHERE catalogue_version = 1",
        "DELETE FROM language_profile.language_catalogue_versions WHERE catalogue_version = 1",
        "SELECT * FROM language_profile.language_sets",
        "SELECT * FROM identity_access.product_users",
        "SELECT * FROM onboarding.onboarding_sessions",
        "INSERT INTO public._sqlx_migrations (
             version, description, installed_on, success, checksum, execution_time
         ) VALUES (999999, 'forbidden', now(), true, decode(repeat('00', 48), 'hex'), 0)",
        "CREATE SCHEMA publisher_forbidden",
        "CREATE TABLE language_profile.publisher_forbidden(id integer)",
        "CREATE TEMPORARY TABLE publisher_forbidden_temp(id integer)",
        "CREATE EXTENSION hstore",
        "CREATE ROLE publisher_forbidden_role",
        "CREATE DATABASE publisher_forbidden_database",
    ] {
        assert!(
            sqlx::raw_sql(sqlx::AssertSqlSafe(forbidden_sql.to_owned()))
                .execute(&publisher)
                .await
                .is_err(),
            "publisher unexpectedly executed forbidden operation"
        );
    }

    let can_select_versions: bool = sqlx::query_scalar(
        "SELECT pg_catalog.has_table_privilege(
             current_user,
             'language_profile.language_catalogue_versions',
             'SELECT'
         )",
    )
    .fetch_one(&publisher)
    .await?;
    let can_delete_versions: bool = sqlx::query_scalar(
        "SELECT pg_catalog.has_table_privilege(
             current_user,
             'language_profile.language_catalogue_versions',
             'DELETE'
         )",
    )
    .fetch_one(&publisher)
    .await?;
    assert!(can_select_versions);
    assert!(!can_delete_versions);
    for (column, expected) in [
        ("status", true),
        ("published_at", true),
        ("catalogue_version", false),
        ("content_digest", false),
    ] {
        let allowed: bool = sqlx::query_scalar(
            "SELECT pg_catalog.has_column_privilege(
                 current_user,
                 'language_profile.language_catalogue_versions',
                 $1,
                 'UPDATE'
             )",
        )
        .bind(column)
        .fetch_one(&publisher)
        .await?;
        assert_eq!(allowed, expected, "unexpected UPDATE ACL for {column}");
    }
    for option_column in [
        "language_option_id",
        "native_supported",
        "learning_supported",
        "target_supported",
        "localized_name_key",
        "autonym_nfc",
    ] {
        let allowed: bool = sqlx::query_scalar(
            "SELECT pg_catalog.has_column_privilege(
                 current_user,
                 'language_profile.language_option_revisions',
                 $1,
                 'UPDATE'
             )",
        )
        .bind(option_column)
        .fetch_one(&publisher)
        .await?;
        assert!(!allowed, "unexpected option UPDATE ACL for {option_column}");
    }
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_publisher_search_path_is_fixed() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-search-path").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let session = publisher_session(&publisher_url).await?;
    assert!(session.search_path_is_fixed().await?);
    assert!(matches!(
        session.import_approved().await?,
        language_profile::application::import_catalogue::ImportCatalogueResult::Published { .. }
    ));
    assert_active_source(&admin, approved_source_bytes()).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_import_binary_first_and_second_run() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-binary-reload").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let directory = TestDirectory::new("binary-outside-source")?;
    let binary = import_binary()?;

    let first = run_import_binary(&binary, &publisher_url, directory.path())?;
    assert_process_success(&first)?;
    assert_eq!(
        String::from_utf8_lossy(&first.stdout).trim(),
        "catalogue import ok: published version 2"
    );
    assert_eq!(String::from_utf8_lossy(&first.stderr), "");

    let second = run_import_binary(&binary, &publisher_url, directory.path())?;
    assert_process_success(&second)?;
    assert_eq!(
        String::from_utf8_lossy(&second.stdout).trim(),
        "catalogue import ok: version 2 already current"
    );
    assert_eq!(String::from_utf8_lossy(&second.stderr), "");
    assert_active_source(&admin, approved_source_bytes()).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_import_binary_works_outside_source_tree() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-binary-embedded").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let directory = TestDirectory::new("standalone-import-cwd")?;
    assert!(!directory.path().starts_with(repository_root()));

    let output = run_import_binary(&import_binary()?, &publisher_url, directory.path())?;
    assert_process_success(&output)?;
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("catalogue import ok: published version 2")
    );
    assert_active_source(&admin, approved_source_bytes()).await?;
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_readiness_fails_without_catalogue() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-ready-empty").await?;
    let runtime = CatalogueRuntime::new(admin.clone());
    let router = health_routes_with_catalogue(ReadinessHandle::new(ReadinessState::Ready), runtime);

    let (live_status, live_body) = route_response(router.clone(), "/live").await?;
    assert_eq!(live_status, axum::http::StatusCode::OK);
    assert_eq!(
        live_body.pointer("/status").and_then(Value::as_str),
        Some("live")
    );
    let (status, body) = route_response(router.clone(), "/ready").await?;
    assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );
    assert_eq!(
        body.pointer("/status").and_then(Value::as_str),
        Some("not_ready")
    );

    // A structurally present active row with no revisions is still unavailable.
    sqlx::query(
        "INSERT INTO language_profile.language_catalogue_versions (
             catalogue_version, status, published_at, content_digest
         ) VALUES (1, 'draft', NULL, decode(repeat('00', 32), 'hex'))",
    )
    .execute(&admin)
    .await?;
    sqlx::query(
        "UPDATE language_profile.language_catalogue_versions
            SET status = 'active', published_at = pg_catalog.clock_timestamp()
          WHERE catalogue_version = 1",
    )
    .execute(&admin)
    .await?;
    let (empty_status, empty_body) = route_response(router.clone(), "/ready").await?;
    assert_eq!(empty_status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        empty_body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );

    // Closing every clone of the probe pool also fails closed without changing liveness.
    admin.close().await;
    let (closed_status, closed_body) = route_response(router.clone(), "/ready").await?;
    assert_eq!(closed_status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        closed_body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );
    let (closed_live_status, _) = route_response(router, "/live").await?;
    assert_eq!(closed_live_status, axum::http::StatusCode::OK);
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_readiness_succeeds_with_valid_active_catalogue() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-ready-valid").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let router =
        health_routes_with_catalogue(ReadinessHandle::new(ReadinessState::Ready), runtime.clone());

    let (status, body) = route_response(router.clone(), "/ready").await?;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(
        body.pointer("/status").and_then(Value::as_str),
        Some("ready")
    );
    assert!(body.get("reason").is_none());

    // A valid v2 may preserve every stable identity while disabling one role for all
    // options; that catalogue is publishable history but cannot make runtime ready.
    let without_targets = candidate_catalogue(2, |input| {
        for option in &mut input.options {
            option.target_supported = false;
        }
    })?;
    assert_eq!(
        runtime.repository().publish(&without_targets).await?,
        CataloguePublicationResult::Published
    );
    let (unsupported_status, unsupported_body) = route_response(router, "/ready").await?;
    assert_eq!(
        unsupported_status,
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        unsupported_body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_readiness_preserves_existing_not_ready_reason() -> Result<()> {
    let (_environment, database, admin) =
        migrated_database("catalogue-ready-preserve-reason").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;
    let router = health_routes_with_catalogue(
        ReadinessHandle::new(ReadinessState::NotReady {
            reason: CUSTOM_NOT_READY_REASON,
        }),
        runtime,
    );

    let (status, body) = route_response(router, "/ready").await?;
    assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body.pointer("/status").and_then(Value::as_str),
        Some("not_ready")
    );
    assert_eq!(
        body.pointer("/reason").and_then(Value::as_str),
        Some(CUSTOM_NOT_READY_REASON)
    );
    assert_ne!(
        body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );
    database.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_readiness_fails_for_digest_drift() -> Result<()> {
    let (_environment, database, admin) = migrated_database("catalogue-ready-drift").await?;
    let publisher_url = create_publisher_url(&admin, &database).await?;
    let runtime = publisher_runtime(&publisher_url).await?;
    publish_v1(&runtime).await?;

    sqlx::raw_sql(
        "ALTER TABLE language_profile.language_option_revisions
             DISABLE TRIGGER language_option_revisions_immutability_trg;
         UPDATE language_profile.language_option_revisions
            SET localized_name_key = 'language.en.corrupt'
          WHERE catalogue_version = 1 AND bcp47_tag = 'en';
         ALTER TABLE language_profile.language_option_revisions
             ENABLE TRIGGER language_option_revisions_immutability_trg;",
    )
    .execute(&admin)
    .await?;

    let router = health_routes_with_catalogue(ReadinessHandle::new(ReadinessState::Ready), runtime);
    let (status, body) = route_response(router, "/ready").await?;
    assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body.pointer("/reason").and_then(Value::as_str),
        Some(REASON_LANGUAGE_CATALOGUE_UNAVAILABLE)
    );
    assert!(!body.to_string().contains("language.en.corrupt"));
    database.cleanup().await?;
    Ok(())
}

async fn migrated_database(prefix: &str) -> Result<(PostgresTestEnv, IsolatedDatabase, PgPool)> {
    let environment = PostgresTestEnv::start().await?;
    let database = environment.create_isolated_database(prefix).await?;
    let report = run_reviewed_migrations(&MigrationConnection::new(database.database_url()))
        .await
        .context("run reviewed migrations")?;
    assert!(
        report.versions.contains(&4001),
        "roles migration 4001 with the catalogue publisher was not applied: {:?}",
        report.versions
    );
    let admin = database.connect_pool().await?;
    Ok((environment, database, admin))
}

async fn create_publisher_url(admin: &PgPool, database: &IsolatedDatabase) -> Result<String> {
    let suffix = TEMP_DIRECTORY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let username = format!("catalogue_publisher_test_{suffix}");
    let password = format!("catalogue_pw_{suffix}");
    let create_role = format!(
        "CREATE ROLE {username} LOGIN PASSWORD '{password}' IN ROLE lewo_catalogue_publisher"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(create_role))
        .execute(admin)
        .await?;
    let connect_grant = format!(
        "GRANT CONNECT ON DATABASE \"{}\" TO {username}",
        database.name()
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(connect_grant))
        .execute(admin)
        .await?;

    let mut url = Url::parse(&database.database_url())?;
    url.set_username(&username)
        .map_err(|()| anyhow::anyhow!("set bounded publisher username"))?;
    url.set_password(Some(&password))
        .map_err(|()| anyhow::anyhow!("set bounded publisher password"))?;
    Ok(url.to_string())
}

async fn publisher_session(url: &str) -> Result<CatalogueImportSession> {
    let connection = CataloguePublisherConnection::new(url.to_owned())?;
    CatalogueImportSession::connect(&connection)
        .await
        .map_err(Into::into)
}

async fn publisher_pool(url: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET search_path TO language_profile, pg_catalog")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(url)
        .await
        .context("connect bounded catalogue publisher pool")
}

async fn publisher_runtime(url: &str) -> Result<CatalogueRuntime> {
    Ok(CatalogueRuntime::new(publisher_pool(url).await?))
}

async fn publish_v1(runtime: &CatalogueRuntime) -> Result<()> {
    assert_eq!(
        runtime.import_source_bytes(BOOTSTRAP_V1).await?,
        ImportCatalogueResult::Published {
            catalogue_version: CatalogueVersion::new(1)?,
        }
    );
    Ok(())
}

fn candidate_catalogue(
    version: u64,
    mutate: impl FnOnce(&mut CatalogueInput),
) -> Result<ValidatedCatalogue> {
    let mut input = approved_input()?;
    input.catalogue_version = version;
    mutate(&mut input);
    let input = input.with_recomputed_digest()?;
    ValidatedCatalogue::try_from_input(input).map_err(Into::into)
}

async fn catalogue_version_count(pool: &PgPool) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.language_catalogue_versions",
    )
    .fetch_one(pool)
    .await?)
}

async fn catalogue_option_count(pool: &PgPool) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM language_profile.language_option_revisions",
    )
    .fetch_one(pool)
    .await?)
}

/// Every catalogue version row as (version, status, published_at text), in version order.
async fn catalogue_version_rows(pool: &PgPool) -> Result<Vec<(i64, String, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT catalogue_version, status, published_at::text
           FROM language_profile.language_catalogue_versions
          ORDER BY catalogue_version",
    )
    .fetch_all(pool)
    .await?)
}

/// Every option revision row as JSON text, in version and identifier order.
async fn catalogue_option_rows(pool: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(o)::text
           FROM language_profile.language_option_revisions o
          ORDER BY o.catalogue_version, o.language_option_id",
    )
    .fetch_all(pool)
    .await?)
}

async fn active_catalogue_version(pool: &PgPool) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT catalogue_version
           FROM language_profile.language_catalogue_versions
          WHERE status = 'active'",
    )
    .fetch_one(pool)
    .await?)
}

async fn active_database_state(pool: &PgPool) -> Result<(i64, Vec<u8>, i64)> {
    let row = sqlx::query(
        "SELECT v.catalogue_version, v.content_digest, COUNT(o.language_option_id)::bigint
           FROM language_profile.language_catalogue_versions v
           JOIN language_profile.language_option_revisions o
             ON o.catalogue_version = v.catalogue_version
          WHERE v.status = 'active'
          GROUP BY v.catalogue_version, v.content_digest",
    )
    .fetch_one(pool)
    .await?;
    Ok((row.try_get(0)?, row.try_get(1)?, row.try_get(2)?))
}

/// The only published version is `source`, active with its options and digest.
async fn assert_active_source(pool: &PgPool, source: &[u8]) -> Result<()> {
    let (version, stored_digest, option_count) = active_database_state(pool).await?;
    assert_eq!(
        version,
        i64::try_from(input_from(source)?.catalogue_version)?
    );
    assert_eq!(option_count, catalogue_from(source)?.options().len() as i64);
    assert_eq!(
        stored_digest.as_slice(),
        catalogue_from(source)?.digest().as_bytes()
    );
    assert_eq!(catalogue_version_count(pool).await?, 1);
    assert_eq!(catalogue_option_count(pool).await?, option_count);
    let loaded = CatalogueRuntime::new(pool.clone())
        .repository()
        .load_active_published_catalogue()
        .await?
        .context("complete active catalogue")?;
    assert_eq!(loaded, catalogue_from(source)?);
    assert_eq!(loaded.digest(), input_from(source)?.recompute_digest()?);
    Ok(())
}

async fn assert_no_candidate_rows(pool: &PgPool, version: i64) -> Result<()> {
    let versions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_catalogue_versions
          WHERE catalogue_version = $1",
    )
    .bind(version)
    .fetch_one(pool)
    .await?;
    let options: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM language_profile.language_option_revisions
          WHERE catalogue_version = $1",
    )
    .bind(version)
    .fetch_one(pool)
    .await?;
    assert_eq!((versions, options), (0, 0));
    Ok(())
}

async fn stored_option_bytes(pool: &PgPool, version: i64, id: LanguageOptionId) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT catalogue_version, language_option_id, language_subtag, script_subtag,
                      region_subtag, bcp47_tag, direction, native_supported,
                      learning_supported, target_supported, requires_script_selection,
                      localized_name_key, autonym_nfc
                 FROM language_profile.language_option_revisions
                WHERE catalogue_version = $1 AND language_option_id = $2::uuid
           ) AS row_value",
    )
    .bind(version)
    .bind(id.canonical())
    .fetch_one(pool)
    .await?)
}

async fn language_set_bytes(pool: &PgPool, id: &str) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT language_set_id, product_user_id, version, native_option_id,
                      learning_option_id, catalogue_version, normalization_rule_version,
                      accepted_operation_id, created_at
                 FROM language_profile.language_sets
                WHERE language_set_id = $1::uuid
           ) AS row_value",
    )
    .bind(id)
    .fetch_one(pool)
    .await?)
}

async fn language_set_target_bytes(pool: &PgPool, id: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.row_to_json(row_value)::text
           FROM (
               SELECT language_set_id, target_option_id
                 FROM language_profile.language_set_targets
                WHERE language_set_id = $1::uuid
                ORDER BY target_option_id
           ) AS row_value",
    )
    .bind(id)
    .fetch_all(pool)
    .await?)
}

fn run_import_binary(binary: &Path, url: &str, cwd: &Path) -> Result<Output> {
    Command::new(binary)
        .env_clear()
        .env("LEWO_DATABASE_CATALOGUE_PUBLISH_URL", url)
        .current_dir(cwd)
        .output()
        .context("run embedded catalogue importer")
}

async fn route_response(
    router: axum::Router,
    path: &str,
) -> Result<(axum::http::StatusCode, Value)> {
    let response = router
        .oneshot(
            axum::http::Request::builder()
                .uri(path)
                .body(Body::empty())?,
        )
        .await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((status, serde_json::from_slice(&bytes)?))
}

fn approved_input() -> Result<CatalogueInput> {
    input_from(BOOTSTRAP_V1)
}

fn approved_catalogue() -> Result<ValidatedCatalogue> {
    catalogue_from(BOOTSTRAP_V1)
}

fn embedded_input() -> Result<CatalogueInput> {
    input_from(approved_source_bytes())
}

fn embedded_catalogue() -> Result<ValidatedCatalogue> {
    catalogue_from(approved_source_bytes())
}

fn input_from(source: &[u8]) -> Result<CatalogueInput> {
    parse_source_bytes(source).map_err(Into::into)
}

fn catalogue_from(source: &[u8]) -> Result<ValidatedCatalogue> {
    ValidatedCatalogue::try_from_input(input_from(source)?).map_err(Into::into)
}

fn option_by_tag<'a>(
    catalogue: &'a ValidatedCatalogue,
    tag: &str,
) -> Option<&'a language_profile::domain::catalogue::LanguageOptionRevision> {
    catalogue
        .options()
        .iter()
        .find(|option| option.bcp47_tag().as_str() == tag)
}

fn assert_validation_error(
    input: CatalogueInput,
    field: CatalogueField,
    category: CatalogueValidationCategory,
) {
    let error = ValidatedCatalogue::try_from_input(input).expect_err("catalogue must be rejected");
    assert_eq!(error.field(), field);
    assert_eq!(error.category(), category);
}

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn backend_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn wrapper_path() -> PathBuf {
    repository_root().join("deploy/scripts/import-catalogue.sh")
}

fn write_executable(path: &Path, contents: &str) -> Result<()> {
    fs::write(path, contents).with_context(|| format!("write {}", path.display()))?;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

fn run_wrapper(migrate: &Path, import: &Path, log: &Path, cwd: &Path) -> Result<Output> {
    Command::new("/bin/sh")
        .arg(wrapper_path())
        .env_clear()
        .env("LEWO_MIGRATE_BIN", migrate)
        .env("LEWO_IMPORT_CATALOGUE_BIN", import)
        .env("LEWO_WRAPPER_TEST_LOG", log)
        .current_dir(cwd)
        .output()
        .context("run catalogue import wrapper")
}

fn assert_process_success(output: &Output) -> Result<()> {
    if !output.status.success() {
        bail!(
            "process failed with {:?}\nstdout:\n{}\nstderr:\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

fn read_optional(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(contents),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

fn import_binary() -> Result<PathBuf> {
    match IMPORT_BINARY.get_or_init(build_import_binary) {
        Ok(path) => Ok(path.clone()),
        Err(message) => bail!("{message}"),
    }
}

fn build_import_binary() -> std::result::Result<PathBuf, String> {
    let output = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "-p",
            "api_runtime",
            "--bin",
            "import_catalogue",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(backend_root())
        .output()
        .map_err(|error| format!("failed to invoke cargo build: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "import_catalogue build failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(Value::as_str) == Some("compiler-artifact")
            && message.pointer("/target/name").and_then(Value::as_str) == Some("import_catalogue")
            && let Some(executable) = message.get("executable").and_then(Value::as_str)
        {
            return Ok(PathBuf::from(executable));
        }
    }
    Err("cargo build did not report the import_catalogue executable".to_owned())
}

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new(label: &str) -> Result<Self> {
        let counter = TEMP_DIRECTORY_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "lewo-{label}-{}-{nanos}-{counter}",
            std::process::id()
        ));
        fs::create_dir(&path).with_context(|| format!("create {}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
