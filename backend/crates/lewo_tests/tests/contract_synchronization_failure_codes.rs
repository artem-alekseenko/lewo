//! T167 contract: `account_access_unavailable` is a valid `SynchronizationFailureCode`.
//!
//! FM-AUTH-008 identity-mapping conflicts use this closed TypeSpec token as both
//! HTTP 409 and a `synchronization_failed` `resultCode` (`contracts/v1/events.tsp`).
//! An unchanged automatic retry does not resolve the conflict.

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result, bail, ensure};
use jsonschema::Draft;
use onboarding::application::IngestedSynchronizationFailureCode;
use serde_json::Value;
use test_support::{FixtureError, FixtureLoader, contract_fixtures_root};

const ACCOUNT_ACCESS_UNAVAILABLE: &str = "account_access_unavailable";
const EVENTS_TYPESPEC: &str = "specs/001-language-profile-onboarding/contracts/v1/events.tsp";
const ERRORS_TYPESPEC: &str = "specs/001-language-profile-onboarding/contracts/v1/errors.tsp";
const SYNC_FAILED_SCHEMA: &str = "specs/001-language-profile-onboarding/contracts/generated/json-schema/SynchronizationFailedEvent.json";
const SYNC_FAILED_FIXTURE: &str =
    "v1/events/synchronization-failed-account-access-unavailable.json";

#[test]
fn contract_typespec_synchronization_failure_code_includes_account_access_unavailable() -> Result<()>
{
    let loader = FixtureLoader::from_repo_root()?;
    let events = read_repo_text(&loader, EVENTS_TYPESPEC)?;
    let errors = read_repo_text(&loader, ERRORS_TYPESPEC)?;

    let codes = typespec_synchronization_failure_codes(&events)?;
    ensure!(
        codes.iter().any(|code| code == ACCOUNT_ACCESS_UNAVAILABLE),
        "events.tsp SynchronizationFailureCode must include `{ACCOUNT_ACCESS_UNAVAILABLE}`"
    );
    ensure!(
        errors.contains("code: \"account_access_unavailable\""),
        "errors.tsp AccountAccessUnavailableError must use the same closed token"
    );
    ensure!(
        errors.contains("retryable: false"),
        "FM-AUTH-008 conflict context must fix retryable to false"
    );

    Ok(())
}

#[test]
fn contract_generated_schema_accepts_account_access_unavailable_result_code() -> Result<()> {
    let loader = FixtureLoader::from_repo_root()?;
    let events = read_repo_text(&loader, EVENTS_TYPESPEC)?;
    let schema: Value = serde_json::from_str(&read_repo_text(&loader, SYNC_FAILED_SCHEMA)?)
        .context("parse SynchronizationFailedEvent.json")?;

    let typespec_codes: HashSet<_> = typespec_synchronization_failure_codes(&events)?
        .into_iter()
        .collect();
    let schema_codes: HashSet<_> = schema_result_code_consts(&schema)?.into_iter().collect();
    ensure!(
        typespec_codes == schema_codes,
        "SynchronizationFailureCode drift between events.tsp and generated schema: \
         typespec={typespec_codes:?} schema={schema_codes:?}"
    );
    ensure!(
        schema_codes.contains(ACCOUNT_ACCESS_UNAVAILABLE),
        "generated resultCode anyOf must include `{ACCOUNT_ACCESS_UNAVAILABLE}`"
    );

    let validator = result_code_validator(&schema)?;
    validator
        .validate(&Value::String(ACCOUNT_ACCESS_UNAVAILABLE.to_owned()))
        .map_err(|err| {
            anyhow::anyhow!("generated schema rejected `{ACCOUNT_ACCESS_UNAVAILABLE}`: {err}")
        })?;

    let unknown = Value::String("not_a_synchronization_failure_code".to_owned());
    ensure!(
        validator.validate(&unknown).is_err(),
        "generated resultCode schema must reject unknown tokens"
    );

    Ok(())
}

#[test]
fn contract_fixture_synchronization_failed_account_access_unavailable_is_valid() -> Result<()> {
    let loader = FixtureLoader::from_repo_root()?;
    let fixture: Value = loader
        .read_json(contract_fixtures_root(), SYNC_FAILED_FIXTURE)
        .map_err(|err: FixtureError| anyhow::Error::from(err))?;
    let schema: Value = serde_json::from_str(&read_repo_text(&loader, SYNC_FAILED_SCHEMA)?)
        .context("parse SynchronizationFailedEvent.json")?;

    ensure!(
        fixture.get("eventType").and_then(Value::as_str) == Some("synchronization_failed"),
        "canonical fixture must be a synchronization_failed event"
    );
    ensure!(
        fixture.get("resultCode").and_then(Value::as_str) == Some(ACCOUNT_ACCESS_UNAVAILABLE),
        "canonical fixture resultCode must be `{ACCOUNT_ACCESS_UNAVAILABLE}`"
    );
    ensure!(
        fixture.get("retryable") == Some(&Value::Bool(false)),
        "FM-AUTH-008 fixture must set retryable=false; unchanged automatic retry does not resolve"
    );

    let validator = result_code_validator(&schema)?;
    let result_code = fixture
        .get("resultCode")
        .context("fixture missing resultCode")?;
    validator.validate(result_code).map_err(|err| {
        anyhow::anyhow!("fixture resultCode failed SynchronizationFailureCode schema: {err}")
    })?;

    for leaked in [
        "issuer",
        "subject",
        "productUserId",
        "mappingConflict",
        "policyPrincipalId",
    ] {
        ensure!(
            fixture.get(leaked).is_none(),
            "FM-AUTH-008 fixture must omit mapping detail `{leaked}`"
        );
    }

    Ok(())
}

#[test]
fn contract_ingested_synchronization_failure_code_token_is_account_access_unavailable() {
    assert_eq!(
        IngestedSynchronizationFailureCode::AccountAccessUnavailable.as_str(),
        ACCOUNT_ACCESS_UNAVAILABLE
    );
}

fn read_repo_text(loader: &FixtureLoader, relative: &str) -> Result<String> {
    let path = loader.repo_root().join(relative);
    fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))
}

fn typespec_synchronization_failure_codes(events: &str) -> Result<Vec<String>> {
    const MARKER: &str = "alias SynchronizationFailureCode";
    let start = events
        .find(MARKER)
        .with_context(|| format!("events.tsp missing `{MARKER}`"))?;
    let rest = &events[start..];
    let end = rest
        .find(';')
        .context("SynchronizationFailureCode alias was not terminated")?;
    let block = &rest[..end];

    let mut codes = Vec::new();
    for part in block.split('|') {
        let token = part.trim().trim_start_matches('=').trim();
        let Some(code) = token
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
        else {
            continue;
        };
        if code.is_empty() {
            continue;
        }
        codes.push(code.to_owned());
    }
    if codes.is_empty() {
        bail!("SynchronizationFailureCode alias declared no string members");
    }
    Ok(codes)
}

fn schema_result_code_consts(schema: &Value) -> Result<Vec<String>> {
    let any_of = schema
        .pointer("/properties/resultCode/anyOf")
        .and_then(Value::as_array)
        .context("SynchronizationFailedEvent.json missing properties.resultCode.anyOf")?;
    let mut codes = Vec::new();
    for item in any_of {
        let code = item
            .get("const")
            .and_then(Value::as_str)
            .context("resultCode anyOf member missing string const")?;
        codes.push(code.to_owned());
    }
    if codes.is_empty() {
        bail!("generated resultCode anyOf declared no const members");
    }
    Ok(codes)
}

fn result_code_validator(event_schema: &Value) -> Result<jsonschema::Validator> {
    let result_code = event_schema
        .pointer("/properties/resultCode")
        .context("SynchronizationFailedEvent.json missing properties.resultCode")?;
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .build(result_code)
        .map_err(|err| anyhow::anyhow!("build resultCode validator: {err}"))
}
