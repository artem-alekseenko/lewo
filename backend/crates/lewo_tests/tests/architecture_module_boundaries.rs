//! Module-boundary architecture suite (T039).
//!
//! Applies the shared test-only policy engine in `test_support::architecture` to the
//! real repository and synthetic scanner edge cases. Rejects forbidden framework coupling
//! in domain sources and asserts layer namespaces.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use test_support::architecture::{
    blank_comments_and_literals, collect_rust_sources, evaluate_domain_source, find_repo_root,
    has_pub_mod_declaration, repo_relative, scan_domain_file,
};

const DOMAIN_MODULES: &[&str] = &[
    "identity_access",
    "language_profile",
    "onboarding",
    "account_policy",
    "knowledge",
    "learning",
];

#[test]
fn architecture_domain_repository_is_framework_free() -> Result<()> {
    let repo = find_repo_root()?;
    let mut violations = Vec::new();
    for module in DOMAIN_MODULES {
        let rel = format!("backend/crates/{module}/src/domain");
        let files = collect_rust_sources(&repo, &rel)?;
        for path in files {
            violations.extend(scan_domain_file(&repo, &path)?);
        }
    }
    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(|v| v.format_report())
            .collect::<Vec<_>>()
            .join("\n");
        bail!("domain framework policy violations:\n{report}");
    }
    Ok(())
}

#[test]
fn architecture_module_namespaces_exist_for_each_domain_crate() -> Result<()> {
    let repo = find_repo_root()?;
    for module in DOMAIN_MODULES {
        for layer in ["domain", "application", "infrastructure", "interface"] {
            let path = repo.join(format!("backend/crates/{module}/src/{layer}/mod.rs"));
            if !path.is_file() {
                bail!("missing namespace file {}", path.display());
            }
        }
        let lib = repo.join(format!("backend/crates/{module}/src/lib.rs"));
        let text = fs::read_to_string(&lib).with_context(|| format!("read {}", lib.display()))?;
        for layer in ["domain", "application", "infrastructure", "interface"] {
            if !has_pub_mod_declaration(&text, layer) {
                bail!(
                    "{} must expose executable `pub mod {layer};`",
                    repo_relative(&repo, &lib)?
                );
            }
        }
        // Crate roots must not inline framework-bearing domain implementations.
        let code = blank_comments_and_literals(&text);
        let lowered = code.to_ascii_lowercase();
        for forbidden in ["sqlx", "axum", "opentelemetry", "firebase", "serde"] {
            if lowered.contains(forbidden) {
                bail!(
                    "{} must not embed framework-bearing domain code mentioning `{forbidden}`",
                    repo_relative(&repo, &lib)?
                );
            }
        }
    }
    Ok(())
}

#[test]
fn architecture_api_runtime_namespaces_exist() -> Result<()> {
    let repo = find_repo_root()?;
    for layer in ["composition", "config", "http", "workers", "observability"] {
        let path = repo.join(format!("backend/crates/api_runtime/src/{layer}/mod.rs"));
        if !path.is_file() {
            bail!("missing api_runtime namespace {}", path.display());
        }
    }
    let lib = repo.join("backend/crates/api_runtime/src/lib.rs");
    let text = fs::read_to_string(&lib)?;
    for layer in ["composition", "config", "http", "workers", "observability"] {
        if !has_pub_mod_declaration(&text, layer) {
            bail!("api_runtime lib.rs must expose executable pub mod {layer};");
        }
    }
    Ok(())
}

#[test]
fn architecture_namespace_declaration_ignores_commented_pub_mod() {
    let source = "// pub mod domain;\nfn main() {}\n";
    assert!(
        !has_pub_mod_declaration(source, "domain"),
        "commented pub mod must not count as a real declaration"
    );
}

#[test]
fn architecture_domain_policy_accepts_std_and_shared_kernel() {
    let source = r#"
        use std::fmt;
        use shared_kernel::{ProductUserId, ServerInstant};

        pub struct AccountRef {
            pub id: ProductUserId,
            pub seen_at: ServerInstant,
        }

        impl fmt::Debug for AccountRef {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct("AccountRef").finish()
            }
        }
    "#;
    let violations = evaluate_domain_source("synthetic/domain/clean.rs", source, "identity_access");
    assert!(
        violations.is_empty(),
        "clean domain source rejected: {:?}",
        violations
    );
}

#[test]
fn architecture_domain_policy_rejects_axum_import() {
    let source = "use axum::Router;\n";
    let violations = evaluate_domain_source("synthetic/domain/axum.rs", source, "identity_access");
    assert!(
        violations.iter().any(|v| v.rule == "domain_forbids_axum"),
        "expected axum rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_sqlx_usage() {
    let source = "fn load() { let _ = sqlx::query(\"select 1\"); }\n";
    let violations = evaluate_domain_source("synthetic/domain/sqlx.rs", source, "language_profile");
    assert!(
        violations.iter().any(|v| v.rule == "domain_forbids_sqlx"),
        "expected sqlx rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_detects_sqlx_after_lifetime() {
    let source = r#"
        fn sample<'a>() {
            sqlx::query!("SELECT 1");
        }
    "#;
    let violations = evaluate_domain_source(
        "synthetic/domain/lifetime_sqlx.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.iter().any(|v| v.rule == "domain_forbids_sqlx"),
        "sqlx after lifetime must remain visible, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_detects_sqlx_after_formatter_lifetime_and_loop_label() {
    let source = r#"
        fn show(f: &mut core::fmt::Formatter<'_>) {
            'outer: loop {
                let _ = sqlx::query!("SELECT 1");
                break 'outer;
            }
        }
    "#;
    let violations =
        evaluate_domain_source("synthetic/domain/label_sqlx.rs", source, "language_profile");
    assert!(
        violations.iter().any(|v| v.rule == "domain_forbids_sqlx"),
        "sqlx after Formatter<'_> / loop label must remain visible, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_ignores_nested_block_comment_but_scans_following_code() {
    let source = r#"
        /* outer /* inner sqlx axum opentelemetry */ outer */
        use sqlx::PgPool;
    "#;
    let violations =
        evaluate_domain_source("synthetic/domain/nested_comment.rs", source, "onboarding");
    assert!(
        violations.iter().any(|v| v.rule == "domain_forbids_sqlx"),
        "code after nested block comment must be inspected, got {violations:?}"
    );

    let comments_only = r#"
        /* outer /* inner sqlx axum opentelemetry */ still commented */
        use shared_kernel::ProductUserId;
        pub struct X(pub ProductUserId);
    "#;
    let clean = evaluate_domain_source(
        "synthetic/domain/nested_comment_clean.rs",
        comments_only,
        "onboarding",
    );
    assert!(
        clean.is_empty(),
        "forbidden words only inside nested comments must be ignored: {clean:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_serde_wire_derives() {
    let source = r#"
        use serde::{Serialize, Deserialize};
        #[derive(Serialize, Deserialize)]
        struct WireProfile { name: String }
    "#;
    let violations = evaluate_domain_source("synthetic/domain/serde.rs", source, "onboarding");
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_serde_wire_models"),
        "expected serde rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_firebase_coupling() {
    let source = "use firebase_admin::auth::Token;\n";
    let violations =
        evaluate_domain_source("synthetic/domain/firebase.rs", source, "identity_access");
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_firebase"),
        "expected firebase rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_opentelemetry_coupling() {
    let source = "use opentelemetry::trace::Tracer;\n";
    let violations = evaluate_domain_source("synthetic/domain/otel.rs", source, "language_profile");
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_opentelemetry"),
        "expected opentelemetry rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_other_module_infrastructure_import() {
    let source = "use language_profile::infrastructure::Store;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/foreign_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected foreign infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_grouped_foreign_infrastructure_import() {
    let source = "use language_profile::{infrastructure::Store};\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/grouped_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected grouped foreign infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_aliased_infrastructure_import() {
    let source = r#"
        use language_profile as lp;
        use lp::infrastructure::Store;
    "#;
    let violations = evaluate_domain_source(
        "synthetic/domain/aliased_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected aliased infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_spaced_direct_infrastructure_path() {
    let source = "use language_profile :: infrastructure::Store;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/spaced_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected spaced path rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_multiline_direct_infrastructure_path() {
    let source = "use language_profile::\n    infrastructure::Store;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/multiline_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected multiline path rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_local_grouped_infrastructure_import() {
    let source = "use crate::{infrastructure::PgAdapter};\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/local_grouped_infra.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected local grouped infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_local_grouped_interface_import() {
    let source = "use super::{interface::WireModel};\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/local_grouped_interface.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected local grouped interface rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_repeated_super_infrastructure_import() {
    let source = "use super::super::infrastructure::PgAdapter;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/repeated_super_infra.rs",
        source,
        "identity_access",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected domain repeated-super infrastructure rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_repeated_super_interface_import() {
    let source = "use super::super::interface::WireModel;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/repeated_super_interface.rs",
        source,
        "onboarding",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected domain repeated-super interface rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_rejects_grouped_repeated_super_interface_import() {
    let source = "use super::{super::interface::WireModel};\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/grouped_repeated_super_interface.rs",
        source,
        "language_profile",
    );
    assert!(
        violations
            .iter()
            .any(|v| v.rule == "domain_forbids_module_adapter_import"),
        "expected grouped repeated-super interface rejection, got {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_accepts_repeated_super_domain_path() {
    let source = "use super::super::domain::Entity;\n";
    let violations = evaluate_domain_source(
        "synthetic/domain/repeated_super_domain.rs",
        source,
        "identity_access",
    );
    assert!(
        violations.is_empty(),
        "repeated-super domain path must be accepted: {violations:?}"
    );
}

#[test]
fn architecture_domain_policy_ignores_forbidden_terms_in_comments() {
    let source = r#"
        // This comment mentions sqlx, axum, and opentelemetry on purpose.
        /* block: firebase Serialize Deserialize */
        use std::fmt::Debug;
        use shared_kernel::ProductUserId;

        pub struct Marker(pub ProductUserId);
        impl Debug for Marker {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "Marker")
            }
        }
    "#;
    let violations =
        evaluate_domain_source("synthetic/domain/comments_only.rs", source, "onboarding");
    assert!(
        violations.is_empty(),
        "comment-only forbidden terms must not fail: {:?}",
        violations
    );
}

#[test]
fn architecture_domain_scan_paths_are_sorted() -> Result<()> {
    let repo = find_repo_root()?;
    let files = collect_rust_sources(&repo, "backend/crates/identity_access/src/domain")?;
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted);
    for path in &files {
        assert!(Path::new(path).starts_with(&repo));
    }
    Ok(())
}

/// Modules on the vocabulary lookup path with every normal dependency they may declare.
/// No entry opens a network connection except `sqlx`, which reaches the LEWO database.
/// Review FR-018 (feature 018) before extending a list.
const LOOKUP_MODULE_DEPENDENCIES: &[(&str, &[&str])] = &[
    (
        "knowledge",
        &[
            "async-trait",
            "flate2",
            "serde",
            "serde_json",
            "sha2",
            "shared_kernel",
            "sqlx",
            "tokio",
            "unicode-normalization",
        ],
    ),
    (
        "learning",
        &[
            "async-trait",
            "hex",
            "serde_json",
            "sha2",
            "shared_kernel",
            "sqlx",
        ],
    ),
];

/// `api_runtime` sources that serve a lookup. The crate itself has an HTTP client for
/// Firebase signing keys, so these files are checked by name.
const LOOKUP_RUNTIME_SOURCES: &[&str] = &[
    "backend/crates/api_runtime/src/composition/vocabulary.rs",
    "backend/crates/api_runtime/src/http/routes/vocabulary.rs",
];

const NETWORK_IDENTIFIERS: &[&str] = &[
    "TcpSocket",
    "TcpStream",
    "ToSocketAddrs",
    "UdpSocket",
    "curl",
    "hyper",
    "hyper_util",
    "isahc",
    "lookup_host",
    "net",
    "reqwest",
    "tonic",
    "ureq",
];

/// Entries of `[dependencies]`. Any other table that adds normal or build dependencies is
/// an error, so a client cannot enter through a target-specific table.
fn normal_dependencies(manifest: &str) -> Result<Vec<(String, String)>> {
    let mut table = "";
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            table = line;
            let adds_dependencies = line.contains("dependencies");
            if adds_dependencies && line != "[dependencies]" && line != "[dev-dependencies]" {
                bail!("unsupported dependency table {line}");
            }
            continue;
        }
        if table != "[dependencies]" {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .with_context(|| format!("dependency must fit on one line: {line}"))?;
        entries.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok(entries)
}

fn network_identifiers(source: &str) -> Vec<&'static str> {
    let code = blank_comments_and_literals(source);
    let used: Vec<&str> = code
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .collect();
    NETWORK_IDENTIFIERS
        .iter()
        .copied()
        .filter(|name| used.contains(name))
        .collect()
}

#[test]
fn architecture_lookup_modules_declare_only_reviewed_dependencies() -> Result<()> {
    let repo = find_repo_root()?;
    for (module, reviewed) in LOOKUP_MODULE_DEPENDENCIES {
        let path = repo.join(format!("backend/crates/{module}/Cargo.toml"));
        let manifest =
            fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let declared = normal_dependencies(&manifest)?;
        let mut names: Vec<&str> = declared.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, *reviewed, "{module} dependencies changed (FR-018)");
        for (name, value) in &declared {
            assert!(
                !value.contains("package"),
                "{module} renames dependency {name} (FR-018)"
            );
            assert!(
                name != "tokio" || value.contains("features = [\"time\"]"),
                "{module} enables tokio features beyond \"time\" (FR-018)"
            );
        }
    }
    Ok(())
}

#[test]
fn architecture_lookup_path_names_no_network_client() -> Result<()> {
    let repo = find_repo_root()?;
    let mut files = Vec::new();
    for (module, _) in LOOKUP_MODULE_DEPENDENCIES {
        files.extend(collect_rust_sources(
            &repo,
            &format!("backend/crates/{module}/src"),
        )?);
    }
    files.extend(LOOKUP_RUNTIME_SOURCES.iter().map(|rel| repo.join(rel)));
    let mut violations = Vec::new();
    for path in files {
        let source =
            fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        for name in network_identifiers(&source) {
            violations.push(format!("{}: {name}", repo_relative(&repo, &path)?));
        }
    }
    assert!(
        violations.is_empty(),
        "lookup path names a network client (FR-018):\n{}",
        violations.join("\n")
    );
    Ok(())
}

#[test]
fn architecture_lookup_network_scan_detects_clients_and_ignores_comments() {
    assert_eq!(
        network_identifiers("use reqwest::Client;\n"),
        vec!["reqwest"]
    );
    assert_eq!(
        network_identifiers("use std::{io, net::TcpStream};\n"),
        vec!["TcpStream", "net"]
    );
    assert!(
        network_identifiers("// reqwest\nlet planet = \"tokio::net\"; let network = 1;\n")
            .is_empty()
    );
}

#[test]
fn architecture_lookup_dependency_scan_rejects_target_specific_tables() {
    let manifest =
        "[dependencies]\nserde = \"1\"\n[target.'cfg(unix)'.dependencies]\nureq = \"3\"\n";
    assert!(normal_dependencies(manifest).is_err());
}
