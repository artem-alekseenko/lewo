//! Feature 018 revalidation and knowledge retention (T060, AC-US5-001, FM-012, FR-014,
//! FR-016).
//!
//! Activation also fills the search key of every lexeme (feature 020 FR-004, FM-005)
//! and moves the derivation mark of a sense between derived and listed (020 FR-008).
//!
//! Fixture v2 edits the gloss of `cat`, drops `fish` and adds a Hebrew translation to
//! `fixture-no-he`; `dog` is the same in both versions. Lookups request only `ru`,
//! `sr-Cyrl` and `sr-Latn`, so a test that needs a translation added by the second
//! version imports the pair `added-translation`: the same lines, where v2 also gives
//! `fixture-no-he` its only Serbian translation. An edited gloss is followed through an
//! equal translation, and mapping rule 6 drops the French and Italian ones of `cat`, so
//! the test of every record outcome imports the pair `edited-gloss`: the lines of
//! `added-translation`, where `cat` also has the Russian `кошка` in both versions.
//! Import and activation run as
//! `lewo_knowledge_import`, lookups and retention as `lewo_knowledge`.
//!
//! Retention compares stored times with PostgreSQL `now()`. The tests control that
//! clock by moving every stored time into the past ([`Harness::advance_days`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::activate_version::{Activation, ActivationError, ActivationStoreError};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::application::references::{
    InboundEventId, ReferencingUnitId, UnitChange, UnitEvent, UnitEventDelivery,
};
use knowledge::application::retention::{RetentionOutcome, run_retention};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::normalization::lookup_key;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use knowledge::interface::{KnowledgeLookupRuntime, retention_store, sense_references};
use lewo_tests::dictionary_source;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::task::JoinHandle;

const V1: &str = "fixture-v1";
const V2: &str = "fixture-v2";
/// Fixture files of the first and the second version.
type Pair = [&'static str; 2];
const SHARED: Pair = ["v1", "v2"];
/// The shared pair where v2 adds the Serbian translation of `fixture-no-he`.
const ADDED_TRANSLATION: Pair = ["added-translation-v1", "added-translation-v2"];
/// The pair `added-translation` where `cat` also has a Russian translation.
const EDITED_GLOSS: Pair = ["edited-gloss-v1", "edited-gloss-v2"];
const V1_CAT_GLOSS: &str = "A small domesticated feline.";
const V2_CAT_GLOSS: &str = "A small domesticated carnivorous feline.";
const RETENTION_BATCH: u32 = 100;
const BLOCKED_TIMEOUT: Duration = Duration::from_secs(20);

/// Every L2 record with its provenance. The word is the English headword of the
/// record's concept, which is the first part of the concept key.
const RECORDS_SQL: &str = "\
SELECT r.kind, r.id::text, r.word, r.content, r.status, v.version_label,
       (extract(epoch FROM p.retrieved_at) * 1000000)::bigint
FROM (
    SELECT 'concept' AS kind, c.concept_id AS id, split_part(c.concept_key, chr(31), 1) AS word,
           c.concept_key AS content, c.status AS status
    FROM knowledge.concepts AS c
    UNION ALL
    SELECT 'sense', s.sense_id, split_part(c.concept_key, chr(31), 1), s.gloss, s.status
    FROM knowledge.senses AS s
    JOIN knowledge.concepts AS c ON c.concept_id = s.concept_id
    UNION ALL
    SELECT DISTINCT ON (l.lexeme_id) 'lexeme', l.lexeme_id,
           split_part(c.concept_key, chr(31), 1), l.display_form, ''
    FROM knowledge.lexemes AS l
    LEFT JOIN knowledge.senses AS s ON s.lexeme_id = l.lexeme_id
    LEFT JOIN knowledge.concepts AS c ON c.concept_id = s.concept_id
) AS r
LEFT JOIN knowledge.provenance_entries AS p ON p.record_kind = r.kind AND p.record_id = r.id
LEFT JOIN knowledge.source_versions AS v ON v.source_version_id = p.source_version_id";

/// Every sense of `dog` with its lexeme and the derivation of its provenance.
const DOG_DERIVATIONS_SQL: &str = "\
SELECT s.sense_id::text, l.lang, l.normalized_form, p.derivation, p.derived_from,
       (extract(epoch FROM p.retrieved_at) * 1000000)::bigint
FROM knowledge.senses AS s
JOIN knowledge.concepts AS c ON c.concept_id = s.concept_id
JOIN knowledge.lexemes AS l ON l.lexeme_id = s.lexeme_id
JOIN knowledge.provenance_entries AS p ON p.record_kind = 'sense' AND p.record_id = s.sense_id
WHERE split_part(c.concept_key, chr(31), 1) = 'dog'
ORDER BY s.sense_id";

/// Marks the Russian `собака` of the version `$1` in L0 as derived.
const DERIVE_SOBAKA_SQL: &str = "\
UPDATE knowledge.l0_translations AS t
SET derivation = 'sr-cyrl-latn/1', derived_from = 'СОБАКА'
FROM knowledge.source_versions AS v
WHERE v.source_version_id = t.source_version_id AND v.version_label = $1
  AND t.lang = 'ru' AND t.display_form = 'собака'";

/// Stores the German `hund` as a form of an earlier image: a lexeme without a search key
/// and a sense of the concept of the Russian `собака`, both with its provenance.
const STORE_HUND_SQL: &str = "\
WITH ru AS (
    SELECT l.subject_type, l.lexical_category, s.sense_id, s.concept_id, s.gloss
    FROM knowledge.lexemes AS l
    JOIN knowledge.senses AS s ON s.lexeme_id = l.lexeme_id
    WHERE l.lang = 'ru' AND l.normalized_form = 'собака'
    ORDER BY s.sense_id
    LIMIT 1
), lexeme AS (
    INSERT INTO knowledge.lexemes
        (lexeme_id, lang, normalized_form, subject_type, lexical_category, display_form)
    SELECT gen_random_uuid(), 'de', 'hund', subject_type, lexical_category, 'Hund' FROM ru
    RETURNING lexeme_id
), sense AS (
    INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
    SELECT gen_random_uuid(), lexeme.lexeme_id, ru.concept_id, ru.gloss, 'candidate'
    FROM lexeme, ru
    RETURNING sense_id, lexeme_id
)
INSERT INTO knowledge.provenance_entries
    (record_kind, record_id, source_id, declaration_version, source_version_id,
     licence_spdx, attribution_url, retrieved_at, normalization_rule_version,
     mapping_rule_version, combining_rule_version)
SELECT n.kind, n.id, p.source_id, p.declaration_version, p.source_version_id,
       p.licence_spdx, p.attribution_url, p.retrieved_at, p.normalization_rule_version,
       p.mapping_rule_version, p.combining_rule_version
FROM ru
JOIN knowledge.provenance_entries AS p ON p.record_kind = 'sense' AND p.record_id = ru.sense_id
CROSS JOIN sense
CROSS JOIN LATERAL (VALUES ('sense', sense.sense_id), ('lexeme', sense.lexeme_id)) AS n (kind, id)";

/// sense, lang, normalized form, derivation, derived from, retrieved at.
type DerivationRow = (String, String, String, Option<String>, Option<String>, i64);

/// kind, id, word, content, status, provenance version label, retrieved at.
type RecordRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    Option<String>,
    Option<i64>,
);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    /// `None` for a lexeme without a sense.
    word: Option<String>,
    /// Concept key, gloss or display form.
    content: String,
    status: String,
    /// Version and time of the provenance entry; `None` when the record has none.
    version: Option<String>,
    retrieved_at: Option<i64>,
}

/// Records by (kind, identifier).
type Records = BTreeMap<(String, String), Record>;

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "sr-Cyrl" | "sr-Latn")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

fn label(value: &str) -> VersionLabel {
    VersionLabel::parse(value).expect("valid label")
}

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
}

/// Pool whose sessions first run `set_role`.
async fn role_pool(db: &IsolatedDatabase, set_role: &'static str, size: u32) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(size)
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

async fn lookup(runtime: &KnowledgeLookupRuntime, form: &str) -> Result<LookupResult> {
    let request = LookupRequest {
        language: lang("en"),
        form: form.to_owned(),
        native_language: lang("ru"),
        requested_languages: ["ru", "sr-Cyrl", "sr-Latn"].map(lang).to_vec(),
    };
    runtime
        .lookup(&request)
        .await
        .map_err(|e| anyhow!("lookup {form}: {e:?}"))
}

/// Source versions named by the provenance of every sense in `result`.
fn served_versions(result: &LookupResult) -> BTreeSet<[u8; 16]> {
    result
        .meanings
        .iter()
        .flat_map(|meaning| {
            std::iter::once(&meaning.typed).chain(meaning.translations.values().flatten())
        })
        .flat_map(|view| &view.provenance)
        .map(|entry| *entry.source_version_id.as_bytes())
        .collect()
}

/// Migrated database with the first version of a fixture pair active.
struct Harness {
    owner: PgPool,
    runtime: PgPool,
    lookups: KnowledgeLookupRuntime,
    v1: Activation,
    /// File of the second version.
    v2_file: &'static str,
    db: IsolatedDatabase,
    /// Declared last: the container outlives the pools and the database.
    _env: PostgresTestEnv,
}

impl Harness {
    async fn start(name: &str, [v1_file, v2_file]: Pair) -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env.create_isolated_database(name).await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        let owner = db.connect_pool().await?;
        let runtime = role_pool(&db, "SET ROLE lewo_knowledge", 4).await?;
        let lookups = dictionary_source::lookup_runtime(runtime.clone(), None)
            .map_err(|e| anyhow!("{e:?}"))?;
        import(&db, v1_file, V1).await?;
        let v1 = activate(&db, V1).await??;
        Ok(Self {
            owner,
            runtime,
            lookups,
            v1,
            v2_file,
            db,
            _env: env,
        })
    }

    /// Imports the second fixture of the pair under `version`.
    async fn import_v2(&self, version: &str) -> Result<()> {
        import(&self.db, self.v2_file, version).await
    }

    async fn lookup(&self, form: &str) -> Result<LookupResult> {
        lookup(&self.lookups, form).await
    }

    async fn records(&self) -> Result<Records> {
        let rows: Vec<RecordRow> = sqlx::query_as(RECORDS_SQL).fetch_all(&self.owner).await?;
        Ok(rows
            .into_iter()
            .map(|(kind, id, word, content, status, version, retrieved_at)| {
                let record = Record {
                    word,
                    content,
                    status,
                    version,
                    retrieved_at,
                };
                ((kind, id), record)
            })
            .collect())
    }

    /// Version labels with their status, in label order.
    async fn versions(&self) -> Result<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT version_label, status FROM knowledge.source_versions ORDER BY version_label",
        )
        .fetch_all(&self.owner)
        .await?)
    }

    async fn l0_rows(&self, version: &str) -> Result<u64> {
        let rows: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM knowledge.l0_entry_senses AS e
                      WHERE e.source_version_id = v.source_version_id)
                  + (SELECT count(*) FROM knowledge.l0_translations AS t
                      WHERE t.source_version_id = v.source_version_id)
               FROM knowledge.source_versions AS v
              WHERE v.version_label = $1",
        )
        .bind(version)
        .fetch_one(&self.owner)
        .await?;
        Ok(u64::try_from(rows)?)
    }

    async fn dog_derivations(&self) -> Result<Vec<DerivationRow>> {
        Ok(sqlx::query_as(DOG_DERIVATIONS_SQL)
            .fetch_all(&self.owner)
            .await?)
    }

    async fn lookup_record_keys(&self) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT lookup_key FROM knowledge.lookup_records ORDER BY 1")
                .fetch_all(&self.owner)
                .await?,
        )
    }

    /// (normalized form, stored search key) of every lexeme, in identifier order.
    async fn search_keys(&self) -> Result<Vec<(String, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT normalized_form, search_key FROM knowledge.lexemes ORDER BY lexeme_id",
        )
        .fetch_all(&self.owner)
        .await?)
    }

    /// Makes the stored keys those of an earlier image: none, and one outdated.
    /// PostgreSQL has no `min(uuid)`, so the first lexeme is chosen by its order.
    async fn forget_search_keys(&self) -> Result<()> {
        sqlx::query("UPDATE knowledge.lexemes SET search_key = NULL")
            .execute(&self.owner)
            .await?;
        sqlx::query(
            "UPDATE knowledge.lexemes SET search_key = 'outdated'
              WHERE lexeme_id = (
                  SELECT lexeme_id FROM knowledge.lexemes ORDER BY lexeme_id LIMIT 1)",
        )
        .execute(&self.owner)
        .await?;
        Ok(())
    }

    /// Asserts that every lexeme has the search key of the current rule.
    async fn assert_current_search_keys(&self) -> Result<()> {
        let rows: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT lang, normalized_form, search_key FROM knowledge.lexemes")
                .fetch_all(&self.owner)
                .await?;
        assert!(!rows.is_empty());
        for (language, form, key) in rows {
            let current = lookup_key(&language, &form).map_err(|e| anyhow!("{e}"))?;
            assert_eq!(key, Some(current), "search key of {language} {form}");
        }
        Ok(())
    }

    /// Lets `days` pass: every stored L1 and version time moves that far into the past.
    async fn advance_days(&self, days: i32) -> Result<()> {
        for sql in [
            "UPDATE knowledge.lookup_records
                SET created_at = created_at - make_interval(days => $1)",
            "UPDATE knowledge.source_versions
                SET imported_at = imported_at - make_interval(days => $1),
                    activated_at = activated_at - make_interval(days => $1),
                    delete_after = delete_after - make_interval(days => $1)",
        ] {
            sqlx::query(sql).bind(days).execute(&self.owner).await?;
        }
        Ok(())
    }

    async fn run_retention(&self) -> Result<RetentionOutcome> {
        run_retention(
            retention_store(self.runtime.clone()).as_ref(),
            RETENTION_BATCH,
        )
        .await
        .map_err(|e| anyhow!("retention: {e:?}"))
    }

    /// Waits until a statement starting with `statement` waits for a lock and returns
    /// its backend.
    async fn wait_until_blocked(&self, statement: &str) -> Result<i32> {
        let deadline = tokio::time::Instant::now() + BLOCKED_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let pid: Option<i32> = sqlx::query_scalar(
                "SELECT pid FROM pg_stat_activity
                  WHERE datname = current_database() AND wait_event_type = 'Lock'
                    AND starts_with(query, $1)",
            )
            .bind(statement)
            .fetch_optional(&self.owner)
            .await?;
            if let Some(pid) = pid {
                return Ok(pid);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        bail!("no statement `{statement}` waits for a lock")
    }

    /// Starts the activation of v2 and holds it between its last revalidation write and
    /// the switch: the returned transaction locks the row that the switch supersedes.
    async fn activation_held_at_switch(&self) -> Result<HeldActivation> {
        let mut gate = self.owner.begin().await?;
        sqlx::query(
            "SELECT 1 FROM knowledge.source_versions WHERE status = 'active' FOR NO KEY UPDATE",
        )
        .execute(&mut *gate)
        .await?;
        let task = activate(&self.db, V2);
        let backend = self
            .wait_until_blocked("UPDATE knowledge.source_versions")
            .await?;
        Ok(HeldActivation {
            gate,
            task,
            backend,
        })
    }
}

struct HeldActivation {
    gate: sqlx::Transaction<'static, sqlx::Postgres>,
    task: JoinHandle<Result<Activation, ActivationError>>,
    backend: i32,
}

/// The operator import command for fixture `file` under `version`.
async fn import(db: &IsolatedDatabase, file: &str, version: &str) -> Result<()> {
    let digest = String::from_utf8(fixture(&format!("{file}.sha256"))?)?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow!("{e}"))?;
    let snapshot = fixture(&format!("{file}.jsonl.gz"))?;
    let pool = role_pool(db, "SET ROLE lewo_knowledge_import", 1).await?;
    SnapshotImportRuntime::new(pool)
        .import_wiktextract(snapshot.as_slice(), label(version), digest, std::io::sink())
        .await
        .with_context(|| format!("import {version}"))?;
    Ok(())
}

/// The operator activation command, on its own connection as in a new process.
fn activate(
    db: &IsolatedDatabase,
    version: &str,
) -> JoinHandle<Result<Activation, ActivationError>> {
    let options = PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge_import")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        });
    let (url, version) = (db.database_url(), label(version));
    tokio::spawn(async move {
        let pool = options
            .connect(&url)
            .await
            .map_err(|_| ActivationError::Store(ActivationStoreError::Unavailable))?;
        SnapshotImportRuntime::new(pool)
            .activate_wiktextract(&version, std::io::sink())
            .await
    })
}

#[tokio::test]
async fn knowledge_revalidation_v2_gives_the_expected_outcome_of_every_record() -> Result<()> {
    let harness = Harness::start("knowledge_revalidation", EDITED_GLOSS).await?;
    harness.lookup("dog").await?;
    let cat = harness.lookup("cat").await?;
    let fish = harness.lookup("fish").await?;
    let draft = harness.lookup("fixture-no-he").await?;
    assert_eq!(cat.meanings[0].gloss_en.as_str(), V1_CAT_GLOSS);
    assert!(
        draft.meanings[0]
            .missing_languages
            .contains(&lang("sr-Cyrl"))
    );

    // A learning unit uses the Russian sense of `fish`; nothing uses the English one.
    let referenced = fish.meanings[0].preselected[&lang("ru")];
    let delivery = sense_references(harness.runtime.clone())
        .apply(&UnitEvent {
            event_id: InboundEventId([1; 16]),
            unit_id: ReferencingUnitId([2; 16]),
            change: UnitChange::Created {
                sense_ids: vec![referenced],
            },
        })
        .await
        .map_err(|e| anyhow!("deliver unit event: {e:?}"))?;
    assert_eq!(delivery, UnitEventDelivery::Applied);

    let before = harness.records().await?;
    let words: BTreeSet<&str> = before.values().filter_map(|r| r.word.as_deref()).collect();
    assert_eq!(
        words,
        BTreeSet::from(["cat", "dog", "fish", "fixture-no-he"])
    );
    assert!(before.values().all(|r| r.version.as_deref() == Some(V1)));

    harness.import_v2(V2).await?;
    let v2 = activate(&harness.db, V2).await??;
    let superseded = v2.superseded.as_ref().context("v1 is superseded")?;
    assert_eq!(superseded.source_version_id, harness.v1.source_version_id);

    let expected: Records = before
        .iter()
        .map(|(key, old)| {
            let kind = key.0.as_str();
            let new = match old.word.as_deref() {
                // Withdrawn: content is kept, provenance is gone.
                Some("fish") => Record {
                    status: if kind == "sense" {
                        "withdrawn".to_owned()
                    } else {
                        old.status.clone()
                    },
                    version: None,
                    retrieved_at: None,
                    ..old.clone()
                },
                // Updated: the edited gloss is the content of the concept and its senses.
                Some("cat") if kind != "lexeme" => Record {
                    content: old
                        .content
                        .replace("domesticated feline", "domesticated carnivorous feline"),
                    version: Some(V2.to_owned()),
                    retrieved_at: Some(v2.activated_at.as_unix_micros()),
                    ..old.clone()
                },
                // Unchanged: only the source version moves.
                _ => Record {
                    version: Some(V2.to_owned()),
                    ..old.clone()
                },
            };
            (key.clone(), new)
        })
        .collect();
    assert_eq!(harness.records().await?, expected);
    harness.assert_current_search_keys().await?;

    // Lookups serve the outcomes under the stored identifiers.
    let v2_only = BTreeSet::from([*v2.source_version_id.as_bytes()]);
    let updated = harness.lookup("cat").await?;
    assert_eq!(updated.meanings[0].concept_id, cat.meanings[0].concept_id);
    assert_eq!(updated.meanings[0].gloss_en.as_str(), V2_CAT_GLOSS);
    assert_eq!(served_versions(&updated), v2_only);
    let withdrawn = harness.lookup("fish").await?;
    assert_eq!(withdrawn.outcome, LookupOutcome::NotFound);
    let added = harness.lookup("fixture-no-he").await?;
    assert_eq!(added.meanings[0].concept_id, draft.meanings[0].concept_id);
    assert!(
        added.meanings[0]
            .translations
            .contains_key(&lang("sr-Cyrl"))
    );
    assert_eq!(served_versions(&added), v2_only);

    // The next activation deletes the unreferenced withdrawn sense and keeps the other.
    harness.import_v2("fixture-v2-again").await?;
    activate(&harness.db, "fixture-v2-again").await??;
    let withdrawn: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(sense_id) FROM knowledge.senses WHERE status = 'withdrawn'",
    )
    .fetch_all(&harness.owner)
    .await?;
    assert_eq!(withdrawn, [referenced.as_bytes().to_vec()]);
    Ok(())
}

/// 032 FR-002, AC-US1-002: a meaning confirmed later gives the unit one reference to
/// it, also when redelivered and when the created event arrives after it; the deleted
/// event that follows leaves no reference of the unit.
#[tokio::test]
async fn knowledge_references_keep_a_meaning_confirmed_after_creation() -> Result<()> {
    let harness = Harness::start("knowledge_confirmed_reference", SHARED).await?;
    let dog = harness.lookup("dog").await?;
    let created = dog.meanings[0].preselected[&lang("ru")];
    let confirmed = dog.meanings[0].preselected[&lang("sr-Cyrl")];
    let unit = ReferencingUnitId([7; 16]);
    let store = sense_references(harness.runtime.clone());
    let deliver = |id: u8, change: UnitChange| {
        let store = store.clone();
        async move {
            store
                .apply(&UnitEvent {
                    event_id: InboundEventId([id; 16]),
                    unit_id: unit,
                    change,
                })
                .await
                .map_err(|e| anyhow!("deliver unit event {id}: {e:?}"))
        }
    };
    let held = || async {
        let senses: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT uuid_send(sense_id) FROM knowledge.sense_references
             WHERE unit_id = pg_catalog.encode($1::bytea, 'hex')::uuid ORDER BY sense_id",
        )
        .bind(unit.0.as_slice())
        .fetch_all(&harness.owner)
        .await?;
        anyhow::Ok(senses)
    };

    // The confirmed event comes first and is delivered twice.
    let confirm = || UnitChange::Confirmed {
        sense_id: confirmed,
    };
    assert_eq!(deliver(11, confirm()).await?, UnitEventDelivery::Applied);
    assert_eq!(
        deliver(11, confirm()).await?,
        UnitEventDelivery::AlreadyProcessed
    );
    assert_eq!(held().await?, [confirmed.as_bytes().to_vec()]);

    // The created event comes later and also holds the confirmed sense.
    let create = UnitChange::Created {
        sense_ids: vec![created, confirmed],
    };
    assert_eq!(deliver(12, create).await?, UnitEventDelivery::Applied);
    let mut both = vec![created.as_bytes().to_vec(), confirmed.as_bytes().to_vec()];
    both.sort();
    assert_eq!(held().await?, both);

    assert_eq!(
        deliver(13, UnitChange::Deleted).await?,
        UnitEventDelivery::Applied
    );
    assert!(held().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn knowledge_revalidation_moves_the_derivation_mark_between_derived_and_listed() -> Result<()>
{
    let harness = Harness::start("knowledge_revalidation_derivation", SHARED).await?;
    harness.lookup("dog").await?;
    let before = harness.dog_derivations().await?;
    let is_sobaka = |row: &DerivationRow| row.1 == "ru" && row.2 == "собака";
    assert!(before.iter().any(is_sobaka));
    assert!(before.iter().all(|row| row.3.is_none() && row.4.is_none()));

    // v2 derives `собака`: its sense gains the mark with a new retrieval time.
    harness.import_v2(V2).await?;
    let marked = sqlx::query(DERIVE_SOBAKA_SQL)
        .bind(V2)
        .execute(&harness.owner)
        .await?;
    assert!(marked.rows_affected() > 0);
    let v2 = activate(&harness.db, V2).await??;
    let derived = harness.dog_derivations().await?;
    let ids =
        |rows: &[DerivationRow]| -> Vec<String> { rows.iter().map(|r| r.0.clone()).collect() };
    assert_eq!(ids(&derived), ids(&before));
    for row in &derived {
        if is_sobaka(row) {
            assert_eq!(row.3.as_deref(), Some("sr-cyrl-latn/1"));
            assert_eq!(row.4.as_deref(), Some("СОБАКА"));
            assert_eq!(row.5, v2.activated_at.as_unix_micros());
        } else {
            assert_eq!((row.3.as_deref(), row.4.as_deref()), (None, None));
        }
    }

    // The next version lists `собака` again: the sense loses the mark.
    harness.import_v2("fixture-v2-again").await?;
    let listed = activate(&harness.db, "fixture-v2-again").await??;
    let after = harness.dog_derivations().await?;
    assert_eq!(ids(&after), ids(&before));
    assert!(after.iter().all(|row| row.3.is_none() && row.4.is_none()));
    let sobaka = after.iter().find(|row| is_sobaka(row)).context("собака")?;
    assert_eq!(sobaka.5, listed.activated_at.as_unix_micros());
    Ok(())
}

/// 030 FR-014, AC-US4-003: a stored form in a language without normalisation does not
/// stop the activation; it is withdrawn and then deleted like any unconfirmed form.
#[tokio::test]
async fn knowledge_revalidation_activates_over_a_form_without_normalisation() -> Result<()> {
    let harness = Harness::start("knowledge_revalidation_removed_language", SHARED).await?;
    harness.lookup("dog").await?;
    let stored = sqlx::query(STORE_HUND_SQL).execute(&harness.owner).await?;
    assert_eq!(stored.rows_affected(), 2);
    let russian_keys = || async {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT normalized_form, search_key FROM knowledge.lexemes
              WHERE lang = 'ru' ORDER BY lexeme_id",
        )
        .fetch_all(&harness.owner)
        .await?;
        anyhow::Ok(rows)
    };
    let hund_senses = || async {
        let statuses: Vec<String> = sqlx::query_scalar(
            "SELECT s.status FROM knowledge.senses AS s
               JOIN knowledge.lexemes AS l ON l.lexeme_id = s.lexeme_id
              WHERE l.lang = 'de'",
        )
        .fetch_all(&harness.owner)
        .await?;
        anyhow::Ok(statuses)
    };
    let before = russian_keys().await?;
    assert!(before.iter().any(|(form, _)| form == "собака"));
    for (form, key) in &before {
        let current = lookup_key("ru", form).map_err(|e| anyhow!("{e}"))?;
        assert_eq!(
            key.as_deref(),
            Some(current.as_str()),
            "search key of ru {form}"
        );
    }

    // No saved word uses the sense of `hund`: the version does not confirm it.
    harness.import_v2(V2).await?;
    activate(&harness.db, V2).await??;
    assert_eq!(hund_senses().await?, ["withdrawn"]);
    assert_eq!(russian_keys().await?, before);

    // The next activation deletes the withdrawn sense and then the form.
    harness.import_v2("fixture-v2-again").await?;
    activate(&harness.db, "fixture-v2-again").await??;
    assert!(hund_senses().await?.is_empty());
    let german: i64 =
        sqlx::query_scalar("SELECT count(*) FROM knowledge.lexemes WHERE lang = 'de'")
            .fetch_one(&harness.owner)
            .await?;
    assert_eq!(german, 0);
    assert_eq!(russian_keys().await?, before);
    harness.assert_current_search_keys().await?;
    Ok(())
}

#[tokio::test]
async fn knowledge_revalidation_resumed_activation_never_serves_mixed_versions() -> Result<()> {
    let harness = Harness::start("knowledge_revalidation_resume", ADDED_TRANSLATION).await?;
    let cat = harness.lookup("cat").await?;
    let fish = harness.lookup("fish").await?;
    let v1_only = BTreeSet::from([*harness.v1.source_version_id.as_bytes()]);
    assert_eq!(served_versions(&cat), v1_only);
    harness.import_v2(V2).await?;
    harness.forget_search_keys().await?;
    let before = harness.records().await?;
    let versions = harness.versions().await?;
    let keys = harness.search_keys().await?;
    assert!(keys.iter().any(|(_, key)| key.is_none()));
    assert!(
        keys.iter()
            .any(|(_, key)| key.as_deref() == Some("outdated"))
    );

    // The connection is lost after the revalidation writes and before the switch.
    let held = harness.activation_held_at_switch().await?;
    assert_eq!(harness.lookup("cat").await?, cat);
    assert_eq!(harness.lookup("fish").await?, fish);
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1)")
        .bind(held.backend)
        .fetch_one(&harness.owner)
        .await?;
    assert!(terminated);
    assert_eq!(
        held.task.await?,
        Err(ActivationError::Store(ActivationStoreError::Unavailable))
    );
    held.gate.rollback().await?;
    assert_eq!(harness.versions().await?, versions);
    assert_eq!(harness.records().await?, before);
    assert_eq!(harness.search_keys().await?, keys);
    assert_eq!(harness.lookup("cat").await?, cat);
    assert_eq!(harness.lookup("fish").await?, fish);

    // Rerunning the command resumes. A lookup that asked v1 for a new form before the
    // switch waits for it and then stores and serves v2 only.
    let held = harness.activation_held_at_switch().await?;
    let lookups = harness.lookups.clone();
    let concurrent = tokio::spawn(async move { lookup(&lookups, "fixture-no-he").await });
    harness
        .wait_until_blocked("SELECT pg_catalog.pg_advisory_xact_lock_shared")
        .await?;
    assert_eq!(harness.lookup("cat").await?, cat);
    held.gate.rollback().await?;
    let v2 = held.task.await??;

    let v2_only = BTreeSet::from([*v2.source_version_id.as_bytes()]);
    let concurrent = concurrent.await??;
    assert_eq!(served_versions(&concurrent), v2_only);
    assert!(
        concurrent.meanings[0]
            .translations
            .contains_key(&lang("sr-Cyrl"))
    );
    let updated = harness.lookup("cat").await?;
    assert_eq!(updated.meanings[0].gloss_en.as_str(), V2_CAT_GLOSS);
    assert_eq!(served_versions(&updated), v2_only);
    let withdrawn = harness.lookup("fish").await?;
    assert_eq!(withdrawn.outcome, LookupOutcome::NotFound);
    let stored = harness.records().await?;
    assert!(
        stored
            .values()
            .all(|record| record.version.as_deref().is_none_or(|v| v == V2)),
        "a record is still at v1: {stored:#?}"
    );
    harness.assert_current_search_keys().await?;
    Ok(())
}

#[tokio::test]
async fn retention_knowledge_deletes_l1_and_l0_only_after_their_deadlines() -> Result<()> {
    let harness = Harness::start("knowledge_retention", SHARED).await?;
    let nothing = RetentionOutcome::default();
    let v1_rows = harness.l0_rows(V1).await?;
    assert!(v1_rows > 0);

    // Day 0: the first L1 record, then v2 supersedes v1.
    harness.lookup("dog").await?;
    harness.import_v2(V2).await?;
    activate(&harness.db, V2).await??;
    let v2_rows = harness.l0_rows(V2).await?;
    // Day 2: the second L1 record.
    harness.advance_days(2).await?;
    harness.lookup("cat").await?;
    let records = harness.records().await?;

    // Day 4: the superseded L0 is kept.
    harness.advance_days(2).await?;
    assert_eq!(harness.run_retention().await?, nothing);
    assert_eq!(harness.l0_rows(V1).await?, v1_rows);

    // Day 6: it is deleted; the active L0 and both L1 records stay.
    harness.advance_days(2).await?;
    assert_eq!(
        harness.run_retention().await?,
        RetentionOutcome {
            lookup_records_deleted: 0,
            l0_rows_deleted: v1_rows,
        }
    );
    assert_eq!(harness.l0_rows(V1).await?, 0);
    assert_eq!(harness.l0_rows(V2).await?, v2_rows);
    assert_eq!(
        harness.versions().await?,
        [(V1, "deleted"), (V2, "active")].map(|(v, s)| (v.to_owned(), s.to_owned()))
    );
    assert_eq!(harness.lookup_record_keys().await?, ["cat", "dog"]);

    // Day 61: the records are 61 and 59 days old. Only the older one is deleted.
    harness.advance_days(55).await?;
    let one_record = RetentionOutcome {
        lookup_records_deleted: 1,
        l0_rows_deleted: 0,
    };
    assert_eq!(harness.run_retention().await?, one_record);
    assert_eq!(harness.lookup_record_keys().await?, ["cat"]);

    // Day 63: the second record is 61 days old.
    harness.advance_days(2).await?;
    assert_eq!(harness.run_retention().await?, one_record);
    assert!(harness.lookup_record_keys().await?.is_empty());
    assert_eq!(harness.run_retention().await?, nothing);

    // L2 and the active L0 are never deleted by retention.
    assert_eq!(harness.records().await?, records);
    assert_eq!(harness.l0_rows(V2).await?, v2_rows);
    Ok(())
}
