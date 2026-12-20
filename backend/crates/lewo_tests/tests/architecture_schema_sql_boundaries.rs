//! Schema / SQL / composition boundary architecture suite (T040, extended by T283).
//!
//! Applies the shared test-only policy engine in `test_support::architecture` to the
//! real repository and synthetic scanner edge cases. Source-level architecture only;
//! runtime pools/roles are Phase 6/7 evidence. T283 re-applies the same scanner to
//! late-created application surfaces and checks that discovery did not skip them.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use test_support::architecture::{
    collect_rust_sources, crate_name_from_repo_path, discover_application_source_rels,
    discover_application_sources, evaluate_application_sql_source, evaluate_composition_source,
    evaluate_foreign_sql_name_source, evaluate_schema_ownership_source, find_repo_root,
    knowledge_sql_names, owning_module_from_path, repo_relative, scan_application_file,
    scan_composition_file, scan_foreign_sql_name_file, scan_schema_ownership_file, schema_owners,
};

const DOMAIN_MODULES: &[&str] = &[
    "identity_access",
    "language_profile",
    "onboarding",
    "account_policy",
    "knowledge",
    "learning",
];

/// Application files introduced after the original T040 inventory (export/deletion/
/// cleanup services and their retention ports).
const LATE_APPLICATION_FILES: &[&str] = &[
    "export_contribution.rs",
    "deletion_contribution.rs",
    "cleanup_retention.rs",
    "ports/retention_repository.rs",
];

/// Feature 001 late-phase surfaces; account_policy data-rights files are a later task.
const LATE_APPLICATION_MODULES: &[&str] = &["identity_access", "language_profile", "onboarding"];

fn late_application_surfaces() -> Vec<String> {
    let mut out = Vec::new();
    for module in LATE_APPLICATION_MODULES {
        for file in LATE_APPLICATION_FILES {
            out.push(format!("backend/crates/{module}/src/application/{file}"));
        }
    }
    out
}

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

fn list_crate_src_application_sources(repo: &Path) -> Result<Vec<String>> {
    let crates_root = repo.join("backend/crates");
    let mut files = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&crates_root)
        .with_context(|| format!("read {}", crates_root.display()))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        walk_rust_files(&path.join("src/application"), &mut files)?;
    }
    let mut rels = Vec::with_capacity(files.len());
    for path in files {
        rels.push(repo_relative(repo, &path)?);
    }
    rels.sort();
    Ok(rels)
}

fn find_named_application_directories(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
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
        if name == "application" {
            out.push(path);
            continue;
        }
        find_named_application_directories(&path, out)?;
    }
    Ok(())
}

#[test]
fn architecture_application_layers_forbid_sql_drivers() -> Result<()> {
    let repo = find_repo_root()?;
    let mut violations = Vec::new();
    for path in discover_application_sources(&repo)? {
        violations.extend(scan_application_file(&repo, &path)?);
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("application SQL policy violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_application_discovery_finds_current_modules() -> Result<()> {
    let repo = find_repo_root()?;
    let rels = discover_application_source_rels(&repo)?;
    assert!(
        !rels.is_empty(),
        "expected at least one application source path"
    );
    for module in DOMAIN_MODULES {
        let marker = format!("backend/crates/{module}/src/application");
        assert!(
            rels.iter().any(|p| p.starts_with(&marker)),
            "discovery missing application sources for {module}: {rels:?}"
        );
    }
    Ok(())
}

#[test]
fn architecture_application_discovery_is_sorted_and_deterministic() -> Result<()> {
    let repo = find_repo_root()?;
    let first = discover_application_source_rels(&repo)?;
    let second = discover_application_source_rels(&repo)?;
    assert_eq!(first, second, "discovery must be deterministic");
    let mut sorted = first.clone();
    sorted.sort();
    assert_eq!(first, sorted, "discovery must return sorted paths");
    Ok(())
}

#[test]
fn architecture_application_discovery_includes_late_phase_surfaces() -> Result<()> {
    let repo = find_repo_root()?;
    let rels = discover_application_source_rels(&repo)?;
    for surface in late_application_surfaces() {
        assert!(
            rels.iter().any(|p| p == &surface),
            "late application surface missing from discovery: {surface}; have {rels:?}"
        );
    }
    Ok(())
}

#[test]
fn architecture_application_sql_policy_covers_late_phase_surfaces() -> Result<()> {
    let repo = find_repo_root()?;
    let mut violations = Vec::new();
    for surface in late_application_surfaces() {
        let path = repo.join(&surface);
        if !path.is_file() {
            bail!("late application surface is not a file: {surface}");
        }
        violations.extend(scan_application_file(&repo, &path)?);
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("late application SQL policy violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_application_discovery_does_not_miss_or_skip_late_sources() -> Result<()> {
    let repo = find_repo_root()?;
    let discovered = discover_application_source_rels(&repo)?;
    let all = list_crate_src_application_sources(&repo)?;
    let escaped: Vec<_> = all
        .iter()
        .filter(|rel| path_has_excluded_component(rel))
        .cloned()
        .collect();
    if !escaped.is_empty() {
        bail!("application sources in excluded directories escaped discovery: {escaped:?}");
    }
    assert_eq!(
        discovered, all,
        "T040 application discovery missed src/application files or included extras"
    );
    Ok(())
}

#[test]
fn architecture_application_discovery_rejects_off_wire_application_trees() -> Result<()> {
    let repo = find_repo_root()?;
    let crates_root = repo.join("backend/crates");
    let mut found = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&crates_root)
        .with_context(|| format!("read {}", crates_root.display()))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        find_named_application_directories(&path.join("src"), &mut found)?;
    }
    let mut unexpected = Vec::new();
    for dir in found {
        let rel = repo_relative(&repo, &dir)?;
        let contract = rel.ends_with("/src/application")
            && rel.starts_with("backend/crates/")
            && rel.matches('/').count() == 4;
        if !contract {
            unexpected.push(rel);
        }
    }
    if !unexpected.is_empty() {
        bail!(
            "application directories outside backend/crates/<crate>/src/application escaped discovery: {unexpected:?}"
        );
    }
    Ok(())
}

#[test]
fn architecture_application_policy_evaluates_unknown_crate_application_path() {
    let source = "use super::super::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "backend/crates/example_module/src/application/use_case.rs",
        source,
        "example_module",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "unknown crate application path must still receive policy evaluation, got {violations:?}"
    );
}

#[test]
fn architecture_owning_module_extracts_known_and_unknown_crates() {
    assert_eq!(
        owning_module_from_path("backend/crates/identity_access/src/application/mod.rs"),
        Some("identity_access".into())
    );
    assert_eq!(
        owning_module_from_path("backend/crates/account_policy/src/domain/mod.rs"),
        Some("account_policy".into())
    );
    assert_eq!(
        owning_module_from_path("backend/crates/example_module/src/application/use_case.rs"),
        Some("example_module".into())
    );
    assert_eq!(
        crate_name_from_repo_path("backend/crates/example_module/src/application/use_case.rs"),
        Some("example_module".into())
    );
    assert_eq!(
        owning_module_from_path("backend/crates/api_runtime/src/composition/mod.rs"),
        Some("api_runtime".into())
    );
}

#[test]
fn architecture_schema_ownership_policy_map_is_deterministic() {
    let owners = schema_owners();
    assert_eq!(owners.len(), 6);
    assert_eq!(owners[0], ("identity_access", "identity_access"));
    assert_eq!(owners[1], ("language_profile", "language_profile"));
    assert_eq!(owners[2], ("onboarding", "onboarding"));
    assert_eq!(owners[3], ("account_policy", "account_policy"));
    assert_eq!(owners[4], ("knowledge", "knowledge"));
    assert_eq!(owners[5], ("learning", "learning"));
}

#[test]
fn architecture_learning_sources_do_not_name_knowledge_schema_or_tables() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, "backend/crates/learning/src")?;
    if files.is_empty() {
        bail!("learning crate sources missing from discovery");
    }
    let mut violations = Vec::new();
    for path in files {
        violations.extend(scan_foreign_sql_name_file(
            &repo,
            &path,
            "learning",
            knowledge_sql_names(),
        )?);
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("learning names the knowledge schema or its tables:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_schema_policy_rejects_learning_naming_knowledge_schema() {
    let source = r#"
        const Q: &str = "SELECT gloss FROM knowledge.senses WHERE sense_id = $1";
    "#;
    let violations = evaluate_schema_ownership_source(
        "backend/crates/learning/src/infrastructure/synthetic.rs",
        source,
        "learning",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected knowledge schema rejection from learning, got {violations:?}"
    );
}

fn learning_foreign_sql_names(source: &str) -> Vec<String> {
    evaluate_foreign_sql_name_source(
        "backend/crates/learning/src/infrastructure/synthetic.rs",
        source,
        "learning",
        knowledge_sql_names(),
    )
    .into_iter()
    .filter(|v| v.rule == "schema_ownership_forbids_foreign_sql_name")
    .map(|v| v.token)
    .collect()
}

#[test]
fn architecture_schema_policy_rejects_learning_naming_knowledge_table() {
    let source = r##"
        const Q: &str = r#"
            SELECT gloss
            FROM senses
            WHERE sense_id = $1
        "#;
    "##;
    assert_eq!(learning_foreign_sql_names(source), ["senses"]);
}

#[test]
fn architecture_schema_policy_rejects_learning_selecting_knowledge_schema() {
    let cases = [
        r#"const Q: &str = "SET search_path TO knowledge, pg_catalog";"#,
        r#"const Q: &str = "SET LOCAL search_path = 'knowledge'";"#,
        r#"const Q: &str = "SELECT set_config('search_path', 'knowledge', true)";"#,
        r#"const Q: &str = "SELECT gloss FROM \"knowledge\".senses";"#,
    ];
    for source in cases {
        assert!(
            learning_foreign_sql_names(source).contains(&"knowledge".to_owned()),
            "expected knowledge schema rejection for {source}"
        );
    }
}

#[test]
fn architecture_schema_policy_rejects_learning_statements_on_knowledge_tables() {
    let cases = [
        (r#"const Q: &str = "TRUNCATE TABLE senses";"#, "senses"),
        (
            r#"const Q: &str = "LOCK TABLE Concepts IN SHARE MODE";"#,
            "concepts",
        ),
        (
            r#"const Q: &str = concat!("COPY lookup_records ", "TO STDOUT");"#,
            "lookup_records",
        ),
        (
            r#"const Q: &str = "WITH s AS (TABLE sense_references) SELECT 1";"#,
            "sense_references",
        ),
    ];
    for (source, table) in cases {
        assert!(
            learning_foreign_sql_names(source).contains(&table.to_owned()),
            "expected {table} rejection for {source}"
        );
    }
}

#[test]
fn architecture_schema_policy_accepts_learning_owned_tables_with_opaque_ids() {
    let source = r#"
        const Q: &str = concat!(
            "SELECT unit_id, concept_id FROM learning.learning_units ",
            "JOIN learning.unit_selections USING (unit_id) WHERE sense_id = $1"
        );
        const SEARCH_PATH: &str = "SET search_path TO learning, pg_catalog";
        const ROLE: &str = "lewo_learning";
    "#;
    let path = "backend/crates/learning/src/infrastructure/synthetic.rs";
    let names = learning_foreign_sql_names(source);
    let schemas = evaluate_schema_ownership_source(path, source, "learning");
    assert!(
        names.is_empty() && schemas.is_empty(),
        "learning-owned SQL with opaque ids rejected: {names:?} {schemas:?}"
    );
}

#[test]
fn architecture_schema_policy_ignores_knowledge_named_rust_identifiers_in_learning() {
    let source = r#"
        // knowledge.senses is read through the knowledge port, never by SQL.
        fn select(knowledge: &dyn KnowledgePort, senses: &[SenseId]) -> Check {
            knowledge.resolve_selection(senses)
        }
    "#;
    assert!(learning_foreign_sql_names(source).is_empty());
}

#[test]
fn architecture_schema_policy_ignores_schema_named_rust_identifiers() {
    let source = r#"
        fn option(learning: &LanguageOption, knowledge: &Port) -> Id {
            knowledge.check(learning.language_option_id())
        }
    "#;
    let violations = evaluate_schema_ownership_source(
        "backend/crates/language_profile/src/domain/synthetic.rs",
        source,
        "language_profile",
    );
    assert!(
        violations.is_empty(),
        "Rust identifiers sharing a schema name must not count as SQL: {violations:?}"
    );
}

#[test]
fn architecture_module_sources_respect_schema_ownership() -> Result<()> {
    let repo = find_repo_root()?;
    let mut violations = Vec::new();
    for module in DOMAIN_MODULES {
        let rel = format!("backend/crates/{module}/src");
        let files = collect_rust_sources(&repo, &rel)?;
        for path in files {
            violations.extend(scan_schema_ownership_file(&repo, &path)?);
        }
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("schema ownership violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_composition_forbids_module_infrastructure_imports() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, "backend/crates/api_runtime/src/composition")?;
    let mut violations = Vec::new();
    for path in files {
        violations.extend(scan_composition_file(&repo, &path)?);
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("composition infrastructure import violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_application_policy_rejects_sqlx_in_application_file() {
    let source = "use sqlx::PgPool;\n";
    let violations =
        evaluate_application_sql_source("synthetic/application/sqlx.rs", source, "identity_access");
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sqlx"),
        "expected sqlx rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_detects_sqlx_after_lifetime() {
    let source = r#"
        fn sample<'a>() {
            sqlx::query!("SELECT 1");
        }
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/lifetime_sqlx.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sqlx"
                || v.rule == "application_forbids_sqlx_query_macro"),
        "sqlx after lifetime must remain visible, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_pg_pool_in_port() {
    let source = r#"
        pub trait Save {
            fn pool(&self) -> &PgPool;
        }
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/pg_pool.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_pg_pool"),
        "expected PgPool rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_domain_oriented_repository_trait() {
    let source = r#"
        use shared_kernel::ProductUserId;

        pub struct ProfileSnapshot {
            pub owner: ProductUserId,
        }

        pub trait LoadProfile {
            fn load(&self, owner: ProductUserId) -> Result<ProfileSnapshot, LoadError>;
        }

        pub trait LoadProfileAsync {
            fn load(
                &self,
                owner: ProductUserId,
            ) -> impl core::future::Future<Output = Result<ProfileSnapshot, LoadError>> + Send;
        }

        pub enum LoadError {
            Missing,
        }
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/clean_port.rs",
        source,
        "onboarding",
    );
    assert!(
        violations.is_empty(),
        "domain-oriented port rejected: {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_normal_string_sql() {
    let source = r#"const Q: &str = "SELECT * FROM language_sets";"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/normal_sql.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected normal-string SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_raw_string_sql() {
    let source = r##"
        const Q: &str = r#"
            UPDATE language_sets
            SET version = version + 1
        "#;
    "##;
    let violations = evaluate_application_sql_source(
        "synthetic/application/raw_sql.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected raw-string SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_include_str_sql() {
    let source = r#"const Q: &str = include_str!("query.sql");"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/include_sql.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_include_str_sql"),
        "expected include_str SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_diagnostic_sql_word() {
    let source = r#"const MESSAGE: &str = "SQL storage is temporarily unavailable";"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/diagnostic.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "diagnostic SQL word must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_grouped_foreign_infrastructure_import() {
    let source = "use identity_access::{infrastructure::PgAdapter};\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/grouped_infra.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected grouped foreign infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_aliased_foreign_infrastructure_import() {
    let source = r#"
        use identity_access as ia;
        use ia::infrastructure::PgAdapter;
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/aliased_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected aliased foreign infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_own_module_infrastructure_import() {
    let source = "use identity_access::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/own_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected own-module infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_crate_infrastructure_import() {
    let source = "use crate::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/crate_infra.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected crate::infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_self_infrastructure_import() {
    let source = "use self::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/self_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected self::infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_super_infrastructure_import() {
    let source = "use super::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/super_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected super::infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_repeated_super_infrastructure_import() {
    let source = "use super::super::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/repeated_super_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected super::super::infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_self_super_infrastructure_import() {
    let source = "use self::super::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/self_super_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected self::super::infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_triple_super_infrastructure_import() {
    let source = "use super::super::super::infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/triple_super_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected triple-super infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_grouped_repeated_super_infrastructure_import() {
    let source = "use super::super::{infrastructure::PgAdapter};\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/grouped_repeated_super_infra.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected grouped repeated-super infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_repeated_super_domain_and_ports_paths() {
    let source = r#"
        use super::ports;
        use super::super::domain;
        use crate::application::ports;
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/repeated_super_domain_ports.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "repeated-super domain/ports paths must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_local_grouped_infrastructure_import() {
    let source = "use crate::{infrastructure::PgAdapter};\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/local_grouped.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected local grouped infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_self_grouped_infrastructure_alias_import() {
    let source = "use self::{infrastructure as adapters};\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/self_grouped_as.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected self grouped infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_spaced_direct_infrastructure_path() {
    let source = "use identity_access :: infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/spaced_infra.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected spaced infrastructure path rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_multiline_direct_infrastructure_path() {
    let source = "use crate::\n    infrastructure::PgAdapter;\n";
    let violations = evaluate_application_sql_source(
        "synthetic/application/multiline_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected multiline crate infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_spaced_aliased_infrastructure_path() {
    let source = r#"
        use identity_access as ia;
        use ia :: infrastructure::PgAdapter;
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/spaced_aliased_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_infrastructure_dependency"),
        "expected spaced aliased infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_aliased_application_import() {
    let source = r#"
        use identity_access as ia;
        use ia::application;
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/aliased_app.rs",
        source,
        "onboarding",
    );
    assert!(
        violations.is_empty(),
        "aliased application import must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_application_owned_ports() {
    let source = r#"
        use crate::application::ports;
        use shared_kernel::ProductUserId;

        pub trait Load {
            fn load(&self, id: ProductUserId) -> Result<(), ()>;
        }
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/owned_ports.rs",
        source,
        "language_profile",
    );
    assert!(
        violations.is_empty(),
        "application-owned ports must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_escaped_newline_sql() {
    let source = r#"const Q: &str = "SELECT *\nFROM language_sets";"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/escaped_newline_sql.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected escaped-newline SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_escaped_tab_sql() {
    let source = r#"const Q: &str = "UPDATE language_sets\tSET version = 2";"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/escaped_tab_sql.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected escaped-tab SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_byte_string_hex_space_sql() {
    let source = r#"const Q: &[u8] = b"DELETE\x20FROM language_sets";"#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/byte_hex_sql.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected byte-string hex-space SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_rejects_concat_sql() {
    let source = r#"
        const Q: &str = concat!(
            "SELECT * ",
            "FROM language_sets"
        );
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/concat_sql.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "application_forbids_sql_literal"),
        "expected concat SQL rejection, got {violations:?}"
    );
}

#[test]
fn architecture_application_policy_accepts_non_sql_concat() {
    let source = r#"
        const MESSAGE: &str = concat!(
            "SQL storage is temporarily unavailable; ",
            "retry later"
        );
    "#;
    let violations = evaluate_application_sql_source(
        "synthetic/application/concat_message.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "non-SQL concat must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_foreign_schema_qualified_sql() {
    let source = r#"
        fn evil() {
            let sql = "select * from language_profile.language_sets";
            let _ = sql;
        }
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/foreign_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected foreign schema rejection, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_foreign_schema_inside_raw_string_with_https() {
    let source = r##"
        fn evil() {
            let sql = r#"
                SELECT 'https://example.invalid';
                SELECT * FROM language_profile.language_sets;
            "#;
            let _ = sql;
        }
    "##;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/raw_https_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "raw string with https:// must still expose foreign schema, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_accepts_owning_schema_and_unqualified_table() {
    let source = r#"
        fn ok() {
            let owned = "select * from identity_access.product_users";
            let unqualified = "select * from product_users";
            let _ = (owned, unqualified);
        }
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/owned_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "owning/unqualified references rejected: {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_uppercase_foreign_schema() {
    let source = r#"
        fn evil() {
            let sql = "select * from LANGUAGE_PROFILE.language_sets";
            let _ = sql;
        }
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/upper_foreign_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected uppercase foreign schema rejection, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_escaped_dot_foreign_schema() {
    let source = r#"
        const Q: &str =
            "SELECT * FROM LANGUAGE_PROFILE\x2elanguage_sets";
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/escaped_dot_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected escaped-dot foreign schema rejection, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_unicode_escaped_dot_foreign_schema() {
    let source = r#"
        const Q: &str =
            "SELECT * FROM language_profile\u{2e}language_sets";
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/unicode_escaped_dot_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected unicode-escaped-dot foreign schema rejection, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_rejects_concat_foreign_schema() {
    let source = r#"
        const Q: &str = concat!(
            "SELECT * FROM ",
            "language_profile",
            ".",
            "language_sets"
        );
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/concat_foreign_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "schema_ownership_forbids_foreign_schema"),
        "expected schema-qualified concat rejection, got {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_accepts_non_schema_concat() {
    let source = r#"
        const MESSAGE: &str = concat!(
            "language profile ",
            "is temporarily unavailable"
        );
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/concat_message.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "non-schema concat must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_schema_policy_accepts_uppercase_owning_schema() {
    let source = r#"
        fn ok() {
            let sql = "select * from IDENTITY_ACCESS.product_users";
            let _ = sql;
        }
    "#;
    let violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/upper_owned_schema.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "uppercase owning schema must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_module_infrastructure_import() {
    let source = "use identity_access::infrastructure::PgAdapter;\n";
    let violations = evaluate_composition_source("synthetic/composition/bad.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected composition rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_spaced_direct_infrastructure_path() {
    let source = "use identity_access :: infrastructure::PgAdapter;\n";
    let violations = evaluate_composition_source("synthetic/composition/spaced.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected spaced composition path rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_multiline_direct_infrastructure_path() {
    let source = "use identity_access::\n    infrastructure::PgAdapter;\n";
    let violations = evaluate_composition_source("synthetic/composition/multiline.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected multiline composition path rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_spaced_aliased_infrastructure_path() {
    let source = r#"
        use identity_access as ia;
        use ia :: infrastructure::PgAdapter;
    "#;
    let violations = evaluate_composition_source("synthetic/composition/spaced_alias.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected spaced aliased composition rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_grouped_infrastructure_import() {
    let source = "use identity_access::{infrastructure::PgAdapter};\n";
    let violations = evaluate_composition_source("synthetic/composition/grouped.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected grouped composition rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_multiline_grouped_infrastructure_import() {
    let source = r#"
        use identity_access::{
            application,
            infrastructure::PgAdapter,
        };
    "#;
    let violations =
        evaluate_composition_source("synthetic/composition/grouped_multiline.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected multiline grouped composition rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_rejects_aliased_infrastructure_import() {
    let source = r#"
        use identity_access as ia;
        use ia::infrastructure::PgAdapter;
    "#;
    let violations = evaluate_composition_source("synthetic/composition/aliased.rs", source);
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "composition_forbids_module_infrastructure_import"),
        "expected aliased composition rejection, got {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_accepts_public_application_api() {
    let source = r#"
        use identity_access::application;
        use language_profile::interface;
        use onboarding::application;

        pub fn wire() {
            let _ = (application::ports, interface, onboarding::application);
        }
    "#;
    let violations = evaluate_composition_source("synthetic/composition/good.rs", source);
    assert!(
        violations.is_empty(),
        "approved public API import rejected: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_accepts_grouped_application_only_import() {
    let source = "use identity_access::{application};\n";
    let violations =
        evaluate_composition_source("synthetic/composition/grouped_application.rs", source);
    assert!(
        violations.is_empty(),
        "grouped application-only import must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_composition_policy_accepts_aliased_application_import() {
    let source = r#"
        use identity_access as ia;
        use ia::application;
    "#;
    let violations =
        evaluate_composition_source("synthetic/composition/aliased_application.rs", source);
    assert!(
        violations.is_empty(),
        "aliased application import must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_sql_and_composition_policies_ignore_comment_mentions() {
    let app = r#"
        // sqlx PgPool tokio_postgres migrate! SELECT FROM are mentioned only here.
        pub trait Port {
            fn run(&self);
        }
    "#;
    let app_violations =
        evaluate_application_sql_source("synthetic/application/comments.rs", app, "onboarding");
    assert!(
        app_violations.is_empty(),
        "application comment false positive: {app_violations:?}"
    );

    let schema = r#"
        // language_profile.events must not be flagged from comments.
        fn ok() {}
    "#;
    let schema_violations = evaluate_schema_ownership_source(
        "synthetic/infrastructure/comments.rs",
        schema,
        "identity_access",
    );
    assert!(
        schema_violations.is_empty(),
        "schema comment false positive: {schema_violations:?}"
    );

    let composition = r#"
        // Do not import identity_access::infrastructure from composition.
        use identity_access::application;
        pub fn wire() { let _ = application::ports; }
    "#;
    let composition_violations =
        evaluate_composition_source("synthetic/composition/comments.rs", composition);
    assert!(
        composition_violations.is_empty(),
        "composition comment false positive: {composition_violations:?}"
    );
}

#[test]
fn architecture_owning_module_path_helper_recognizes_crates() {
    assert_eq!(
        owning_module_from_path("backend/crates/identity_access/src/application/mod.rs"),
        Some("identity_access".into())
    );
    assert_eq!(
        owning_module_from_path("backend/crates/account_policy/src/domain/mod.rs"),
        Some("account_policy".into())
    );
    assert_eq!(
        owning_module_from_path("backend/crates/api_runtime/src/composition/mod.rs"),
        Some("api_runtime".into())
    );
}
