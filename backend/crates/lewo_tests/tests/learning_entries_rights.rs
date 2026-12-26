//! Feature 018 owner list, isolation and data rights over PostgreSQL (T055, AC-US3-001,
//! AC-US3-002, SC-004, FR-007..FR-009, FR-021, FR-022).
//!
//! The vocabulary routes run over the real `knowledge` and `learning` adapters as the
//! runtime roles, with an in-test `language_profile` port. One owner saves 120 entries
//! and another 5 of the same Concepts. The list pages each entry once, newest first,
//! while 10 more are saved; the other owner reaches none of them. Deleting the 10 and
//! then contributing the owner's deletion leaves no `learning` row that names the owner
//! and an unchanged knowledge digest. After each step the delivery worker brings
//! `knowledge.sense_references` in line with the stored selections.
//!
//! Feature 032 T002 (FR-003, AC-US1-002): a `LearningUnitSenseConfirmedV1` event inserted
//! into the outbox reaches `knowledge`, and the deleted event of its unit waits for it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::http::routes::vocabulary::{
    KnowledgeVocabulary, OPERATION_ID_HEADER, OwnerLanguageSet, OwnerLanguageSets,
    SourceAttribution, VOCABULARY_ENTRIES_PATH, VocabularyRouteState, vocabulary_routes,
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
use learning::application::deletion_contribution::LearningDeletionContribution;
use learning::application::ports::{PortUnavailable, UnitLanguageSetPort};
use learning::domain::learning_unit::{
    LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
};
use learning::interface::deletion::deletion_contribution;
use learning::interface::export::export_contribution;
use learning::interface::{learning_outbox, unit_store};
use lewo_tests::dictionary_source;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tower::ServiceExt;

const OWNER: ProductUserId = ProductUserId::from_bytes([0xaa; 16]);
const OTHER: ProductUserId = ProductUserId::from_bytes([0xbb; 16]);
/// Entries of [`OWNER`] before paging, saved between two pages, and of [`OTHER`].
const ENTRIES: usize = 120;
const ADDED: usize = 10;
const OTHER_ENTRIES: usize = 5;
const SET_VERSION: u64 = 1;

/// Kinds of the readable identifiers built by [`uuid`]; [`SEED_SQL`] uses 1 to 5.
const CONCEPT: u8 = 1;
const SENSE_EN: u8 = 2;
const SENSE_RU: u8 = 3;
const OWNER_SAVE: u8 = 6;
const OTHER_SAVE: u8 = 7;
const DELETE: u8 = 8;
const UNKNOWN: u8 = 9;
/// Unit and events that a test inserts straight into the outbox.
const INSERTED: u8 = 0;

fn uuid(kind: u8, n: usize) -> String {
    format!("0190f5d2-0000-7000-800{kind}-{n:012}")
}

/// Concepts `1..=$1`, each with an `en` and a `ru` sense confirmed by the active version.
const SEED_SQL: [&str; 4] = [
    "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
     SELECT format('0190f5d2-0000-7000-8001-%s', lpad(n::text, 12, '0'))::uuid,
            'wiktionary-en-wiktextract', 'rights|noun|' || n, 'candidate'
       FROM generate_series(1, $1::int) AS n",
    "INSERT INTO knowledge.lexemes (lexeme_id, lang, normalized_form, subject_type,
         lexical_category, display_form)
     SELECT format('0190f5d2-0000-7000-800%s-%s', l.kind, lpad(n::text, 12, '0'))::uuid,
            l.lang, l.form || n, 'word', 'noun', l.form || n
       FROM generate_series(1, $1::int) AS n,
            (VALUES (4, 'en', 'rights'), (5, 'ru', 'право')) AS l(kind, lang, form)",
    "INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
     SELECT format('0190f5d2-0000-7000-800%s-%s', k.sense, lpad(n::text, 12, '0'))::uuid,
            format('0190f5d2-0000-7000-800%s-%s', k.lexeme, lpad(n::text, 12, '0'))::uuid,
            format('0190f5d2-0000-7000-8001-%s', lpad(n::text, 12, '0'))::uuid,
            'meaning ' || n, 'candidate'
       FROM generate_series(1, $1::int) AS n, (VALUES (2, 4), (3, 5)) AS k(sense, lexeme)",
    "INSERT INTO knowledge.provenance_entries (record_kind, record_id, source_id,
         declaration_version, source_version_id, licence_spdx, attribution_url,
         retrieved_at, normalization_rule_version, mapping_rule_version,
         combining_rule_version)
     SELECT 'sense', format('0190f5d2-0000-7000-800%s-%s', kind, lpad(n::text, 12, '0'))::uuid,
            v.source_id, v.declaration_version, v.source_version_id, 'CC-BY-SA-4.0',
            'https://en.wiktionary.org/wiki/rights', now(), 'lexeme-normalization/2',
            'wiktextract-mapping/3', 'knowledge-combining/1'
       FROM generate_series(1, $1::int) AS n, generate_series(2, 3) AS kind,
            knowledge.source_versions AS v
      WHERE v.status = 'active'",
];

/// Text dump of one table, rows in a fixed order.
macro_rules! dump_sql {
    ($table:literal) => {
        concat!(
            "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM ",
            $table,
            " AS t"
        )
    };
}

/// Every `knowledge` table except the two that follow `learning` events by design:
/// `sense_references` and `inbox_processed_events` (research R8).
const KNOWLEDGE_TABLES: [&str; 10] = [
    dump_sql!("knowledge.source_declarations"),
    dump_sql!("knowledge.source_versions"),
    dump_sql!("knowledge.l0_entry_senses"),
    dump_sql!("knowledge.l0_translations"),
    dump_sql!("knowledge.lookup_records"),
    dump_sql!("knowledge.source_quota_ledger"),
    dump_sql!("knowledge.lexemes"),
    dump_sql!("knowledge.concepts"),
    dump_sql!("knowledge.senses"),
    dump_sql!("knowledge.provenance_entries"),
];

/// SHA-256 over the content of [`KNOWLEDGE_TABLES`].
async fn knowledge_digest(admin: &PgPool) -> Result<String> {
    let mut hasher = Sha256::new();
    for sql in KNOWLEDGE_TABLES {
        let text: String = sqlx::query_scalar(sql).fetch_one(admin).await?;
        hasher.update(sql);
        hasher.update(text);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Rows of any `learning` table that contain the identifier of `owner` in any column.
async fn rows_naming(admin: &PgPool, owner: ProductUserId) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM (
             SELECT t::text FROM learning.learning_units AS t
             UNION ALL SELECT t::text FROM learning.unit_selections AS t
             UNION ALL SELECT t::text FROM learning.vocabulary_operations AS t
             UNION ALL SELECT t::text FROM learning.learning_audit_records AS t
             UNION ALL SELECT t::text FROM learning.learning_outbox AS t
         ) AS stored(line)
         WHERE strpos(replace(line, '-', ''), $1) > 0",
    )
    .bind(hex::encode(owner.as_bytes()))
    .fetch_one(admin)
    .await?)
}

/// Delivers every outbox event with the real worker, then checks that the sense
/// references are exactly the stored selections. Returns the number of events.
async fn deliver(worker: &LearningOutboxWorker, admin: &PgPool, units: usize) -> Result<usize> {
    let mut delivered = 0;
    loop {
        match worker.tick(&OutboxWorkerStop::new()).await {
            OutboxWorkerTick::Delivered => delivered += 1,
            OutboxWorkerTick::Idle => break,
            other => bail!("unexpected tick after {delivered} events: {other:?}"),
        }
    }
    let references: Vec<(String, String)> = sqlx::query_as(
        "SELECT sense_id::text, unit_id::text FROM knowledge.sense_references ORDER BY 1, 2",
    )
    .fetch_all(admin)
    .await?;
    let selections: Vec<(String, String)> = sqlx::query_as(
        "SELECT sense_id::text, unit_id::text FROM learning.unit_selections ORDER BY 1, 2",
    )
    .fetch_all(admin)
    .await?;
    assert_eq!(references, selections, "references follow the stored units");
    assert_eq!(references.len(), units * 2, "an en and a ru sense per unit");
    Ok(delivered)
}

#[derive(Debug)]
struct FixedCorrelation;

impl CorrelationIdProvider for FixedCorrelation {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new("00000000-0000-4000-8000-000000000055".to_owned())
            .expect("fixed correlation")
    }
}

/// `language_profile` port: every owner has the set {en, ru} with native `ru`.
struct Sets;

fn tag(value: &str) -> LanguageTag {
    LanguageTag::new(value).expect("language tag")
}

fn language_set() -> LanguageSetSnapshot {
    LanguageSetSnapshot::new(
        LanguageSetId::from_bytes([0x5e; 16]),
        LanguageSetVersion::new(SET_VERSION).expect("version"),
        vec![tag("en"), tag("ru")],
    )
    .expect("language set")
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
            native_language: tag("ru"),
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

/// Activates fixture v1 and adds [`SEED_SQL`] for every saved Concept.
async fn seed_knowledge(db: &IsolatedDatabase, admin: &PgPool) -> Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    let snapshot = fs::read(dir.join("v1.jsonl.gz"))?;
    let digest = fs::read_to_string(dir.join("v1.sha256"))?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let label = VersionLabel::parse("fixture-v1").map_err(|e| anyhow::anyhow!("{e}"))?;
    let import = SnapshotImportRuntime::new(role_pool(db, "SET ROLE lewo_knowledge_import").await?);
    import
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .context("import fixture v1")?;
    import
        .activate_wiktextract(&label, std::io::sink())
        .await
        .context("activate fixture v1")?;
    for sql in SEED_SQL {
        sqlx::query(sql)
            .bind(i32::try_from(ENTRIES + ADDED)?)
            .execute(admin)
            .await
            .context("seed knowledge")?;
    }
    Ok(())
}

/// The vocabulary routes with one authenticated owner.
struct Client(Router);

impl Client {
    async fn send(&self, request: Request<Body>) -> Result<(StatusCode, Value)> {
        let response = self.0.clone().oneshot(request).await?;
        let status = response.status();
        let bytes = response.into_body().collect().await?.to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)?
        };
        Ok((status, body))
    }

    async fn get(&self, path: &str) -> Result<(StatusCode, Value)> {
        self.send(Request::get(path).body(Body::empty())?).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<(StatusCode, Value)> {
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(body)?))?;
        self.send(request).await
    }

    async fn delete(&self, entry_id: &str, operation_id: &str) -> Result<(StatusCode, Value)> {
        let request = Request::delete(entry_path(entry_id))
            .header(OPERATION_ID_HEADER, operation_id)
            .body(Body::empty())?;
        self.send(request).await
    }

    /// Saves Concept `n` and returns the id of the new entry.
    async fn save(&self, n: usize, operation_id: &str) -> Result<String> {
        let body = json!({
            "operationId": operation_id,
            "languageSetVersion": SET_VERSION,
            "typedLanguage": "en",
            "conceptId": uuid(CONCEPT, n),
            "selections": {"en": uuid(SENSE_EN, n), "ru": uuid(SENSE_RU, n)},
        });
        let (status, entry) = self.post(VOCABULARY_ENTRIES_PATH, &body).await?;
        ensure!(status == StatusCode::CREATED, "save {n}: {status} {entry}");
        Ok(entry["entryId"].as_str().context("entryId")?.to_owned())
    }

    /// Entry ids of one page and the cursor of the next one.
    async fn page(&self, cursor: Option<&str>) -> Result<(Vec<String>, Option<String>)> {
        let query = cursor.map_or_else(String::new, |cursor| format!("?cursor={cursor}"));
        let (status, page) = self
            .get(&format!("{VOCABULARY_ENTRIES_PATH}{query}"))
            .await?;
        ensure!(status == StatusCode::OK, "list: {status} {page}");
        let ids = page["entries"]
            .as_array()
            .context("entries")?
            .iter()
            .map(|entry| Ok(entry["entryId"].as_str().context("entryId")?.to_owned()))
            .collect::<Result<_>>()?;
        Ok((ids, page["nextCursor"].as_str().map(str::to_owned)))
    }
}

fn entry_path(entry_id: &str) -> String {
    format!("{VOCABULARY_ENTRIES_PATH}/{entry_id}")
}

fn route_state(knowledge: PgPool, learning: PgPool) -> Result<VocabularyRouteState> {
    Ok(VocabularyRouteState::new(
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
    ))
}

/// Each request of `client` on `entry_id` answers exactly as on an unknown entry (FR-009).
async fn assert_unreachable(client: &Client, entry_id: &str) -> Result<()> {
    let unknown = uuid(UNKNOWN, 1);
    let confirm = json!({
        "operationId": uuid(UNKNOWN, 2),
        "language": "ru",
        "senseId": uuid(SENSE_RU, 1),
    });
    let mut replies = Vec::new();
    for id in [entry_id, unknown.as_str()] {
        let selections = format!("{}/selections", entry_path(id));
        replies.push([
            client.get(&entry_path(id)).await?,
            client.delete(id, &uuid(UNKNOWN, 3)).await?,
            client.post(&selections, &confirm).await?,
        ]);
    }
    assert_eq!(replies[0], replies[1], "same as a non-existent entry");
    for (status, body) in &replies[0] {
        assert_eq!(*status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["code"], "not_found", "{body}");
    }
    Ok(())
}

#[tokio::test]
async fn learning_entries_rights_page_isolate_export_and_delete() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("learning_entries_rights")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let admin = db.connect_pool().await?;
    seed_knowledge(&db, &admin).await?;
    let knowledge = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let learning = role_pool(&db, "SET ROLE lewo_learning").await?;
    let state = route_state(knowledge.clone(), learning.clone())?;
    let owner = Client(vocabulary_routes(state.clone()).layer(Extension(OWNER)));
    let other = Client(vocabulary_routes(state).layer(Extension(OTHER)));
    let worker = LearningOutboxWorker::new(
        learning_outbox(learning.clone()),
        sense_references(knowledge),
        Arc::new(NoopOutboxWorkerSignals),
        Duration::ZERO,
    );

    // Both owners save Concepts 1 to 5, so their units share senses. Newest first.
    let mut other_ids = Vec::new();
    for n in 1..=OTHER_ENTRIES {
        other_ids.insert(0, other.save(n, &uuid(OTHER_SAVE, n)).await?);
    }
    let mut owner_ids = Vec::new();
    for n in 1..=ENTRIES {
        owner_ids.insert(0, owner.save(n, &uuid(OWNER_SAVE, n)).await?);
    }
    let units = ENTRIES + OTHER_ENTRIES;
    assert_eq!(deliver(&worker, &admin, units).await?, units);
    let digest = knowledge_digest(&admin).await?;

    // AC-US3-001: 10 entries saved after the first page neither repeat nor hide any.
    let (mut listed, mut cursor) = owner.page(None).await?;
    let first_cursor = cursor.clone().context("first page has a cursor")?;
    let mut sizes = vec![listed.len()];
    let mut added = Vec::new();
    for n in ENTRIES + 1..=ENTRIES + ADDED {
        added.insert(0, owner.save(n, &uuid(OWNER_SAVE, n)).await?);
    }
    while let Some(next) = cursor {
        let (ids, following) = owner.page(Some(&next)).await?;
        sizes.push(ids.len());
        listed.extend(ids);
        cursor = following;
    }
    assert_eq!(sizes, [50, 50, 20]);
    assert_eq!(listed, owner_ids, "each entry once, newest first");
    assert_eq!(owner.page(None).await?.0[..ADDED], added);

    // FR-009: the other owner sees only their own entries, even with a foreign cursor.
    assert_eq!(other.page(None).await?, (other_ids.clone(), None));
    let foreign_cursor = other.page(Some(&first_cursor)).await?;
    assert_eq!(foreign_cursor, (other_ids.clone(), None));
    assert_unreachable(&other, &owner_ids[0]).await?;
    assert_eq!(
        owner.get(&entry_path(&owner_ids[0])).await?.0,
        StatusCode::OK
    );

    // AC-US3-002: deleting the 10 added entries, retries included, keeps the digest.
    for (n, entry_id) in added.iter().enumerate() {
        for _ in 0..2 {
            let reply = owner.delete(entry_id, &uuid(DELETE, n)).await?;
            assert_eq!(reply, (StatusCode::NO_CONTENT, Value::Null));
        }
        let (status, _) = owner.get(&entry_path(entry_id)).await?;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(owner.page(None).await?.0, owner_ids[..50]);
    assert_eq!(deliver(&worker, &admin, units).await?, ADDED * 2);
    assert_eq!(knowledge_digest(&admin).await?, digest);

    // FR-022: the export holds exactly the owner's 120 entries with their selections.
    let export = export_contribution(learning.clone())
        .contribute(OWNER)
        .await?;
    assert_eq!(export.product_user_id, OWNER);
    assert_eq!(export.units.len(), ENTRIES);
    for (i, unit) in export.units.iter().enumerate() {
        let n = ENTRIES - i;
        let plain = |id: String| id.replace('-', "");
        assert_eq!(
            hex::encode(unit.unit_id.as_bytes()),
            plain(owner_ids[i].clone())
        );
        assert_eq!(
            hex::encode(unit.concept_id.as_bytes()),
            plain(uuid(CONCEPT, n))
        );
        let selections: Vec<(&str, String)> = unit
            .selections
            .iter()
            .map(|(language, sense)| (language.as_str(), hex::encode(sense.as_bytes())))
            .collect();
        let expected = [
            ("en", plain(uuid(SENSE_EN, n))),
            ("ru", plain(uuid(SENSE_RU, n))),
        ];
        assert_eq!(selections, expected);
    }

    // SC-004: nothing in `learning` names the owner after the deletion contribution.
    let mutations = ENTRIES + ADDED * 2;
    let other_rows = i64::try_from(OTHER_ENTRIES * 3)?;
    let owner_rows = i64::try_from(ENTRIES + mutations * 2)?;
    assert_eq!(rows_naming(&admin, OWNER).await?, owner_rows);
    let deletion = deletion_contribution(learning.clone());
    assert_eq!(
        deletion.contribute(OWNER).await?,
        LearningDeletionContribution {
            deleted_units: u64::try_from(ENTRIES)?,
            deleted_operations: u64::try_from(mutations)?,
            unlinked_audit_records: u64::try_from(mutations)?,
        }
    );
    assert_eq!(rows_naming(&admin, OWNER).await?, 0);
    assert_eq!(owner.page(None).await?, (Vec::new(), None));
    assert_eq!(deliver(&worker, &admin, OTHER_ENTRIES).await?, ENTRIES);
    assert_eq!(knowledge_digest(&admin).await?, digest);

    // The other owner keeps every unit, operation and audit record.
    assert_eq!(rows_naming(&admin, OTHER).await?, other_rows);
    assert_eq!(other.page(None).await?, (other_ids, None));

    learning.close().await;
    admin.close().await;
    db.cleanup().await
}

/// One event of the unit in its payload, available `$4` seconds from now.
const INSERT_EVENT_SQL: &str = "\
INSERT INTO learning.learning_outbox (event_id, event_type, event_version, unit_id,
    occurred_at, payload, available_at, attempt_count)
VALUES ($1::uuid, $2, 1, ($3::jsonb ->> 'unit_id')::uuid, now(), $3::jsonb,
    now() + $4::int * interval '1 second', 0)";

#[tokio::test]
async fn learning_outbox_delivers_a_confirmed_sense_before_the_deleted_unit() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("learning_outbox_confirmed")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let admin = db.connect_pool().await?;
    let knowledge = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let learning = role_pool(&db, "SET ROLE lewo_learning").await?;
    let outbox = learning_outbox(learning.clone());
    let worker = LearningOutboxWorker::new(
        outbox.clone(),
        sense_references(knowledge),
        Arc::new(NoopOutboxWorkerSignals),
        Duration::ZERO,
    );
    let (unit, sense) = (uuid(INSERTED, 1), uuid(SENSE_RU, 1));
    let insert = |event: usize, event_type: &'static str, payload: Value, available_in: i32| {
        let admin = admin.clone();
        async move {
            sqlx::query(INSERT_EVENT_SQL)
                .bind(uuid(INSERTED, event))
                .bind(event_type)
                .bind(payload)
                .bind(available_in)
                .execute(&admin)
                .await
                .with_context(|| format!("insert {event_type}"))
        }
    };
    let references = || async {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT sense_id::text, unit_id::text FROM knowledge.sense_references ORDER BY 1, 2",
        )
        .fetch_all(&admin)
        .await?;
        anyhow::Ok(rows)
    };

    // The deleted event is available first; the confirmed event only in an hour.
    let deleted = json!({"unit_id": unit, "sense_ids": [sense]});
    insert(2, "LearningUnitDeletedV1", deleted, -60).await?;
    let confirmed = json!({"unit_id": unit, "sense_id": sense});
    insert(3, "LearningUnitSenseConfirmedV1", confirmed, 3600).await?;
    let claimed = outbox
        .claim()
        .await
        .map_err(|e| anyhow::anyhow!("claim: {e:?}"))?;
    assert_eq!(
        claimed, None,
        "the deleted event waits for the confirmed one"
    );

    // Once available, the confirmed event is delivered before the deleted event.
    sqlx::query(
        "UPDATE learning.learning_outbox SET available_at = now() - interval '30 seconds'
          WHERE event_type = 'LearningUnitSenseConfirmedV1'",
    )
    .execute(&admin)
    .await?;
    let stop = OutboxWorkerStop::new();
    assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
    assert_eq!(references().await?, [(sense.clone(), unit.clone())]);
    assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
    assert_eq!(references().await?, []);
    assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Idle);

    learning.close().await;
    admin.close().await;
    db.cleanup().await
}
