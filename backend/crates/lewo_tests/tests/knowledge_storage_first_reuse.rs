//! Feature 018 storage-first reuse (T045, FR-003, FM-013, AC-US2-001, AC-US2-002).
//!
//! `lookup` runs over the PostgreSQL store as the runtime `lewo_knowledge` role with
//! one in-test source that records every call. Over 50 forms × 3 language sets the
//! source is called once per distinct missing (form, language) pair. A repeated
//! not-found within the 60-day L1 retention makes no call. 100 parallel identical
//! lookups store one result and return identical identifiers.
//!
//! Feature 021 (FR-007, ADR 0001, AC-US3-001, AC-US3-002): a key whose stored
//! meaning came from another form's lookup is still asked once, so its second
//! meaning is returned and stored; the repeated lookup calls no source.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::lookup::{LookupRequest, LookupResult, lookup};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::application::ports::{
    KnowledgeSource, PrivacyClass, SourceAnswer, SourceDeclaration, SourceError, SourceKind,
    SourceRequest, SourceSense, SourceTranslation, StoragePermission,
};
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::LexicalCategory;
use knowledge::domain::provenance::{AttributionUrl, Licence, SourceId, SourceVersionId};
use knowledge::domain::sense::Gloss;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::sync::Barrier;

/// Source id whose declaration the migrations seed; L1 and L2 rows reference it.
const SOURCE_ID: &str = "wiktionary-en-wiktextract";
const SOURCE_VERSION: [u8; 16] = [7; 16];

const FORMS: usize = 50;
/// Every tenth form has no Italian translation at the source.
const ITALIAN_GAP: usize = 10;
/// Language sets of three users. Each adds one language to the ones before it, so a
/// call asks for exactly one missing language.
const SETS: [&[&str]; 3] = [&["en", "ru"], &["en", "ru", "fr"], &["en", "ru", "it"]];

const PARALLEL: usize = 100;
/// Keeps the first source calls open while other lookups read an empty L2.
const RACE_WINDOW: Duration = Duration::from_millis(200);

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "fr" | "it")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

fn form(index: usize) -> String {
    format!("word{index:02}")
}

/// Whether the source has a translation of `key` into `language`.
fn has_translation(key: &str, language: &str) -> bool {
    language != "it" || !(0..FORMS).step_by(ITALIAN_GAP).any(|i| form(i) == key)
}

/// In-test source that knows the forms starting with `word` and records the lookup
/// key and target languages of every call.
struct CountingSource {
    declaration: SourceDeclaration,
    delay: Duration,
    calls: Mutex<Vec<(String, Vec<String>)>>,
}

impl CountingSource {
    fn new(delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            declaration: SourceDeclaration {
                source_id: SourceId::parse(SOURCE_ID).expect("source id"),
                declaration_version: 1,
                licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
                storage_permission: StoragePermission::Store,
                kind: SourceKind::Dictionary,
                languages: ["en", "ru", "fr", "it"].map(str::to_owned).to_vec(),
                privacy_class: PrivacyClass::Local,
                quota: None,
                attribution_template: "https://example.org/{form}".to_owned(),
            },
            delay,
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait]
impl KnowledgeSource for CountingSource {
    fn declaration(&self) -> &SourceDeclaration {
        &self.declaration
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        let key = &request.lookup_key;
        let targets = &request.target_languages;
        self.calls.lock().expect("calls").push((
            key.clone(),
            targets.iter().map(|tag| tag.as_str().to_owned()).collect(),
        ));
        tokio::time::sleep(self.delay).await;
        let senses = if let Some(senses) = homograph_senses(request) {
            senses
        } else if key.starts_with("word") {
            vec![SourceSense {
                source_sense_key: format!("{key}-1"),
                display_form: key.clone(),
                derivation: None,
                lexical_category: LexicalCategory::Noun,
                gloss: Gloss::parse(&format!("gloss of {key}")).expect("gloss"),
                attribution_url: AttributionUrl::parse(&format!("https://example.org/{key}"))
                    .expect("attribution url"),
                translations: targets
                    .iter()
                    .filter(|tag| has_translation(key, tag.as_str()))
                    .map(|tag| SourceTranslation {
                        language: tag.clone(),
                        display_form: format!("{key} {}", tag.as_str()),
                        derivation: None,
                    })
                    .collect(),
            }]
        } else {
            Vec::new()
        };
        Ok(SourceAnswer {
            source_version_id: SourceVersionId::from_bytes(SOURCE_VERSION),
            senses,
        })
    }
}

/// One source sense: key, display form, gloss and translations by language.
type HomographSense = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// English `light` has one meaning; Russian `свет` has that meaning under the same
/// source sense, and a second one, `world`, that no English lookup stores.
fn homograph_senses(request: &SourceRequest) -> Option<Vec<SourceSense>> {
    let senses: &[HomographSense] = match (request.language.as_str(), request.lookup_key.as_str()) {
        ("en", "light") => &[("light-1", "light", "visible radiation", &[("ru", "свет")])],
        ("ru", "свет") => &[
            ("light-1", "свет", "visible radiation", &[("en", "light")]),
            ("svet-2", "свет", "the world", &[("en", "world")]),
        ],
        _ => return None,
    };
    let requested = |tag: &str| request.target_languages.iter().any(|t| t.as_str() == tag);
    let sense = |&(key, display, gloss, translations): &HomographSense| SourceSense {
        source_sense_key: key.to_owned(),
        display_form: display.to_owned(),
        derivation: None,
        lexical_category: LexicalCategory::Noun,
        gloss: Gloss::parse(gloss).expect("gloss"),
        attribution_url: AttributionUrl::parse(&format!("https://example.org/{key}"))
            .expect("attribution url"),
        translations: translations
            .iter()
            .filter(|(tag, _)| requested(tag))
            .map(|(tag, form)| SourceTranslation {
                language: lang(tag),
                display_form: (*form).to_owned(),
                derivation: None,
            })
            .collect(),
    };
    Some(senses.iter().map(sense).collect())
}

/// Migrated database with an active source version and a runtime-role lookup stack.
struct Harness {
    owner: PgPool,
    store: PgLookupStore,
    quota: PgQuotaLedger,
    registry: SourceRegistry,
    source: Arc<CountingSource>,
    /// Declared last: the database and container outlive the pools.
    _db: IsolatedDatabase,
    _env: PostgresTestEnv,
}

impl Harness {
    async fn start(name: &str, connections: u32, delay: Duration) -> Result<Self> {
        let env = PostgresTestEnv::start().await?;
        let db = env.create_isolated_database(name).await?;
        run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
            .await
            .context("apply reviewed migrations")?;
        let owner = db.connect_pool().await?;
        sqlx::query(
            "INSERT INTO knowledge.source_versions
                 (source_version_id, source_id, declaration_version, version_label,
                  file_digest, status, imported_at, activated_at)
             VALUES (encode($1::bytea, 'hex')::uuid, $2, 1, 'counting-source',
                     decode(repeat('00', 32), 'hex'), 'active', now(), now())",
        )
        .bind(SOURCE_VERSION.as_slice())
        .bind(SOURCE_ID)
        .execute(&owner)
        .await
        .context("activate the test source version")?;

        let pool = PgPoolOptions::new()
            .max_connections(connections)
            .after_connect(|connection, _metadata| {
                Box::pin(async move {
                    sqlx::query("SET ROLE lewo_knowledge")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect(&db.database_url())
            .await
            .context("connect runtime pool")?;
        let source = CountingSource::new(delay);
        let available: Arc<dyn KnowledgeSource> = source.clone();
        let registry = SourceRegistry::from_config(Some(SOURCE_ID), &[available])
            .map_err(|e| anyhow!("{e}"))?;
        Ok(Self {
            owner,
            store: PgLookupStore::new(pool.clone()),
            quota: PgQuotaLedger::new(pool),
            registry,
            source,
            _db: db,
            _env: env,
        })
    }

    async fn lookup(&self, form: &str, set: &[&str]) -> Result<LookupResult> {
        self.lookup_typed("en", "ru", form, set).await
    }

    async fn lookup_typed(
        &self,
        typed: &str,
        native: &str,
        form: &str,
        set: &[&str],
    ) -> Result<LookupResult> {
        let request = LookupRequest {
            language: lang(typed),
            form: form.to_owned(),
            native_language: lang(native),
            requested_languages: set.iter().map(|tag| lang(tag)).collect(),
        };
        lookup(&self.store, &self.quota, &self.registry, &request)
            .await
            .map_err(|e| anyhow!("lookup {form} into {set:?}: {e:?}"))
    }

    /// Rows of L1 records, concepts, lexemes and senses.
    async fn row_counts(&self) -> Result<(i64, i64, i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT (SELECT count(*) FROM knowledge.lookup_records),
                    (SELECT count(*) FROM knowledge.concepts),
                    (SELECT count(*) FROM knowledge.lexemes),
                    (SELECT count(*) FROM knowledge.senses)",
        )
        .fetch_one(&self.owner)
        .await?)
    }
}

/// Concept, English sense and Russian sense of the only meaning in `result`.
fn shared_ids(result: &LookupResult) -> Result<[String; 3]> {
    ensure!(result.meanings.len() == 1, "one meaning in {result:#?}");
    let meaning = &result.meanings[0];
    let russian = meaning
        .preselected
        .get(&lang("ru"))
        .context("Russian sense")?;
    Ok([
        format!("{:?}", meaning.concept_id),
        format!("{:?}", meaning.typed.sense_id),
        format!("{russian:?}"),
    ])
}

#[tokio::test]
async fn knowledge_storage_first_reuse_calls_source_once_per_missing_pair() -> Result<()> {
    let harness = Harness::start("storage_first_pairs", 2, Duration::ZERO).await?;
    let mut expected = BTreeSet::new();
    for index in 0..FORMS {
        let form = form(index);
        let mut first_ids = None;
        for set in SETS {
            let result = harness.lookup(&form, set).await?;
            let complete = set.iter().all(|tag| has_translation(&form, tag));
            let outcome = if complete {
                LookupOutcome::Found
            } else {
                LookupOutcome::Partial
            };
            assert_eq!(result.outcome, outcome, "{form} into {set:?}");
            // Every user gets the identifiers stored for the first one.
            let ids = shared_ids(&result)?;
            assert_eq!(*first_ids.get_or_insert_with(|| ids.clone()), ids);
            for tag in set.iter().filter(|tag| **tag != "en") {
                expected.insert((form.clone(), vec![(*tag).to_owned()]));
            }
        }
    }

    let calls = harness.source.calls();
    assert_eq!(expected.len(), FORMS * 3, "ru, fr and it per form");
    assert_eq!(
        calls.len(),
        expected.len(),
        "one call per distinct missing pair"
    );
    assert_eq!(calls.into_iter().collect::<BTreeSet<_>>(), expected);

    // Repeating every lookup, including those with an Italian gap, calls nothing.
    for index in 0..FORMS {
        for set in SETS {
            harness.lookup(&form(index), set).await?;
        }
    }
    assert_eq!(harness.source.calls().len(), expected.len());
    Ok(())
}

#[tokio::test]
async fn knowledge_storage_first_reuse_repeated_not_found_makes_no_call() -> Result<()> {
    let harness = Harness::start("storage_first_not_found", 2, Duration::ZERO).await?;
    let set = SETS[1];
    let first = harness.lookup("zzyzx", set).await?;
    assert_eq!(first.outcome, LookupOutcome::NotFound);
    assert_eq!(harness.source.calls().len(), 1);

    // The record is now one hour short of the 60-day retention.
    let aged = sqlx::query(
        "UPDATE knowledge.lookup_records
            SET created_at = now() - interval '60 days' + interval '1 hour'",
    )
    .execute(&harness.owner)
    .await?;
    assert_eq!(aged.rows_affected(), 1);

    let repeated = harness.lookup("zzyzx", set).await?;
    assert_eq!(repeated, first);
    assert_eq!(harness.source.calls().len(), 1, "no repeated source call");
    assert_eq!(harness.row_counts().await?, (1, 0, 0, 0));
    Ok(())
}

#[tokio::test]
async fn knowledge_storage_first_reuse_parallel_lookups_store_one_result() -> Result<()> {
    let harness = Arc::new(Harness::start("storage_first_parallel", 20, RACE_WINDOW).await?);
    let barrier = Arc::new(Barrier::new(PARALLEL));
    let mut tasks = Vec::with_capacity(PARALLEL);
    for _ in 0..PARALLEL {
        let (harness, barrier) = (Arc::clone(&harness), Arc::clone(&barrier));
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            harness.lookup("word01", SETS[1]).await
        }));
    }
    let mut results = Vec::with_capacity(PARALLEL);
    for task in tasks {
        results.push(task.await.context("lookup task")??);
    }

    assert_eq!(results.len(), PARALLEL);
    assert_eq!(results[0].outcome, LookupOutcome::Found);
    shared_ids(&results[0])?;
    for result in &results {
        assert_eq!(result, &results[0], "identical identifiers and content");
    }
    assert!(
        harness.source.calls().len() > 1,
        "the lookups must race on a missing key"
    );
    // One L1 record and one concept with an English, a Russian and a French sense.
    assert_eq!(harness.row_counts().await?, (1, 1, 3, 3));
    Ok(())
}

/// Feature 021 AC-US3-001 and AC-US3-002 (FR-007, ADR 0001).
#[tokio::test]
async fn knowledge_storage_first_reuse_asks_once_for_a_key_with_a_stored_meaning() -> Result<()> {
    let harness = Harness::start("storage_first_homograph", 2, Duration::ZERO).await?;
    let set = ["en", "ru"];
    // The English lookup stores the Russian form `свет` of its meaning.
    let light = harness.lookup("light", &set).await?;
    let [stored, _, _] = shared_ids(&light)?;
    assert_eq!(harness.source.calls().len(), 1);

    // That meaning covers English, but `свет` itself was never asked for.
    let first = harness.lookup_typed("ru", "en", "свет", &set).await?;
    assert_eq!(first.outcome, LookupOutcome::Found);
    let concepts: BTreeSet<String> = first
        .meanings
        .iter()
        .map(|meaning| format!("{:?}", meaning.concept_id))
        .collect();
    assert_eq!(concepts.len(), 2, "both meanings in {first:#?}");
    assert!(
        concepts.contains(&stored),
        "the stored meaning keeps its concept"
    );
    let english: BTreeSet<&str> = first
        .meanings
        .iter()
        .filter_map(|meaning| meaning.translations.get(&lang("en")))
        .flatten()
        .map(|sense| sense.display_form.as_str())
        .collect();
    assert_eq!(english, BTreeSet::from(["light", "world"]));
    assert_eq!(
        harness.source.calls()[1],
        ("свет".to_owned(), vec!["en".to_owned()])
    );
    // Two L1 records; two concepts over the lexemes `light`, `свет` and `world`.
    assert_eq!(harness.row_counts().await?, (2, 2, 3, 4));

    let second = harness.lookup_typed("ru", "en", "свет", &set).await?;
    assert_eq!(second, first);
    assert_eq!(
        harness.source.calls().len(),
        2,
        "no source call on the repeat"
    );
    Ok(())
}
