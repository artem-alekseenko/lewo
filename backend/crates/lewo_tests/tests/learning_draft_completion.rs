//! Feature 018 Draft completion over PostgreSQL (T049, AC-US4-001, US4 scenarios 1–3).
//!
//! The vocabulary routes run over the real `knowledge` and `learning` adapters as the
//! runtime roles, with an in-test `language_profile` port for the set en, he, ru. On
//! fixture v1 every meaning of every English entry is saved with the senses the lookup
//! offers: the entry is `ready` exactly when each language of the set has a sense, and
//! a meaning with only the typed language is refused with `no_translations`. After
//! fixture v2 is activated, the detail of the `fixture-no-he` Draft offers its Hebrew
//! sense, and confirming it makes the entry `ready`; the other Drafts stay `draft`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::http::routes::vocabulary::{
    KnowledgeVocabulary, OwnerLanguageSet, OwnerLanguageSets, SourceAttribution,
    VOCABULARY_ENTRIES_PATH, VOCABULARY_LOOKUPS_PATH, VocabularyRouteState, vocabulary_routes,
};
use api_runtime::http::{CorrelationIdProvider, RequestCorrelationId};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::{Extension, Router};
use http_body_util::BodyExt;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use knowledge::interface::{KnowledgeLookupRuntime, KnowledgeRuntime};
use learning::application::ports::{PortUnavailable, UnitLanguageSetPort};
use learning::domain::learning_unit::{
    LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
};
use learning::interface::unit_store;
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
const SET: [&str; 3] = ["en", "he", "ru"];

/// English entries of fixture v1 with the number of meanings that are saved `ready`,
/// saved `draft`, and refused because only English has a sense.
const V1_ENTRIES: [(&str, [usize; 3]); 5] = [
    // "animal" has he and ru, "A contemptible person." only ru, the mammal gloss none.
    ("dog", [1, 1, 1]),
    ("horse", [0, 0, 1]),
    ("cat", [0, 0, 1]),
    ("fish", [0, 1, 0]),
    (NO_HE, [0, 1, 0]),
];
/// The entry whose Hebrew translation exists only in fixture v2.
const NO_HE: &str = "fixture-no-he";
const NO_HE_HEBREW: &str = "בְּדִיקָה";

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

/// Imports and activates the fixture `version` (`v1` or `v2`).
async fn activate_fixture(runtime: &SnapshotImportRuntime, version: &str) -> Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    let snapshot = fs::read(dir.join(format!("{version}.jsonl.gz")))?;
    let digest = fs::read_to_string(dir.join(format!("{version}.sha256")))?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let label =
        VersionLabel::parse(&format!("fixture-{version}")).map_err(|e| anyhow::anyhow!("{e}"))?;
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
            lookup: KnowledgeLookupRuntime::new(knowledge.clone(), None)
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
    activate_fixture(&import, "v1").await?;
    let app = app(&db).await?;

    // Scenarios 1 and 2: save every meaning of every v1 entry as the lookup offers it.
    let mut operations = 0;
    let mut drafts: Vec<(&str, String)> = Vec::new();
    for (form, expected) in V1_ENTRIES {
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
            assert_eq!(entry["missingLanguages"], json!(["he"]), "{form}: {entry}");
            outcomes[1] += 1;
            let entry_id = entry["entryId"].as_str().context("entryId")?.to_owned();
            drafts.push((form, entry_id));
        }
        assert_eq!(
            outcomes, expected,
            "ready, draft, refused of {form}: {found}"
        );
    }

    // While v1 is active no Draft is offered a Hebrew sense.
    for (form, entry_id) in &drafts {
        let entry = detail(&app, entry_id).await?;
        assert_status_follows_selections(&entry);
        assert_eq!(entry["availableForMissing"], json!({}), "{form}: {entry}");
    }

    // Scenario 3: v2 supplies the Hebrew sense of `fixture-no-he` only.
    activate_fixture(&import, "v2").await?;
    let mut completed = 0;
    for (form, entry_id) in &drafts {
        let entry = detail(&app, entry_id).await?;
        // An offered sense is not selected, so the entry stays Draft until confirmed.
        assert_status_follows_selections(&entry);
        assert_eq!(entry["status"], "draft", "{form}: {entry}");
        if *form != NO_HE {
            assert_eq!(entry["availableForMissing"], json!({}), "{form}: {entry}");
            continue;
        }
        let offered = entry["availableForMissing"]["he"]
            .as_array()
            .with_context(|| format!("no Hebrew sense offered: {entry}"))?;
        assert_eq!(offered.len(), 1, "{entry}");
        assert_eq!(offered[0]["displayForm"], NO_HE_HEBREW, "{entry}");

        operations += 1;
        let confirm = json!({
            "operationId": operation_id(operations),
            "language": "he",
            "senseId": offered[0]["senseId"],
        });
        let path = format!("{VOCABULARY_ENTRIES_PATH}/{entry_id}/selections");
        let (status, confirmed) = send(&app, &path, Some(&confirm)).await?;
        assert_eq!(status, StatusCode::OK, "{confirmed}");
        assert_status_follows_selections(&confirmed);
        assert_eq!(confirmed["status"], "ready", "{confirmed}");
        assert_eq!(confirmed["selections"]["he"], offered[0], "{confirmed}");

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
    assert_eq!(completed, 1, "only {NO_HE} is completed by v2");
    Ok(())
}
