//! Composition-boundary architecture suite (T146, extended by T283).
//!
//! Applies the shared test-only policy engine in `test_support::architecture` to
//! `api_runtime` composition sources and synthetic scanner edge cases. Rejects imports
//! of another module's `infrastructure` namespace and SQLx row types (`FromRow`,
//! `PgRow`). Production crates must not depend on `test_support`; this helper is not a
//! production architecture framework. T283 re-applies the same scanner to guided and
//! final composition and checks that discovery did not skip late sources. Feature 018
//! (LEWO-018-T002) adds the `knowledge` and `learning` crates to the module inventory.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use test_support::architecture::{
    collect_rust_sources, evaluate_composition_source, find_repo_root, repo_relative,
    scan_composition_file,
};

const COMPOSITION_ROOT: &str = "backend/crates/api_runtime/src/composition";

/// Guided baseline composition plus the final runtime composition that extends it.
const GUIDED_AND_FINAL_COMPOSITION_SURFACES: &[&str] = &[
    "backend/crates/api_runtime/src/composition/guided_application.rs",
    "backend/crates/api_runtime/src/composition/resolve_onboarding_screen.rs",
    "backend/crates/api_runtime/src/composition/application.rs",
    "backend/crates/api_runtime/src/composition/lifecycle.rs",
    "backend/crates/api_runtime/src/composition/full_readiness.rs",
];

fn path_has_excluded_component(rel: &str) -> bool {
    rel.split('/')
        .any(|seg| seg == "target" || seg.starts_with('.'))
}

fn walk_rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            walk_rust_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn list_composition_sources_including_excluded(repo: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    walk_rust_files(&repo.join(COMPOSITION_ROOT), &mut files)?;
    let mut rels = Vec::with_capacity(files.len());
    for path in files {
        rels.push(repo_relative(repo, &path)?);
    }
    rels.sort();
    Ok(rels)
}

fn find_named_composition_directories(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "target" {
            continue;
        }
        if name == "composition" {
            out.push(path);
            continue;
        }
        find_named_composition_directories(&path, out)?;
    }
    Ok(())
}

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
fn architecture_composition_discovery_includes_guided_and_final_sources() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, COMPOSITION_ROOT)?;
    let rels: Vec<String> = files
        .iter()
        .map(|path| repo_relative(&repo, path))
        .collect::<Result<Vec<_>>>()?;
    for surface in GUIDED_AND_FINAL_COMPOSITION_SURFACES {
        assert!(
            rels.iter().any(|p| p == surface),
            "guided/final composition surface missing from discovery: {surface}; have {rels:?}"
        );
    }
    Ok(())
}

#[test]
fn architecture_composition_policy_covers_guided_and_final_sources() -> Result<()> {
    let repo = find_repo_root()?;
    let mut violations = Vec::new();
    for surface in GUIDED_AND_FINAL_COMPOSITION_SURFACES {
        let path = repo.join(surface);
        if !path.is_file() {
            bail!("guided/final composition surface is not a file: {surface}");
        }
        violations.extend(scan_composition_file(&repo, &path)?);
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("guided/final composition policy violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_composition_discovery_does_not_miss_or_skip_late_sources() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, COMPOSITION_ROOT)?;
    let mut discovered: Vec<String> = files
        .iter()
        .map(|path| repo_relative(&repo, path))
        .collect::<Result<Vec<_>>>()?;
    discovered.sort();
    let all = list_composition_sources_including_excluded(&repo)?;
    let escaped: Vec<_> = all
        .iter()
        .filter(|rel| path_has_excluded_component(rel))
        .cloned()
        .collect();
    if !escaped.is_empty() {
        bail!("composition sources in excluded directories escaped discovery: {escaped:?}");
    }
    assert_eq!(
        discovered, all,
        "T146 composition discovery missed composition files or included extras"
    );
    Ok(())
}

#[test]
fn architecture_composition_discovery_rejects_off_wire_composition_trees() -> Result<()> {
    let repo = find_repo_root()?;
    let crates_root = repo.join("backend/crates");
    let mut found = Vec::new();
    find_named_composition_directories(&crates_root, &mut found)?;
    let mut unexpected = Vec::new();
    for dir in found {
        let rel = repo_relative(&repo, &dir)?;
        if rel != COMPOSITION_ROOT {
            unexpected.push(rel);
        }
    }
    if !unexpected.is_empty() {
        bail!(
            "composition directories outside {COMPOSITION_ROOT} escaped discovery: {unexpected:?}"
        );
    }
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
fn architecture_composition_policy_rejects_knowledge_and_learning_infrastructure_imports() {
    for (module, source) in [
        (
            "knowledge",
            "use knowledge::infrastructure::PgLookupStore;\n",
        ),
        ("learning", "use learning::{infrastructure::PgUnitStore};\n"),
        (
            "learning",
            "use learning as lr;\nuse lr::infrastructure::PgUnitStore;\n",
        ),
    ] {
        let violations =
            evaluate_composition_source("synthetic/composition/vocabulary_infra.rs", source);
        assert!(
            violations
                .iter()
                .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
            "expected {module} infrastructure rejection, got {violations:?}"
        );
    }
}

#[test]
fn architecture_composition_policy_accepts_knowledge_and_learning_public_api() {
    let source = r#"
        use knowledge::application::LookupPort;
        use learning::{application::SaveLearningUnit, interface};
    "#;
    let violations = evaluate_composition_source("synthetic/composition/vocabulary.rs", source);
    assert!(
        violations.is_empty(),
        "knowledge/learning public imports rejected: {violations:?}"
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
