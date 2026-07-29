//! Contract fixture validation against generated TypeSpec JSON Schema (T033).
//!
//! Uses pinned `jsonschema` 0.48.1 with the normative local schema-store publication
//! policy from `artifacts/rollout/schema-validator-gate.md` (Consumer conformance).
//! This Rust implementation is one of three independent conforming consumers; alignment
//! is enforced by probe and web schema-registration tests, not a shared library.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use jsonschema::{Draft, Registry, Retrieve, Uri, Validator};
use serde::Deserialize;
use serde_json::Value;
use test_support::{FixtureError, FixtureLoader, contract_fixtures_root};

const FIXTURES_V1: &str = "v1";
const MANIFEST: &str = "manifest.json";

#[derive(Debug, Deserialize)]
struct FixtureManifest {
    version: u32,
    fixtures: Vec<FixtureEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct FixtureEntry {
    path: String,
    #[serde(rename = "rootSchema")]
    root_schema: String,
    expected: ExpectedOutcome,
    #[serde(rename = "rejectionLayer")]
    rejection_layer: Option<RejectionLayer>,
    #[serde(rename = "errorOrInvariantId")]
    error_or_invariant_id: Option<String>,
    #[allow(dead_code)]
    rationale: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExpectedOutcome {
    Valid,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RejectionLayer {
    Schema,
    Application,
}

#[test]
fn contract_typespec_fixture_manifest_integrity() -> Result<()> {
    let loader = FixtureLoader::from_repo_root()?;
    let manifest = load_manifest(&loader)?;
    assert_eq!(manifest.version, 1, "unexpected manifest version");

    let store = load_schema_store(&loader)?;
    let disk = eligible_fixture_paths(&loader)?;
    let manifest_paths: HashSet<_> = manifest.fixtures.iter().map(|f| f.path.as_str()).collect();

    for path in &disk {
        if !manifest_paths.contains(path.as_str()) {
            bail!("eligible fixture `{path}` missing from {MANIFEST}");
        }
    }
    for entry in &manifest.fixtures {
        if !disk.contains(&entry.path) {
            bail!(
                "manifest entry `{}` has no fixture file on disk",
                entry.path
            );
        }
    }

    for entry in &manifest.fixtures {
        validate_fixture_entry(&loader, &store, entry)
            .with_context(|| format!("fixture `{}` ({})", entry.path, entry.root_schema))?;
    }

    Ok(())
}

#[test]
fn contract_typespec_account_access_error_fixtures() -> Result<()> {
    run_manifest_subset(|entry| entry.path.starts_with("errors/account-access-unavailable"))
}

#[test]
fn contract_typespec_profile_mutation_outcome_fixtures() -> Result<()> {
    run_manifest_subset(|entry| {
        entry.path.starts_with("mutations/")
            || entry.path == "profile/language-profile-view-valid.json"
    })
}

#[test]
fn contract_typespec_onboarding_event_and_ingestion_fixtures() -> Result<()> {
    run_manifest_subset(|entry| {
        entry.path.starts_with("events/") || entry.path.starts_with("ingestion/")
    })
}

#[test]
fn contract_typespec_capability_fixtures_for_screen_documents() -> Result<()> {
    run_manifest_subset(|entry| {
        entry.path.starts_with("screen-document/") || entry.path.starts_with("capabilities/")
    })
}

#[test]
fn contract_typespec_schema_negative_fixtures() -> Result<()> {
    run_manifest_subset(|entry| {
        entry.rejection_layer == Some(RejectionLayer::Schema)
            && entry.expected == ExpectedOutcome::Invalid
    })
}

#[test]
fn contract_typespec_application_negative_fixtures_are_schema_valid_and_labeled() -> Result<()> {
    let loader = FixtureLoader::from_repo_root()?;
    let manifest = load_manifest(&loader)?;
    let store = load_schema_store(&loader)?;

    let selected: Vec<_> = manifest
        .fixtures
        .iter()
        .filter(|entry| {
            entry.expected == ExpectedOutcome::Invalid
                && entry.rejection_layer == Some(RejectionLayer::Application)
        })
        .collect();
    if selected.is_empty() {
        bail!("no application-negative fixtures declared in manifest");
    }

    for entry in selected {
        let rel = format!("{FIXTURES_V1}/{}", entry.path);
        let value: Value = loader
            .read_json(contract_fixtures_root(), &rel)
            .map_err(|err: FixtureError| anyhow::Error::from(err))?;

        let schema = store
            .get_exact(&entry.root_schema)
            .with_context(|| format!("root schema `{}` not found", entry.root_schema))?;
        let validator = build_validator(schema, &store)?;
        if let Err(err) = validator.validate(&value) {
            bail!(
                "application-negative fixture `{}` must pass schema `{}` but failed: {err}",
                entry.path,
                entry.root_schema
            );
        }

        if entry.rejection_layer != Some(RejectionLayer::Application) {
            bail!(
                "application-negative fixture `{}` must declare rejectionLayer=application",
                entry.path
            );
        }
        let invariant = entry
            .error_or_invariant_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if invariant.is_none() {
            bail!(
                "application-negative fixture `{}` must declare a non-empty errorOrInvariantId",
                entry.path
            );
        }
        if entry.rationale.trim().is_empty() {
            bail!(
                "application-negative fixture `{}` must declare a non-empty rationale",
                entry.path
            );
        }
    }

    Ok(())
}

#[test]
fn contract_typespec_api_error_fixture_coverage() -> Result<()> {
    // Executable coverage assertion aligned with `v1/errors.tsp` ApiError union (28 codes).
    const EXPECTED_API_ERROR_CODES: &[&str] = &[
        "authentication_required",
        "token_expired",
        "invalid_token",
        "identity_not_mappable",
        "consent_required",
        "account_disabled",
        "account_deleted",
        "account_access_unavailable",
        "resource_not_found",
        "screen_compatibility_unavailable",
        "language_set_version_conflict",
        "operation_identifier_reused",
        "event_identifier_reused",
        "operation_expired",
        "input_limit_exceeded",
        "native_language_required",
        "learning_language_required",
        "native_language_is_target",
        "target_language_required",
        "target_language_limit_exceeded",
        "duplicate_target_language",
        "unsupported_language",
        "writing_system_required",
        "event_payload_invalid",
        "rate_limit_exceeded",
        "authentication_unavailable",
        "identity_unavailable",
        "eligibility_unavailable",
    ];
    const API_ERROR_ROOT_SCHEMA: &str = "v1/api-error.schema.json";
    const MULTI_FIXTURE_CODE: &str = "account_access_unavailable";

    let loader = FixtureLoader::from_repo_root()?;
    let manifest = load_manifest(&loader)?;

    let mut code_to_paths: HashMap<String, Vec<String>> = HashMap::new();

    for entry in &manifest.fixtures {
        if entry.expected != ExpectedOutcome::Valid {
            continue;
        }
        if entry.root_schema != API_ERROR_ROOT_SCHEMA {
            continue;
        }

        let invariant = entry
            .error_or_invariant_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let Some(invariant) = invariant else {
            bail!(
                "ApiError fixture `{}` must declare non-empty errorOrInvariantId",
                entry.path
            );
        };

        let rel = format!("{FIXTURES_V1}/{}", entry.path);
        let value: Value = loader
            .read_json(contract_fixtures_root(), &rel)
            .map_err(|err: FixtureError| anyhow::Error::from(err))?;
        let Some(code) = value.get("code").and_then(Value::as_str) else {
            bail!(
                "ApiError fixture `{}` missing string payload code field",
                entry.path
            );
        };

        if invariant != code {
            bail!(
                "ApiError fixture `{}` errorOrInvariantId `{invariant}` must equal payload code `{code}`",
                entry.path
            );
        }

        code_to_paths
            .entry(code.to_owned())
            .or_default()
            .push(entry.path.clone());
    }

    let observed: HashSet<_> = code_to_paths.keys().cloned().collect();
    let expected: HashSet<_> = EXPECTED_API_ERROR_CODES
        .iter()
        .map(|code| (*code).to_owned())
        .collect();

    let mut missing: Vec<_> = expected.difference(&observed).cloned().collect();
    let mut unexpected: Vec<_> = observed.difference(&expected).cloned().collect();

    if !missing.is_empty() || !unexpected.is_empty() {
        missing.sort();
        unexpected.sort();
        bail!("ApiError fixture coverage mismatch: missing={missing:?}, unexpected={unexpected:?}");
    }

    for (code, paths) in &code_to_paths {
        if code == MULTI_FIXTURE_CODE {
            continue;
        }
        if paths.len() > 1 {
            bail!(
                "ApiError code `{code}` must have exactly one v1/api-error.schema.json fixture; found: {paths:?}"
            );
        }
    }

    Ok(())
}

#[tokio::test]
async fn contract_typespec_runtime_identity_error_envelopes_match_generated_schemas() -> Result<()>
{
    use api_runtime::http::{
        RequestCorrelationId, authorize_active_user_error_response,
        resolve_product_user_error_response,
    };
    use axum::http::StatusCode;
    use axum::response::Response;
    use http_body_util::BodyExt;
    use identity_access::application::AuthorizeActiveUserError;
    use identity_access::application::ports::identity_resolution_unit_of_work::IdentityResolutionApplicationError;
    use identity_access::domain::eligibility::EligibilityDecisionKind;

    let loader = FixtureLoader::from_repo_root()?;
    let store = load_schema_store(&loader)?;
    let correlation = RequestCorrelationId::new("11111111-2222-4333-8444-555555555555".to_owned())
        .expect("valid correlation id");

    async fn body_json(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();
        (status, serde_json::from_slice(&bytes).expect("json body"))
    }

    let cases: Vec<(StatusCode, &'static str, &'static str, Value, Response)> = vec![
        (
            StatusCode::CONFLICT,
            "account_access_unavailable",
            "AccountAccessUnavailableError.json",
            serde_json::json!({
                "code": "account_access_unavailable",
                "messageId": "error.account_access_unavailable",
                "correlationId": "11111111-2222-4333-8444-555555555555",
                "context": { "retryable": false }
            }),
            resolve_product_user_error_response(
                IdentityResolutionApplicationError::MappingConflict,
                &correlation,
            ),
        ),
        (
            StatusCode::FORBIDDEN,
            "account_disabled",
            "AccountDisabledError.json",
            serde_json::json!({
                "code": "account_disabled",
                "messageId": "error.account_disabled",
                "correlationId": "11111111-2222-4333-8444-555555555555"
            }),
            authorize_active_user_error_response(AuthorizeActiveUserError::Disabled, &correlation),
        ),
        (
            StatusCode::FORBIDDEN,
            "account_deleted",
            "AccountDeletedError.json",
            serde_json::json!({
                "code": "account_deleted",
                "messageId": "error.account_deleted",
                "correlationId": "11111111-2222-4333-8444-555555555555"
            }),
            authorize_active_user_error_response(AuthorizeActiveUserError::Deleted, &correlation),
        ),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "identity_unavailable",
            "IdentityUnavailableError.json",
            serde_json::json!({
                "code": "identity_unavailable",
                "messageId": "error.identity_unavailable",
                "correlationId": "11111111-2222-4333-8444-555555555555"
            }),
            resolve_product_user_error_response(
                IdentityResolutionApplicationError::AuditPersistenceUnavailable,
                &correlation,
            ),
        ),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "eligibility_unavailable",
            "EligibilityUnavailableError.json",
            serde_json::json!({
                "code": "eligibility_unavailable",
                "messageId": "error.eligibility_unavailable",
                "correlationId": "11111111-2222-4333-8444-555555555555",
                "decisionKind": "product_access"
            }),
            resolve_product_user_error_response(
                IdentityResolutionApplicationError::EligibilityUnavailable(
                    EligibilityDecisionKind::ProductAccess,
                ),
                &correlation,
            ),
        ),
    ];

    for (expected_status, expected_code, schema_name, expected_body, response) in cases {
        let (status, body) = body_json(response).await;
        assert_eq!(status, expected_status, "status for {expected_code}");
        assert_eq!(body, expected_body, "exact envelope for {expected_code}");

        let schema = store
            .get_exact(schema_name)
            .with_context(|| format!("generated schema `{schema_name}`"))?;
        let validator = build_validator(schema, &store)?;
        validator.validate(&body).map_err(|err| {
            anyhow::anyhow!("{expected_code} failed schema `{schema_name}`: {err}")
        })?;

        let mut unexpected = expected_body.clone();
        unexpected.as_object_mut().expect("object").insert(
            "unexpectedField".to_owned(),
            Value::String("leak".to_owned()),
        );
        assert!(
            validator.validate(&unexpected).is_err(),
            "{expected_code} schema must reject unexpected fields"
        );

        let serialized = body.to_string().to_lowercase();
        for leaked in [
            "sql",
            "issuer",
            "subject",
            "mapping",
            "productuser",
            "internal",
            "postgres",
            "select ",
        ] {
            assert!(
                !serialized.contains(leaked),
                "{expected_code} must not leak internal detail `{leaked}`"
            );
        }
    }

    Ok(())
}

#[test]
fn contract_typespec_identity_unavailable_in_every_protected_503_union() -> Result<()> {
    let loader = FixtureLoader::from_repo_root()?;
    let openapi_path = loader.repo_root().join(
        "specs/001-language-profile-onboarding/contracts/generated/openapi/lewo-onboarding.v1.openapi.yaml",
    );
    let openapi = fs::read_to_string(&openapi_path)
        .with_context(|| format!("read {}", openapi_path.display()))?;

    const PROTECTED_OPERATIONS: &[&str] = &[
        "getLanguageProfile",
        "mutateLanguageProfile",
        "ingestOnboardingEvent",
        "resolveOnboardingScreenDocument",
    ];

    for operation in PROTECTED_OPERATIONS {
        let marker = format!("operationId: {operation}");
        let start = openapi
            .find(&marker)
            .with_context(|| format!("missing operationId `{operation}`"))?;
        let rest = &openapi[start..];
        let end = rest
            .find("\n  /")
            .or_else(|| rest.find("\nsecurity:"))
            .unwrap_or(rest.len());
        let operation_block = &rest[..end];
        assert!(
            operation_block.contains("'503':"),
            "`{operation}` must declare a 503 response"
        );
        assert!(
            operation_block.contains("$ref: '#/components/schemas/UnavailableApiError'"),
            "`{operation}` 503 must use UnavailableApiError"
        );
    }

    assert!(
        openapi.contains(
            "UnavailableApiError:\n      anyOf:\n        - $ref: '#/components/schemas/AuthenticationUnavailableError'\n        - $ref: '#/components/schemas/IdentityUnavailableError'\n        - $ref: '#/components/schemas/EligibilityUnavailableError'"
        ),
        "UnavailableApiError must include IdentityUnavailableError for every protected 503 union"
    );

    Ok(())
}

#[test]
fn contract_typespec_schema_store_rejects_missing_id() {
    let schema = serde_json::json!({
        "type": "object"
    });
    let Err(err) = LocalSchemaStore::from_entries(vec![("MissingId.json".into(), schema)]) else {
        panic!("missing $id must fail");
    };
    let message = format!("{err:#}");
    assert!(
        message.contains("MissingId.json"),
        "error must name the generated schema filename, got: {message}"
    );
    assert!(
        message.contains("$id"),
        "error must mention missing $id, got: {message}"
    );
}

#[test]
fn contract_typespec_schema_store_rejects_duplicate_exact_id() {
    let first = serde_json::json!({
        "$id": "shared.schema.json",
        "type": "object",
        "properties": { "a": { "type": "string" } }
    });
    let second = serde_json::json!({
        "$id": "shared.schema.json",
        "type": "object",
        "properties": { "b": { "type": "number" } }
    });
    let Err(err) = LocalSchemaStore::from_entries(vec![
        ("First.json".into(), first),
        ("Second.json".into(), second),
    ]) else {
        panic!("duplicate exact $id must fail");
    };
    let message = format!("{err:#}");
    assert!(
        message.contains("shared.schema.json"),
        "error must name the colliding identity, got: {message}"
    );
}

#[test]
fn contract_typespec_schema_store_rejects_duplicate_identical_exact_id() {
    let first = serde_json::json!({
        "$id": "shared.schema.json",
        "type": "object",
        "properties": { "ok": { "type": "boolean" } },
        "required": ["ok"]
    });
    let second = first.clone();
    assert_eq!(
        first, second,
        "regression fixture must use identical schema documents"
    );
    let Err(err) = LocalSchemaStore::from_entries(vec![
        ("OwnerA.json".into(), first),
        ("OwnerB.json".into(), second),
    ]) else {
        panic!("duplicate identical exact $id must fail by ownership, not document equality");
    };
    let message = format!("{err:#}");
    assert!(
        message.contains("shared.schema.json"),
        "error must name the colliding identity, got: {message}"
    );
    assert!(
        message.contains("OwnerA.json") && message.contains("OwnerB.json"),
        "error must name both owners, got: {message}"
    );
    assert!(
        !message.contains("conflicting document"),
        "rejection must be ownership-based, got: {message}"
    );
}

#[test]
fn contract_typespec_schema_store_rejects_ambiguous_basename() {
    let first = serde_json::json!({
        "$id": "v1/Foo.json",
        "type": "object"
    });
    let second = serde_json::json!({
        "$id": "v2/Foo.json",
        "type": "object"
    });
    let Err(err) = LocalSchemaStore::from_entries(vec![
        ("v1-Foo.json".into(), first),
        ("v2-Foo.json".into(), second),
    ]) else {
        panic!("ambiguous basename must fail");
    };
    let message = format!("{err:#}");
    assert!(
        message.contains("Foo.json"),
        "error must name the ambiguous basename, got: {message}"
    );
}

#[test]
fn contract_typespec_schema_store_resolves_exact_relative_refs_without_synthetic_aliases()
-> Result<()> {
    let parent = serde_json::json!({
        "$id": "v1/parent.schema.json",
        "type": "object",
        "properties": {
            "child": { "$ref": "Child.json" }
        },
        "required": ["child"]
    });
    let child = serde_json::json!({
        "$id": "Child.json",
        "type": "object",
        "properties": {
            "ok": { "const": true }
        },
        "required": ["ok"]
    });
    let store = LocalSchemaStore::from_entries(vec![
        ("parent.schema.json".into(), parent),
        ("Child.json".into(), child),
    ])?;

    // Construct nested paths at runtime so the harness source never embeds recovery literals.
    let nested_twice = ["v1", "v1", "Child.json"].join("/");
    let nested_thrice = ["v1", "v1", "v1", "Child.json"].join("/");
    assert!(
        store.get_exact(&nested_twice).is_none(),
        "store must not invent nested path aliases"
    );
    assert!(
        store
            .get_exact(&format!("{LOCAL_SCHEMA_SCHEME}{nested_twice}"))
            .is_none(),
        "store must not invent nested local-uri aliases"
    );
    assert!(
        store.get_exact(&nested_thrice).is_none(),
        "store must not invent deeper nested path aliases"
    );

    let schema = store
        .get_exact("v1/parent.schema.json")
        .context("parent schema lookup by generated $id")?;
    let validator = build_validator(schema, &store)?;
    validator
        .validate(&serde_json::json!({ "child": { "ok": true } }))
        .map_err(|err| anyhow::anyhow!("relative $ref resolution failed: {err}"))?;

    let malformed = serde_json::json!({
        "$id": "v1/bad-parent.schema.json",
        "type": "object",
        "properties": {
            "child": { "$ref": nested_twice }
        },
        "required": ["child"]
    });
    let rejected = match LocalSchemaStore::from_entries(vec![
        ("bad-parent.schema.json".into(), malformed),
        (
            "Child.json".into(),
            serde_json::json!({
                "$id": "Child.json",
                "type": "object",
                "properties": { "ok": { "const": true } },
                "required": ["ok"]
            }),
        ),
    ]) {
        Err(_) => true,
        Ok(malformed_store) => {
            let Some(bad_schema) = malformed_store.get_exact("v1/bad-parent.schema.json") else {
                return Ok(());
            };
            build_validator(bad_schema, &malformed_store)
                .and_then(|validator| {
                    validator
                        .validate(&serde_json::json!({ "child": { "ok": true } }))
                        .map_err(|err| anyhow::anyhow!("{err}"))
                })
                .is_err()
        }
    };
    assert!(
        rejected,
        "malformed nested $ref must be rejected rather than repaired"
    );

    Ok(())
}

fn run_manifest_subset<F>(predicate: F) -> Result<()>
where
    F: Fn(&FixtureEntry) -> bool,
{
    let loader = FixtureLoader::from_repo_root()?;
    let manifest = load_manifest(&loader)?;
    let store = load_schema_store(&loader)?;

    let selected: Vec<_> = manifest.fixtures.iter().filter(|e| predicate(e)).collect();
    if selected.is_empty() {
        bail!("manifest subset predicate matched zero fixtures");
    }

    for entry in selected {
        validate_fixture_entry(&loader, &store, entry)
            .with_context(|| format!("fixture `{}` ({})", entry.path, entry.root_schema))?;
    }
    Ok(())
}

fn load_manifest(loader: &FixtureLoader) -> Result<FixtureManifest> {
    loader
        .read_json(
            contract_fixtures_root(),
            &format!("{FIXTURES_V1}/{MANIFEST}"),
        )
        .map_err(|err: FixtureError| anyhow::Error::from(err))
}

fn eligible_fixture_paths(loader: &FixtureLoader) -> Result<HashSet<String>> {
    let root = loader.resolve(contract_fixtures_root(), FIXTURES_V1)?;
    let mut paths = HashSet::new();
    collect_json_paths(&root, &root, &mut paths)?;
    Ok(paths)
}

fn collect_json_paths(root: &Path, dir: &Path, out: &mut HashSet<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_json_paths(root, &path, out)?;
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if file_name == MANIFEST {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .with_context(|| format!("strip prefix {}", root.display()))?
            .to_string_lossy()
            .replace('\\', "/");
        out.insert(rel);
    }
    Ok(())
}

fn validate_fixture_entry(
    loader: &FixtureLoader,
    store: &LocalSchemaStore,
    entry: &FixtureEntry,
) -> Result<()> {
    let rel = format!("{FIXTURES_V1}/{}", entry.path);
    let value: Value = loader
        .read_json(contract_fixtures_root(), &rel)
        .map_err(|err: FixtureError| anyhow::Error::from(err))?;

    let schema = store
        .get_exact(&entry.root_schema)
        .with_context(|| format!("root schema `{}` not found", entry.root_schema))?;
    let validator = build_validator(schema, store)?;

    let schema_ok = validator.validate(&value).is_ok();

    match entry.expected {
        ExpectedOutcome::Valid => {
            if !schema_ok {
                let err = validator
                    .validate(&value)
                    .expect_err("schema rejection expected to produce error");
                bail!(
                    "expected valid fixture rejected by schema `{}`: {err}",
                    entry.root_schema
                );
            }
        }
        ExpectedOutcome::Invalid => match entry.rejection_layer {
            Some(RejectionLayer::Schema) => {
                if schema_ok {
                    bail!(
                        "schema-negative fixture `{}` unexpectedly accepted by `{}`",
                        entry.path,
                        entry.root_schema
                    );
                }
            }
            Some(RejectionLayer::Application) => {
                // Product invariants are owned by later phases. This harness only
                // proves schema validity plus honest application-negative labeling.
                if !schema_ok {
                    let err = validator
                        .validate(&value)
                        .expect_err("schema rejection expected to produce error");
                    bail!(
                        "application-negative fixture `{}` must pass schema `{}` but failed: {err}",
                        entry.path,
                        entry.root_schema
                    );
                }
                let invariant = entry
                    .error_or_invariant_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if invariant.is_none() {
                    bail!(
                        "application-negative fixture `{}` must declare a non-empty errorOrInvariantId",
                        entry.path
                    );
                }
                if entry.rationale.trim().is_empty() {
                    bail!(
                        "application-negative fixture `{}` must declare a non-empty rationale",
                        entry.path
                    );
                }
            }
            None => bail!(
                "invalid fixture `{}` must declare rejectionLayer schema or application",
                entry.path
            ),
        },
    }

    Ok(())
}

fn load_schema_store(loader: &FixtureLoader) -> Result<LocalSchemaStore> {
    let schema_dir = loader
        .repo_root()
        .join("specs/001-language-profile-onboarding/contracts/generated/json-schema");
    LocalSchemaStore::load_dir(&schema_dir)
}

fn build_validator(schema: &Value, store: &LocalSchemaStore) -> Result<Validator> {
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .with_registry(store.registry())
        .with_retriever(store.retriever())
        .build(schema)
        .map_err(|e| anyhow::anyhow!("build validator: {e}"))
}

const LOCAL_SCHEMA_SCHEME: &str = "json-schema:///";

fn require_schema_id(file_name: &str, value: &Value) -> Result<String> {
    match value.get("$id") {
        Some(Value::String(id)) if !id.trim().is_empty() => Ok(id.clone()),
        Some(_) => bail!("generated schema `$id` must be a non-empty string: {file_name}"),
        None => bail!("generated schema missing required `$id`: {file_name}"),
    }
}

fn to_local_uri(key: &str) -> String {
    if key.starts_with(LOCAL_SCHEMA_SCHEME) {
        key.to_owned()
    } else {
        format!("{LOCAL_SCHEMA_SCHEME}{key}")
    }
}

fn absolutize_schema_refs(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(absolutize_schema_refs).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                if key == "$ref" {
                    if let Value::String(reference) = child {
                        if reference.starts_with('#')
                            || reference.starts_with("http://")
                            || reference.starts_with("https://")
                        {
                            out.insert(key.clone(), child.clone());
                        } else {
                            out.insert(key.clone(), Value::String(to_local_uri(reference)));
                        }
                    } else {
                        out.insert(key.clone(), absolutize_schema_refs(child));
                    }
                } else {
                    out.insert(key.clone(), absolutize_schema_refs(child));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

struct LocalSchemaStore {
    exact: HashMap<String, Value>,
    unique_basenames: HashMap<String, String>,
    registry: &'static Registry<'static>,
}

impl LocalSchemaStore {
    fn load_dir(dir: &Path) -> Result<Self> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let text = fs::read_to_string(&path)
                .with_context(|| format!("read schema {}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .with_context(|| format!("parse schema {}", path.display()))?;
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("schema file name")?
                .to_owned();
            entries.push((file_name, value));
        }
        Self::from_entries(entries)
    }

    fn from_entries(entries: Vec<(String, Value)>) -> Result<Self> {
        let mut exact: HashMap<String, Value> = HashMap::new();
        let mut exact_owners: HashMap<String, String> = HashMap::new();
        let mut basename_to_canonical: HashMap<String, String> = HashMap::new();

        for (file_name, value) in entries {
            let generated_id = require_schema_id(&file_name, &value)?;
            let local_uri = to_local_uri(&generated_id);
            let mut rewritten = absolutize_schema_refs(&value);
            if let Value::Object(map) = &mut rewritten {
                map.insert("$id".to_owned(), Value::String(local_uri.clone()));
            }

            // Exact keys are owned by the generated schema filename that introduced them.
            // The same owner may re-claim coinciding aliases; a different owner is rejected
            // even when documents are byte-for-byte or structurally identical.
            claim_exact(&mut exact_owners, &local_uri, &file_name)?;
            claim_exact(&mut exact_owners, &generated_id, &file_name)?;
            claim_exact(&mut exact_owners, &file_name, &file_name)?;

            exact.insert(local_uri.clone(), rewritten.clone());
            exact.insert(generated_id.clone(), rewritten.clone());
            exact.insert(file_name.clone(), rewritten);

            claim_basename(&mut basename_to_canonical, &generated_id, &local_uri)?;
            claim_basename(&mut basename_to_canonical, &file_name, &local_uri)?;
        }

        if exact.is_empty() {
            bail!("no schemas loaded");
        }

        let retriever = ArcStoreRetriever {
            exact: Arc::new(exact.clone()),
            unique_basenames: Arc::new(basename_to_canonical.clone()),
        };

        let mut registry_builder = Registry::new()
            .draft(Draft::Draft202012)
            .retriever(retriever.clone());
        let mut registered = HashSet::new();
        for (key, value) in &exact {
            let uri = to_local_uri(key);
            if registered.insert(uri.clone()) {
                registry_builder = registry_builder
                    .add(&uri, value.clone())
                    .with_context(|| format!("register schema uri `{uri}`"))?;
            }
        }
        let registry = registry_builder
            .prepare()
            .context("prepare schema registry")?;
        let registry: &'static Registry<'static> = Box::leak(Box::new(registry));

        Ok(Self {
            exact,
            unique_basenames: basename_to_canonical,
            registry,
        })
    }

    fn get_exact(&self, key: &str) -> Option<&Value> {
        self.exact
            .get(key)
            .or_else(|| self.exact.get(&to_local_uri(key)))
    }

    fn retriever(&self) -> ArcStoreRetriever {
        ArcStoreRetriever {
            exact: Arc::new(self.exact.clone()),
            unique_basenames: Arc::new(self.unique_basenames.clone()),
        }
    }

    fn registry(&self) -> &'static Registry<'static> {
        self.registry
    }
}

fn claim_exact(owners: &mut HashMap<String, String>, key: &str, owner: &str) -> Result<()> {
    if let Some(existing_owner) = owners.get(key) {
        if existing_owner != owner {
            bail!(
                "duplicate exact schema key `{key}` claimed by \
                 `{existing_owner}` and `{owner}`"
            );
        }
        return Ok(());
    }

    owners.insert(key.to_owned(), owner.to_owned());
    Ok(())
}

fn claim_basename(
    basename_to_canonical: &mut HashMap<String, String>,
    key: &str,
    canonical: &str,
) -> Result<()> {
    let basename = key.rsplit('/').next().unwrap_or(key);
    if let Some(existing) = basename_to_canonical.get(basename) {
        if existing != canonical {
            bail!("ambiguous basename alias `{basename}` owned by: {existing}, {canonical}");
        }
        return Ok(());
    }
    basename_to_canonical.insert(basename.to_owned(), canonical.to_owned());
    Ok(())
}

#[derive(Clone)]
struct ArcStoreRetriever {
    exact: Arc<HashMap<String, Value>>,
    unique_basenames: Arc<HashMap<String, String>>,
}

impl Retrieve for ArcStoreRetriever {
    fn retrieve(
        &self,
        uri: &Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let raw = uri.as_str();
        if raw.starts_with("http://") || raw.starts_with("https://") {
            return Err(format!("remote schema fetch disabled: {raw}").into());
        }

        let stripped = raw.strip_prefix(LOCAL_SCHEMA_SCHEME).unwrap_or(raw);

        if let Some(schema) = self.exact.get(raw) {
            return Ok(schema.clone());
        }
        if let Some(schema) = self.exact.get(stripped) {
            return Ok(schema.clone());
        }
        let local = to_local_uri(stripped);
        if let Some(schema) = self.exact.get(&local) {
            return Ok(schema.clone());
        }

        // Basename aliases apply only to single-segment keys. Multi-segment misses must
        // fail closed so malformed nested paths are never repaired by collapsing identity.
        let basename = stripped.rsplit('/').next().unwrap_or(stripped);
        if stripped == basename
            && let Some(owner) = self.unique_basenames.get(basename)
            && let Some(schema) = self.exact.get(owner)
        {
            return Ok(schema.clone());
        }

        Err(format!("schema not found for uri={raw}").into())
    }
}
