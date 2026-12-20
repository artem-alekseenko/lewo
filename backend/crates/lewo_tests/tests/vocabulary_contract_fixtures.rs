//! Vocabulary contract (018, FR-023): generated TypeSpec outputs are well formed.
//!
//! Every file under `specs/018-vocabulary-core/contracts/generated/json-schema` must parse
//! as JSON, declare a unique `$id`, have every local `$ref` resolve inside the generated
//! tree, and compile as a Draft 2020-12 validator with the local store only (no remote
//! fetches). The generated OpenAPI document must declare each operation id named in
//! `contracts/README.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jsonschema::{Draft, Registry};
use serde_json::Value;
use test_support::architecture::find_repo_root;

const CONTRACTS: &str = "specs/018-vocabulary-core/contracts";
const LOCAL_SCHEME: &str = "json-schema:///";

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
fn vocabulary_contract_every_generated_schema_parses_and_compiles() -> Result<()> {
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

        jsonschema::options()
            .with_draft(Draft::Draft202012)
            .should_validate_formats(true)
            .with_registry(registry)
            .build(&absolutize(schema, id))
            .map_err(|err| anyhow::anyhow!("compile generated schema `{id}`: {err}"))?;
    }

    Ok(())
}

#[test]
fn vocabulary_contract_publishes_expected_root_schemas() -> Result<()> {
    let schemas = load_generated_schemas()?;
    for root in ROOT_SCHEMA_IDS {
        if !schemas.contains_key(*root) {
            bail!("generated JSON Schema root `{root}` is missing");
        }
    }
    Ok(())
}

#[test]
fn vocabulary_contract_openapi_declares_every_operation() -> Result<()> {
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
