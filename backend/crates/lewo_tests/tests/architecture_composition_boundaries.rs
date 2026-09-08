//! Composition-boundary architecture suite (T146).
//!
//! Applies the shared test-only policy engine in `test_support::architecture` to
//! `api_runtime` composition sources and synthetic scanner edge cases. Rejects imports
//! of another module's `infrastructure` namespace and SQLx row types (`FromRow`,
//! `PgRow`). Production crates must not depend on `test_support`; this helper is not a
//! production architecture framework.

use anyhow::{Result, bail};
use test_support::architecture::{
    collect_rust_sources, evaluate_composition_source, find_repo_root, repo_relative,
    scan_composition_file,
};

const COMPOSITION_ROOT: &str = "backend/crates/api_runtime/src/composition";

fn scan_composition_tree() -> Result<Vec<test_support::architecture::ArchitectureViolation>> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, COMPOSITION_ROOT)?;
    let mut violations = Vec::new();
    for path in files {
        violations.extend(scan_composition_file(&repo, &path)?);
    }
    Ok(violations)
}

#[test]
fn architecture_composition_sources_forbid_infrastructure_and_sqlx_row_types() -> Result<()> {
    let violations = scan_composition_tree()?;
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("composition infrastructure/SQLx-row policy violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_composition_discovery_includes_guided_baseline_workflow() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, COMPOSITION_ROOT)?;
    let rels: Vec<String> = files
        .iter()
        .map(|path| repo_relative(&repo, path))
        .collect::<Result<Vec<_>>>()?;
    assert!(
        rels.iter()
            .any(|p| p.ends_with("/resolve_onboarding_screen.rs")),
        "guided baseline composition source missing from discovery: {rels:?}"
    );
    Ok(())
}

#[test]
fn architecture_composition_policy_rejects_module_infrastructure_import() {
    let source = "use language_profile::infrastructure::PgAdapter;\n";
    let violations = evaluate_composition_source("synthetic/composition/infra.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_grouped_infrastructure_import() {
    let source = "use onboarding::{application, infrastructure::SessionRow};\n";
    let violations = evaluate_composition_source("synthetic/composition/grouped_infra.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected grouped infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_aliased_infrastructure_import() {
    let source = r#"
        use identity_access as ia;
        use ia::infrastructure::PolicyRow;
    "#;
    let violations = evaluate_composition_source("synthetic/composition/aliased_infra.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected aliased infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_from_row_import() {
    let source = "use sqlx::FromRow;\n";
    let violations = evaluate_composition_source("synthetic/composition/from_row.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_sqlx_row_type" && v.token == "FromRow"),
        "expected FromRow rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_pg_row_path() {
    let source = "use sqlx::postgres::PgRow;\n";
    let violations = evaluate_composition_source("synthetic/composition/pg_row.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_sqlx_row_type" && v.token == "PgRow"),
        "expected PgRow rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_spaced_pg_row_path() {
    let source = "fn map(row: sqlx :: postgres :: PgRow) {}\n";
    let violations = evaluate_composition_source("synthetic/composition/spaced_pg_row.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_sqlx_row_type" && v.token == "PgRow"),
        "expected spaced PgRow rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_derive_from_row() {
    let source = r#"
        #[derive(sqlx::FromRow)]
        struct ProfileRow {
            id: i64,
        }
    "#;
    let violations =
        evaluate_composition_source("synthetic/composition/derive_from_row.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_sqlx_row_type" && v.token == "FromRow"),
        "expected derive(FromRow) rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_grouped_from_row_import() {
    let source = "use sqlx::{FromRow, PgPool};\n";
    let violations =
        evaluate_composition_source("synthetic/composition/grouped_from_row.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_sqlx_row_type" && v.token == "FromRow"),
        "expected grouped FromRow rejection, got {violations:?}"
    );
    assert!(
        violations
            .iter()
            .all(|v| v.rule != "composition_forbids_sqlx_row_type" || v.token != "PgPool"),
        "PgPool must not be treated as a row type: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_accepts_public_application_api() {
    let source = r#"
        use identity_access::application::ResolveProductUser;
        use language_profile::application::{ReadCatalogue, ReadLanguageProfile};
        use onboarding::application::create_or_resume_screen_resolution;
    "#;
    let violations = evaluate_composition_source("synthetic/composition/public_api.rs", source);
    assert!(
        violations.is_empty(),
        "public application imports rejected: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_accepts_sqlx_pool_and_row_trait() {
    let source = r#"
        use sqlx::migrate::Migrator;
        use sqlx::postgres::PgPoolOptions;
        use sqlx::{PgPool, Row};

        async fn ledger(pool: &PgPool) {
            let rows = sqlx::query("SELECT version FROM public._sqlx_migrations")
                .fetch_all(pool)
                .await
                .unwrap();
            for row in rows {
                let _: i64 = row.try_get(0).unwrap();
            }
        }
    "#;
    let violations = evaluate_composition_source("synthetic/composition/pool_row_trait.rs", source);
    assert!(
        violations.is_empty(),
        "pool/migrator/sqlx::Row ledger access must remain allowed: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_ignores_comment_and_string_row_mentions() {
    let source = r#"
        // Do not import identity_access::infrastructure or sqlx::FromRow / PgRow.
        use identity_access::application;
        const NOTE: &str = "FromRow PgRow infrastructure";
        pub fn wire() {
            let _ = application::ports;
        }
    "#;
    let violations = evaluate_composition_source("synthetic/composition/comments.rs", source);
    assert!(
        violations.is_empty(),
        "comment/string false positive: {violations:?}"
    );
}
