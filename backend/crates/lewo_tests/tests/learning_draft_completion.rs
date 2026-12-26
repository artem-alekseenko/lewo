//! Feature 018 Draft completion over PostgreSQL (T049, AC-US4-001, US4 scenarios 1–3).
//!
//! The vocabulary routes run over the real `knowledge` and `learning` adapters as the
//! runtime roles, with an in-test `language_profile` port for the set en, ru, sr-Cyrl.
//! On fixture `added-translation-v1` every meaning of every English entry is saved with
//! the senses the lookup offers: the entry is `ready` exactly when each language of the
//! set has a sense, and a meaning with only the typed language is refused with
//! `no_translations`. After fixture `added-translation-v2` is activated, the detail of
//! the `fixture-no-he` Draft offers its Serbian Cyrillic sense, and confirming it makes
//! the entry `ready`; the other Drafts stay `draft`.
//!
//! Feature 032 T003 (FR-001, AC-US1-001): once the event of the confirmation is
//! delivered, two activations of the first fixture, which no longer holds the confirmed
//! sense, leave the entry loadable with it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::http::routes::vocabulary::{
    KnowledgeVocabulary, OwnerLanguageSet, OwnerLanguageSets, SourceAttribution,
    VOCABULARY_ENTRIES_PATH, VOCABULARY_LOOKUPS_PATH, VocabularyRouteState, vocabulary_routes,
};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use api_runtime::workers::{
    LearningOutboxWorker, NoopOutboxWorkerSignals, OutboxWorkerStop, OutboxWorkerTick,
};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::{Extension, Router};
use http_body_util::BodyExt;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use knowledge::interface::{KnowledgeRuntime, sense_references};
use learning::application::ports::{PortUnavailable, UnitLanguageSetPort};
use learning::domain::learning_unit::{
    LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
};
use learning::interface::{learning_outbox, unit_store};
use lewo_tests::dictionary_source;
use serde_json::{Map, Value, json};
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tower::ServiceExt;

const OWNER: ProductUserId = ProductUserId::from_bytes([0x49; 16]);
const SET_ID: LanguageSetId = LanguageSetId::from_bytes([0x5e; 16]);
const SET_VERSION: u64 = 1;
/// Languages of the set in tag order.
const SET: [&str; 3] = ["en", "ru", "sr-Cyrl"];
/// Fixture files of the first and the second version.
const V1_FILE: &str = "added-translation-v1";
const V2_FILE: &str = "added-translation-v2";

/// English entries of the first fixture with the number of meanings that are saved
/// `ready`, saved `draft`, and refused because only English has a sense, and the
/// languages missing from each Draft.
const V1_ENTRIES: [(&str, [usize; 3], &[&str]); 5] = [
    // "animal" has ru and sr-Cyrl, "A contemptible person." only ru, the mammal gloss none.
    ("dog", [1, 1, 1], &["sr-Cyrl"]),
    // Only the Serbian translations `коњ` and `konj`.
    ("horse", [0, 1, 0], &["ru"]),
    // Only French and Italian translations.
    ("cat", [0, 0, 1], &[]),
    ("fish", [0, 1, 0], &["sr-Cyrl"]),
    (NO_SERBIAN, [0, 1, 0], &["sr-Cyrl"]),
];
/// The entry whose only Serbian translation exists only in the second fixture.
const NO_SERBIAN: &str = "fixture-no-he";
const ADDED: &str = "sr-Cyrl";
const ADDED_FORM: &str = "провера";

#[derive(Debug)]
struct FixedCorrelation;

impl CorrelationIdProvider for FixedCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new("00000000-0000-4000-8000-000000000049".to_owned())
            .expect("fixed correlation")
    }
}

/// `language_profile` port: every owner has the set [`SET`] with native `ru`.
struct Sets;

fn language_set() -> LanguageSetSnapshot {
    let languages = SET.map(|tag| LanguageTag::new(tag).expect("language tag"));
    let version = LanguageSetVersion::new(SET_VERSION).expect("version");
    LanguageSetSnapshot::new(SET_ID, version, languages.to_vec()).expect("language set")
}

#[async_trait]
impl UnitLanguageSetPort for Sets {
    async fn language_set_version(
        &self,
        _owner: ProductUserId,
        id: LanguageSetId,
        version: LanguageSetVersion,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        let set = language_set();
        Ok((set.id() == id && set.version() == version).then_some(set))
    }
}

#[async_trait]
impl OwnerLanguageSets for Sets {
    async fn current(
        &self,
        _owner: ProductUserId,
    ) -> Result<Option<OwnerLanguageSet>, PortUnavailable> {
        Ok(Some(OwnerLanguageSet {
            set: language_set(),
            native_language: LanguageTag::new("ru").expect("language tag"),
        }))
    }
}

/// Pool whose sessions first run `set_role`.
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                sqlx::query(set_role).execute(&mut *connection).await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect pool after {set_role}"))
}

/// Imports and activates the fixture file `version`.
async fn activate_fixture(runtime: &SnapshotImportRuntime, version: &str) -> Result<()> {
    activate_fixture_as(runtime, version, &format!("fixture-{version}")).await
}

/// Imports the fixture file `version` under `label` and activates it.
async fn activate_fixture_as(
    runtime: &SnapshotImportRuntime,
    version: &str,
    label: &str,
) -> Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    let snapshot = fs::read(dir.join(format!("{version}.jsonl.gz")))?;
    let digest = fs::read_to_string(dir.join(format!("{version}.sha256")))?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let label = VersionLabel::parse(label).map_err(|e| anyhow::anyhow!("{e}"))?;
    runtime
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .with_context(|| format!("import fixture {version}"))?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .with_context(|| format!("activate fixture {version}"))?;
    Ok(())
}

/// The vocabulary routes over the runtime role pools, with [`OWNER`] authenticated.
async fn app(db: &IsolatedDatabase) -> Result<Router> {
    let knowledge = role_pool(db, "SET ROLE lewo_knowledge").await?;
    let learning = role_pool(db, "SET ROLE lewo_learning").await?;
    let state = VocabularyRouteState::new(
        Arc::new(Sets),
        Arc::new(KnowledgeVocabulary {
            lookup: dictionary_source::lookup_runtime(knowledge.clone(), None)
                .map_err(|e| anyhow::anyhow!("{e:?}"))?,
            runtime: KnowledgeRuntime::new(knowledge),
        }),
        unit_store(learning),
        BTreeMap::from([(
            "wiktionary-en-wiktextract".to_owned(),
            SourceAttribution {
                source_name: "Wiktionary".to_owned(),
                licence_url: "https://creativecommons.org/licenses/by-sa/4.0/".to_owned(),
                change_notice: "Extracted and normalised by LEWO.".to_owned(),
            },
        )]),
        Arc::new(FixedCorrelation),
    );
    Ok(vocabulary_routes(state).layer(Extension(OWNER)))
}

/// Sends a `POST` of `body`, or a `GET` without one.
async fn send(app: &Router, path: &str, body: Option<&Value>) -> Result<(StatusCode, Value)> {
    let request = match body {
        Some(body) => Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(body)?))?,
        None => Request::get(path).body(Body::empty())?,
    };
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let body = serde_json::from_slice(&bytes).with_context(|| format!("{path}: {status}"))?;
    Ok((status, body))
}

async fn detail(app: &Router, entry_id: &str) -> Result<Value> {
    let path = format!("{VOCABULARY_ENTRIES_PATH}/{entry_id}");
    let (status, body) = send(app, &path, None).await?;
    ensure!(status == StatusCode::OK, "detail: {status} {body}");
    Ok(body)
}

/// Asserts that `entry` is `ready` exactly when every language of the set has a
/// selected sense, and lists the others as missing (AC-US4-001).
fn assert_status_follows_selections(entry: &Value) {
    let missing: Vec<&str> = SET
        .into_iter()
        .filter(|language| entry["selections"].get(language).is_none())
        .collect();
    let status = if missing.is_empty() { "ready" } else { "draft" };
    assert_eq!(entry["status"], status, "{entry}");
    assert_eq!(entry["missingLanguages"], json!(missing), "{entry}");
}

/// Operation id number `n` of this test.
fn operation_id(n: usize) -> String {
    format!("0190a6f0-0000-7000-8000-{n:012}")
}

#[tokio::test]
async fn learning_draft_completion_offers_the_missing_sense_after_v2() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("learning_draft_completion")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let import =
        SnapshotImportRuntime::new(role_pool(&db, "SET ROLE lewo_knowledge_import").await?);
    activate_fixture(&import, V1_FILE).await?;
    let app = app(&db).await?;

    // Scenarios 1 and 2: save every meaning of every v1 entry as the lookup offers it.
    let mut operations = 0;
    let mut drafts: Vec<(&str, String)> = Vec::new();
    for (form, expected, missing) in V1_ENTRIES {
        let request = json!({"language": "en", "form": form});
        let (status, found) = send(&app, VOCABULARY_LOOKUPS_PATH, Some(&request)).await?;
        ensure!(status == StatusCode::OK, "lookup {form}: {status} {found}");
        let mut outcomes = [0; 3];
        for meaning in found["meanings"].as_array().context("meanings")? {
            let mut selections: Map<String, Value> = meaning["preselected"]
                .as_object()
                .context("preselected")?
                .clone();
            selections.insert("en".to_owned(), meaning["typed"]["senseId"].clone());
            operations += 1;
            let create = json!({
                "operationId": operation_id(operations),
                "languageSetVersion": SET_VERSION,
                "typedLanguage": "en",
                "conceptId": meaning["conceptId"],
                "selections": selections,
            });
            let (status, entry) = send(&app, VOCABULARY_ENTRIES_PATH, Some(&create)).await?;
            if selections.len() == 1 {
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{form}: {entry}");
                assert_eq!(entry["code"], "no_translations", "{form}: {entry}");
                outcomes[2] += 1;
                continue;
            }
            assert_eq!(status, StatusCode::CREATED, "{form}: {entry}");
            assert_status_follows_selections(&entry);
            if entry["status"] == "ready" {
                outcomes[0] += 1;
                continue;
            }
            assert_eq!(entry["missingLanguages"], json!(missing), "{form}: {entry}");
            outcomes[1] += 1;
            let entry_id = entry["entryId"].as_str().context("entryId")?.to_owned();
            drafts.push((form, entry_id));
        }
        assert_eq!(
            outcomes, expected,
            "ready, draft, refused of {form}: {found}"
        );
    }

    // While the first version is active no Draft is offered a missing sense.
    for (form, entry_id) in &drafts {
        let entry = detail(&app, entry_id).await?;
        assert_status_follows_selections(&entry);
        assert_eq!(entry["availableForMissing"], json!({}), "{form}: {entry}");
    }

    // Scenario 3: the second version supplies the sr-Cyrl sense of `fixture-no-he` only.
    activate_fixture(&import, V2_FILE).await?;
    let mut completed = 0;
    for (form, entry_id) in &drafts {
        let entry = detail(&app, entry_id).await?;
        // An offered sense is not selected, so the entry stays Draft until confirmed.
        assert_status_follows_selections(&entry);
        assert_eq!(entry["status"], "draft", "{form}: {entry}");
        if *form != NO_SERBIAN {
            assert_eq!(entry["availableForMissing"], json!({}), "{form}: {entry}");
            continue;
        }
        assert_eq!(entry["missingLanguages"], json!([ADDED]), "{entry}");
        let offered = entry["availableForMissing"][ADDED]
            .as_array()
            .with_context(|| format!("no {ADDED} sense offered: {entry}"))?;
        assert_eq!(offered.len(), 1, "{entry}");
        assert_eq!(offered[0]["displayForm"], ADDED_FORM, "{entry}");

        operations += 1;
        let confirm = json!({
            "operationId": operation_id(operations),
            "language": ADDED,
            "senseId": offered[0]["senseId"],
        });
        let path = format!("{VOCABULARY_ENTRIES_PATH}/{entry_id}/selections");
        let (status, confirmed) = send(&app, &path, Some(&confirm)).await?;
        assert_eq!(status, StatusCode::OK, "{confirmed}");
        assert_status_follows_selections(&confirmed);
        assert_eq!(confirmed["status"], "ready", "{confirmed}");
        assert_eq!(confirmed["selections"][ADDED], offered[0], "{confirmed}");

        // A retry of the same operation answers the same result (FR-019).
        let retried = send(&app, &path, Some(&confirm)).await?;
        assert_eq!(retried, (StatusCode::OK, confirmed.clone()));

        // The stored entry is Ready with the confirmed sense.
        let stored = detail(&app, entry_id).await?;
        assert_status_follows_selections(&stored);
        assert_eq!(stored["status"], "ready", "{stored}");
        assert_eq!(stored["selections"], confirmed["selections"], "{stored}");
        assert_eq!(stored["availableForMissing"], json!({}), "{stored}");
        completed += 1;
    }
    assert_eq!(completed, 1, "only {NO_SERBIAN} is completed by v2");
    Ok(())
}

/// 032 FR-001, AC-US1-001: the sense confirmed for a Draft reaches `knowledge` as a
/// reference of the unit, so two later versions without it keep it for the entry.
#[tokio::test]
async fn learning_draft_completion_keeps_a_confirmed_sense_after_two_versions_without_it()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("learning_confirmed_sense_kept")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let import =
        SnapshotImportRuntime::new(role_pool(&db, "SET ROLE lewo_knowledge_import").await?);
    activate_fixture(&import, V1_FILE).await?;
    let app = app(&db).await?;
    let worker = LearningOutboxWorker::new(
        learning_outbox(role_pool(&db, "SET ROLE lewo_learning").await?),
        sense_references(role_pool(&db, "SET ROLE lewo_knowledge").await?),
        Arc::new(NoopOutboxWorkerSignals),
        Duration::ZERO,
    );
    let deliver = || async {
        let mut delivered = 0;
        while worker.tick(&OutboxWorkerStop::new()).await == OutboxWorkerTick::Delivered {
            delivered += 1;
        }
        delivered
    };

    // Save the `fixture-no-he` Draft, then confirm its sr-Cyrl sense offered by v2.
    let request = json!({"language": "en", "form": NO_SERBIAN});
    let (status, found) = send(&app, VOCABULARY_LOOKUPS_PATH, Some(&request)).await?;
    ensure!(status == StatusCode::OK, "lookup: {status} {found}");
    let meaning = &found["meanings"][0];
    let mut selections = meaning["preselected"]
        .as_object()
        .context("preselected")?
        .clone();
    selections.insert("en".to_owned(), meaning["typed"]["senseId"].clone());
    let create = json!({
        "operationId": operation_id(1),
        "languageSetVersion": SET_VERSION,
        "typedLanguage": "en",
        "conceptId": meaning["conceptId"],
        "selections": selections,
    });
    let (status, entry) = send(&app, VOCABULARY_ENTRIES_PATH, Some(&create)).await?;
    assert_eq!(status, StatusCode::CREATED, "{entry}");
    assert_eq!(entry["missingLanguages"], json!([ADDED]), "{entry}");
    let entry_id = entry["entryId"].as_str().context("entryId")?.to_owned();
    activate_fixture(&import, V2_FILE).await?;
    let offered = detail(&app, &entry_id).await?["availableForMissing"][ADDED][0].clone();
    let confirm = json!({
        "operationId": operation_id(2),
        "language": ADDED,
        "senseId": offered["senseId"],
    });
    let path = format!("{VOCABULARY_ENTRIES_PATH}/{entry_id}/selections");
    let (status, confirmed) = send(&app, &path, Some(&confirm)).await?;
    assert_eq!(status, StatusCode::OK, "{confirmed}");
    assert_eq!(confirmed["selections"][ADDED], offered, "{confirmed}");
    assert_eq!(deliver().await, 2, "the created and the confirmed event");

    // The first version withdraws the sense; the next one deletes unreferenced ones.
    activate_fixture_as(&import, V1_FILE, "fixture-v1-again").await?;
    activate_fixture_as(&import, V1_FILE, "fixture-v1-third").await?;
    let stored = detail(&app, &entry_id).await?;
    assert_status_follows_selections(&stored);
    assert_eq!(stored["status"], "ready", "{stored}");
    assert_eq!(
        stored["selections"][ADDED]["senseId"], offered["senseId"],
        "{stored}"
    );
    Ok(())
}
