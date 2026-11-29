//! Standalone Draft 2020-12 JSON Schema probe against generated contracts.
//!
//! Exact command:
//! `cargo run --manifest-path backend/dependency-probes/Cargo.toml --bin json_schema_draft2020`
//!
//! Environment:
//! `CONTRACTS_JSON_SCHEMA_DIR` overrides the schemas directory (default: repo
//! `specs/001-language-profile-onboarding/contracts/generated/json-schema`).

use anyhow::{Context, Result, bail};
use jsonschema::{Draft, Retrieve, Uri, Validator};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("json_schema_draft2020: PASS");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("json_schema_draft2020: FAIL: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    println!("candidate_jsonschema=0.63.2");
    println!("draft=2020-12");
    println!(
        "id_policy=exact-$id + exact-filename first; unique basename alias only when explicitly recorded"
    );

    let schema_dir = schema_dir()?;
    println!("schema_dir={}", schema_dir.display());

    let store = LocalSchemaStore::load_dir(&schema_dir)?;
    pass("local_schema_store_loaded");

    exercise_alias_collision_negative()?;
    pass("alias_collision_rejected");

    // Draft detection + oneOf / const / formats / relative $ref via ApiError + fixture.
    let api_error_schema = store
        .get_exact("v1/api-error.schema.json")
        .or_else(|| store.get_exact("ApiError.json"))
        .context("ApiError schema missing")?;

    let validator = build_validator(api_error_schema, &store)?;
    pass("draft_2020_12_validator_built");

    let fixture_path = repo_root()?.join(
        "specs/001-language-profile-onboarding/contracts/fixtures/v1/errors/account-access-unavailable.json",
    );
    let valid_fixture: Value = serde_json::from_str(
        &fs::read_to_string(&fixture_path)
            .with_context(|| format!("read fixture {}", fixture_path.display()))?,
    )?;

    if let Err(err) = validator.validate(&valid_fixture) {
        bail!("valid fixture rejected: {err}");
    }
    pass("valid_fixture_account_access_unavailable");

    let mut invalid = valid_fixture.clone();
    invalid["code"] = Value::String("not_a_real_code".to_owned());
    match validator.validate(&invalid) {
        Ok(()) => bail!("invalid fixture unexpectedly accepted"),
        Err(err) => {
            let rendered = err.to_string();
            if rendered.trim().is_empty() {
                bail!("error reporting empty");
            }
            println!("deterministic_error_sample={rendered}");
            pass("invalid_fixture_rejected_with_error");
        }
    }

    let leaf = store
        .get_exact("AccountAccessUnavailableError.json")
        .context("AccountAccessUnavailableError.json missing")?;
    let leaf_validator = build_validator(leaf, &store)?;
    if leaf_validator.validate(&valid_fixture).is_err() {
        bail!("const/oneOf leaf schema rejected valid fixture");
    }
    pass("const_and_relative_refs");

    // Honest record: generated TypeSpec output currently does not emit `$defs`.
    let mut saw_generated_defs = false;
    for (id, schema) in store.exact_iter() {
        if schema.get("$defs").is_some() {
            saw_generated_defs = true;
            println!("generated_defs_example={id}");
            break;
        }
    }
    if saw_generated_defs {
        println!("generated_defs=present");
    } else {
        println!("generated_defs=absent_in_typespec_output");
    }
    pass("generated_defs_absence_recorded");

    // Separate proof: selected validator supports `$defs` with a local `$ref`.
    exercise_in_memory_defs()?;
    pass("defs_positive_and_negative");

    let corr_schema = store
        .get_exact("CorrelationId.json")
        .context("CorrelationId.json missing")?;
    let corr_validator = build_validator(corr_schema, &store)?;
    let good_corr = Value::String("00000000-0000-4000-8000-000000000001".to_owned());
    let bad_corr = Value::String("not-a-uuid".to_owned());
    if corr_validator.validate(&good_corr).is_err() {
        bail!("CorrelationId format rejected valid uuid string");
    }
    if corr_validator.validate(&bad_corr).is_ok() {
        bail!("CorrelationId format accepted non-uuid with format validation enabled");
    }
    pass("string_format_constraints");

    store.assert_rejects_remote()?;
    pass("no_remote_network_schema_fetching");

    let event_schema = store
        .get_exact("v1/onboarding-event.schema.json")
        .or_else(|| store.get_exact("OnboardingEvent.json"))
        .context("OnboardingEvent schema missing")?;
    let event_validator = build_validator(event_schema, &store)?;
    let bad_event = serde_json::json!({"type": "not_a_variant"});
    if event_validator.validate(&bad_event).is_ok() {
        bail!("OnboardingEvent oneOf accepted unknown variant");
    }
    pass("oneof_discriminated_union");

    Ok(())
}

fn exercise_in_memory_defs() -> Result<()> {
    let schema = serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "probe://defs-demo.schema.json",
        "type": "object",
        "required": ["item"],
        "properties": {
            "item": { "$ref": "#/$defs/item" }
        },
        "additionalProperties": false,
        "$defs": {
            "item": {
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": { "const": "widget" }
                },
                "additionalProperties": false
            }
        }
    });

    let validator = jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .build(&schema)
        .map_err(|e| anyhow::anyhow!("build $defs schema: {e}"))?;

    let valid = serde_json::json!({ "item": { "kind": "widget" } });
    let invalid = serde_json::json!({ "item": { "kind": "gadget" } });

    if let Err(err) = validator.validate(&valid) {
        bail!("$defs valid instance rejected: {err}");
    }
    match validator.validate(&invalid) {
        Ok(()) => bail!("$defs invalid instance unexpectedly accepted"),
        Err(err) => {
            let rendered = err.to_string();
            if rendered.trim().is_empty() {
                bail!("$defs invalid instance produced empty error");
            }
            println!("defs_invalid_error_sample={rendered}");
        }
    }
    Ok(())
}

fn exercise_alias_collision_negative() -> Result<()> {
    let a = serde_json::json!({
        "$id": "v1/collision-a.schema.json",
        "type": "string"
    });
    let b = serde_json::json!({
        "$id": "v2/collision-a.schema.json",
        "type": "number"
    });
    // Same basename `collision-a.schema.json` from two distinct $id values must fail.
    match LocalSchemaStore::from_entries(vec![
        ("CollisionA-v1.json".to_owned(), a),
        ("CollisionA-v2.json".to_owned(), b),
    ]) {
        Ok(_) => bail!("expected basename alias collision to fail store load"),
        Err(err) => {
            let msg = err.to_string();
            if !msg.contains("ambiguous basename alias") {
                bail!("unexpected collision error: {msg}");
            }
            println!("alias_collision_error_sample={msg}");
            Ok(())
        }
    }
}

fn build_validator(schema: &Value, store: &LocalSchemaStore) -> Result<Validator> {
    let retriever = store.retriever();
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .with_retriever(retriever)
        .build(schema)
        .map_err(|e| anyhow::anyhow!("build validator: {e}"))
}

struct LocalSchemaStore {
    /// Exact `$id` values and exact on-disk filenames.
    exact: HashMap<String, Value>,
    /// Basename → exact key, only when the basename is unique across all recorded keys.
    unique_basenames: HashMap<String, String>,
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
        // basename → canonical exact key for one schema document
        let mut basename_to_canonical: HashMap<String, String> = HashMap::new();

        for (file_name, value) in entries {
            let canonical = value
                .get("$id")
                .and_then(|v| v.as_str())
                .unwrap_or(file_name.as_str())
                .to_owned();

            insert_exact(&mut exact, &file_name, value.clone())?;
            claim_basename(&mut basename_to_canonical, &file_name, &canonical)?;

            if let Some(id) = value.get("$id").and_then(|v| v.as_str()).map(str::to_owned) {
                insert_exact(&mut exact, &id, value)?;
                claim_basename(&mut basename_to_canonical, &id, &canonical)?;
            }
        }

        if exact.is_empty() {
            bail!("no schemas loaded");
        }

        Ok(Self {
            exact,
            unique_basenames: basename_to_canonical,
        })
    }

    fn get_exact(&self, key: &str) -> Option<&Value> {
        self.exact.get(key)
    }

    fn exact_iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.exact.iter()
    }

    fn retriever(&self) -> ArcStoreRetriever {
        ArcStoreRetriever {
            exact: Arc::new(self.exact.clone()),
            unique_basenames: Arc::new(self.unique_basenames.clone()),
        }
    }

    fn assert_rejects_remote(&self) -> Result<()> {
        let retriever = self.retriever();
        let remote = "https://example.invalid/schemas/remote.json";
        let uri = Uri::<String>::parse(remote.to_owned())
            .map_err(|e| anyhow::anyhow!("uri parse: {e:?}"))?;
        match Retrieve::retrieve(&retriever, &uri) {
            Ok(_) => bail!("remote URI unexpectedly retrieved"),
            Err(_) => Ok(()),
        }
    }
}

fn insert_exact(map: &mut HashMap<String, Value>, key: &str, value: Value) -> Result<()> {
    if let Some(existing) = map.get(key)
        && existing != &value
    {
        bail!("duplicate exact schema key with conflicting document: {key}");
    }
    map.insert(key.to_owned(), value);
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
        let s = uri.as_str();
        if s.starts_with("http://") || s.starts_with("https://") {
            return Err(format!("remote schema fetch disabled: {s}").into());
        }

        let exact_candidates = [s.to_owned(), s.trim_start_matches("./").to_owned()];
        for key in &exact_candidates {
            if let Some(schema) = self.exact.get(key) {
                return Ok(schema.clone());
            }
        }

        let basename = s.rsplit('/').next().unwrap_or(s);
        if let Some(owner) = self.unique_basenames.get(basename)
            && let Some(schema) = self.exact.get(owner)
        {
            return Ok(schema.clone());
        }

        Err(format!("schema not found for uri={s}").into())
    }
}

fn schema_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("CONTRACTS_JSON_SCHEMA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(repo_root()?.join("specs/001-language-profile-onboarding/contracts/generated/json-schema"))
}

fn repo_root() -> Result<PathBuf> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    Ok(manifest
        .parent()
        .and_then(|p| p.parent())
        .context("resolve repository root from dependency-probes manifest")?
        .to_path_buf())
}

fn pass(name: &str) {
    println!("case={name} result=pass");
}
