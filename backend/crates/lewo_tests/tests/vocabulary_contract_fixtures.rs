//! Vocabulary contract (018, FR-023): generated TypeSpec outputs are well formed.
//!
//! Every file under `specs/018-vocabulary-core/contracts/generated/json-schema` must parse
//! as JSON, declare a unique `$id`, have every local `$ref` resolve inside the generated
//! tree, and compile as a Draft 2020-12 validator with the local store only (no remote
//! fetches). The generated OpenAPI document must declare each operation id named in
//! `contracts/README.md`.
//!
//! Every fixture under `contracts/fixtures/v1` is classified in `manifest.json` and must
//! validate exactly as its class says: `valid` and `application-invalid` fixtures pass
//! their root schema, `schema-invalid` fixtures fail it. Application-invalid fixtures name
//! the declared error code the application layer rejects them with.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jsonschema::{Draft, Registry, Validator};
use serde::Deserialize;
use serde_json::Value;
use test_support::architecture::find_repo_root;

const CONTRACTS: &str = "specs/018-vocabulary-core/contracts";
const LOCAL_SCHEME: &str = "json-schema:///";
const FIXTURES: &str = "fixtures/v1";
const MANIFEST: &str = "manifest.json";

const ROOT_SCHEMA_IDS: &[&str] = &[
    "v1/lookup-request.schema.json",
    "v1/lookup-result.schema.json",
    "v1/create-vocabulary-entry-request.schema.json",
    "v1/vocabulary-entry.schema.json",
    "v1/vocabulary-entry-detail.schema.json",
    "v1/vocabulary-entry-list.schema.json",
    "v1/confirm-vocabulary-sense-request.schema.json",
    "v1/data-source-list.schema.json",
    "v1/vocabulary-api-error.schema.json",
];

const OPERATION_IDS: &[&str] = &[
    "lookupVocabulary",
    "createVocabularyEntry",
    "listVocabularyEntries",
    "getVocabularyEntry",
    "confirmVocabularySense",
    "deleteVocabularyEntry",
    "listDataSources",
];

#[test]
fn contract_vocabulary_every_generated_schema_parses_and_compiles() -> Result<()> {
    let schemas = load_generated_schemas()?;
    let registry = build_registry(&schemas)?;

    for (id, schema) in &schemas {
        let mut refs = BTreeSet::new();
        collect_local_refs(schema, &mut refs);
        for reference in refs {
            if !schemas.contains_key(&reference) {
                bail!("schema `{id}` references `{reference}`, which is not generated");
            }
        }

        compile(registry, schema, id)?;
    }

    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FixtureManifest {
    version: u32,
    #[allow(dead_code)]
    application_context: String,
    fixtures: Vec<FixtureEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FixtureEntry {
    path: String,
    root_schema: String,
    class: FixtureClass,
    error_code: Option<String>,
    rationale: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum FixtureClass {
    Valid,
    SchemaInvalid,
    ApplicationInvalid,
}

#[test]
fn contract_vocabulary_fixture_manifest_is_complete_and_classified() -> Result<()> {
    let fixtures = contracts_dir()?.join(FIXTURES);
    let manifest = load_manifest()?;
    if manifest.version != 1 {
        bail!("unexpected fixture manifest version {}", manifest.version);
    }
    let known_codes = declared_error_codes()?;

    let mut listed = BTreeSet::new();
    for entry in &manifest.fixtures {
        if !listed.insert(entry.path.clone()) {
            bail!("fixture `{}` is listed twice", entry.path);
        }
        if !ROOT_SCHEMA_IDS.contains(&entry.root_schema.as_str()) {
            bail!(
                "fixture `{}` names unknown root `{}`",
                entry.path,
                entry.root_schema
            );
        }
        if entry.rationale.trim().is_empty() {
            bail!("fixture `{}` has an empty rationale", entry.path);
        }
        match (entry.class, entry.error_code.as_deref()) {
            (FixtureClass::ApplicationInvalid, Some(code)) if known_codes.contains(code) => {}
            (FixtureClass::ApplicationInvalid, code) => bail!(
                "application-invalid fixture `{}` must name a declared error code, got {code:?}",
                entry.path
            ),
            (_, None) => {}
            (_, Some(code)) => bail!("fixture `{}` must not name error code `{code}`", entry.path),
        }
    }

    let mut on_disk = BTreeSet::new();
    collect_fixture_files(&fixtures, &fixtures, &mut on_disk)?;
    on_disk.remove(MANIFEST);
    if on_disk != listed {
        let unlisted: Vec<_> = on_disk.difference(&listed).collect();
        let missing: Vec<_> = listed.difference(&on_disk).collect();
        bail!("fixture files and manifest differ: unlisted {unlisted:?}, missing {missing:?}");
    }

    for class in [
        FixtureClass::Valid,
        FixtureClass::SchemaInvalid,
        FixtureClass::ApplicationInvalid,
    ] {
        if !manifest.fixtures.iter().any(|entry| entry.class == class) {
            bail!("fixture manifest has no {class:?} fixture");
        }
    }

    let rtl_lookup = manifest.fixtures.iter().any(|entry| {
        entry.class == FixtureClass::Valid
            && entry.root_schema == "v1/lookup-result.schema.json"
            && read_fixture(&fixtures, &entry.path)
                .is_ok_and(|value| mentions_language(&value, "he"))
    });
    if !rtl_lookup {
        bail!("no valid lookup-result fixture covers RTL `he`");
    }
    Ok(())
}

#[test]
fn contract_vocabulary_fixtures_validate_as_classified() -> Result<()> {
    let schemas = load_generated_schemas()?;
    let registry = build_registry(&schemas)?;
    let fixtures = contracts_dir()?.join(FIXTURES);
    let manifest = load_manifest()?;

    let mut validators = BTreeMap::new();
    for entry in &manifest.fixtures {
        let validator = match validators.entry(entry.root_schema.clone()) {
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let Some(schema) = schemas.get(&entry.root_schema) else {
                    bail!(
                        "fixture `{}` names missing root `{}`",
                        entry.path,
                        entry.root_schema
                    );
                };
                slot.insert(compile(registry, schema, &entry.root_schema)?)
            }
        };
        let instance = read_fixture(&fixtures, &entry.path)?;
        let outcome = validator.validate(&instance);
        match (entry.class, outcome) {
            (FixtureClass::Valid | FixtureClass::ApplicationInvalid, Ok(())) => {}
            (FixtureClass::SchemaInvalid, Err(_)) => {}
            (class, Ok(())) => bail!(
                "{class:?} fixture `{}` unexpectedly passes `{}`",
                entry.path,
                entry.root_schema
            ),
            (class, Err(err)) => bail!(
                "{class:?} fixture `{}` must pass `{}` but failed: {err}",
                entry.path,
                entry.root_schema
            ),
        }
    }
    Ok(())
}

#[test]
fn contract_vocabulary_publishes_expected_root_schemas() -> Result<()> {
    let schemas = load_generated_schemas()?;
    for root in ROOT_SCHEMA_IDS {
        if !schemas.contains_key(*root) {
            bail!("generated JSON Schema root `{root}` is missing");
        }
    }
    Ok(())
}

/// 028 D1, FR-006: a lookup answer carries at most 60 meanings.
#[test]
fn contract_vocabulary_lookup_result_allows_sixty_meanings() -> Result<()> {
    let schemas = load_generated_schemas()?;
    let Some(schema) = schemas.get("v1/lookup-result.schema.json") else {
        bail!("generated JSON Schema root `v1/lookup-result.schema.json` is missing");
    };
    let limit = schema
        .pointer("/properties/meanings/maxItems")
        .and_then(Value::as_u64);
    if limit != Some(60) {
        bail!("LookupResult.meanings maxItems must be 60, got {limit:?}");
    }
    Ok(())
}

#[test]
fn contract_vocabulary_openapi_declares_every_operation() -> Result<()> {
    let path = contracts_dir()?.join("generated/openapi/vocabulary.v1.openapi.yaml");
    let openapi = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    if !openapi.starts_with("openapi: 3.1.0\n") {
        bail!("generated OpenAPI must be version 3.1.0");
    }
    for operation in OPERATION_IDS {
        if !openapi.contains(&format!("operationId: {operation}\n")) {
            bail!("generated OpenAPI is missing operation `{operation}`");
        }
    }
    Ok(())
}

fn contracts_dir() -> Result<PathBuf> {
    Ok(find_repo_root()?.join(CONTRACTS))
}

fn compile(registry: &'static Registry<'static>, schema: &Value, id: &str) -> Result<Validator> {
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .with_registry(registry)
        .build(&absolutize(schema, id))
        .map_err(|err| anyhow::anyhow!("compile generated schema `{id}`: {err}"))
}

fn load_manifest() -> Result<FixtureManifest> {
    let path = contracts_dir()?.join(FIXTURES).join(MANIFEST);
    let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}

fn read_fixture(fixtures: &Path, relative: &str) -> Result<Value> {
    parse_schema(&fixtures.join(relative))
}

/// Named constants of the open `VocabularyErrorCode` enum (the plain-string fallback is
/// not a declared code).
fn declared_error_codes() -> Result<BTreeSet<String>> {
    let schemas = load_generated_schemas()?;
    let Some(schema) = schemas.get("VocabularyErrorCode.json") else {
        bail!("generated schema `VocabularyErrorCode.json` is missing");
    };
    let codes: BTreeSet<String> = schema
        .get("anyOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variant| variant.get("const").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    if codes.is_empty() {
        bail!("`VocabularyErrorCode.json` declares no error codes");
    }
    Ok(codes)
}

fn collect_fixture_files(base: &Path, dir: &Path, out: &mut BTreeSet<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect_fixture_files(base, &path, out)?;
            continue;
        }
        let relative = path
            .strip_prefix(base)?
            .to_string_lossy()
            .replace('\\', "/");
        out.insert(relative);
    }
    Ok(())
}

fn mentions_language(value: &Value, language: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| mentions_language(item, language)),
        Value::Object(map) => map.iter().any(|(key, child)| {
            (key == "language" && child.as_str() == Some(language))
                || mentions_language(child, language)
        }),
        _ => false,
    }
}

/// Generated schemas keyed by their `$id`.
fn load_generated_schemas() -> Result<BTreeMap<String, Value>> {
    let dir = contracts_dir()?.join("generated/json-schema");
    let mut schemas = BTreeMap::new();
    for entry in fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
        let path = entry?.path();
        // Unexpected generated files are rejected by scripts/contracts/verify-generated.sh.
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let value = parse_schema(&path)?;
        let Some(id) = value.get("$id").and_then(Value::as_str).map(str::to_owned) else {
            bail!("generated schema without string `$id`: {}", path.display());
        };
        if schemas.insert(id.clone(), value).is_some() {
            bail!("duplicate generated schema `$id` `{id}`");
        }
    }
    if schemas.is_empty() {
        bail!("no generated schemas under {}", dir.display());
    }
    Ok(schemas)
}

fn parse_schema(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}

fn build_registry(schemas: &BTreeMap<String, Value>) -> Result<&'static Registry<'static>> {
    let mut builder = Registry::new().draft(Draft::Draft202012);
    for (id, schema) in schemas {
        let uri = format!("{LOCAL_SCHEME}{id}");
        builder = builder
            .add(&uri, absolutize(schema, id))
            .with_context(|| format!("register `{uri}`"))?;
    }
    let registry = builder.prepare().context("prepare schema registry")?;
    Ok(Box::leak(Box::new(registry)))
}

/// Generated `$ref`s name other schemas by their flat `$id`. Pin `$id` and every
/// non-fragment `$ref` to the local scheme so resolution never leaves the store.
fn absolutize(schema: &Value, id: &str) -> Value {
    let mut value = rewrite_refs(schema);
    if let Value::Object(map) = &mut value {
        map.insert(
            "$id".to_owned(),
            Value::String(format!("{LOCAL_SCHEME}{id}")),
        );
    }
    value
}

fn rewrite_refs(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(rewrite_refs).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, child)| {
                    let child = match (key.as_str(), child) {
                        ("$ref", Value::String(reference)) if !reference.starts_with('#') => {
                            Value::String(format!("{LOCAL_SCHEME}{reference}"))
                        }
                        _ => rewrite_refs(child),
                    };
                    (key.clone(), child)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn collect_local_refs(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect_local_refs(item, out)),
        Value::Object(map) => {
            for (key, child) in map {
                match (key.as_str(), child) {
                    ("$ref", Value::String(reference)) if !reference.starts_with('#') => {
                        out.insert(reference.clone());
                    }
                    _ => collect_local_refs(child, out),
                }
            }
        }
        _ => {}
    }
}
