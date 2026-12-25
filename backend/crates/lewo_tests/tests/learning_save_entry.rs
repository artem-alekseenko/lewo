//! Feature 018 `save_entry` over PostgreSQL (T035, AC-US1-002, FM-002..FM-006).
//!
//! `save_entry` runs over [`PgUnitStore`] as the runtime `lewo_learning` role with
//! in-test `language_profile` and `knowledge` ports. 100 concurrent retries of one
//! operation id give one unit; a changed payload conflicts; `language_set_changed`,
//! `knowledge_changed`, `no_translations` and the 10,001st unit are rejected and store
//! nothing; saving the same Concept again returns the existing unit; every created
//! unit has exactly one `LearningUnitCreatedV1` outbox event.
//!
//! Feature 028 (T012, DM-002): over the real lookup and selection check, an own meaning
//! of `colours` is saved from the result joined with its base word `colour`, with its
//! Serbian Latin translation; an entry saved earlier from `colour` reads back unchanged.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, Meaning};
use knowledge::domain::concept::ConceptId as KnowledgeConceptId;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag as KnowledgeTag};
use knowledge::domain::sense::SenseId as KnowledgeSenseId;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use knowledge::interface::{KnowledgeLookupRuntime, KnowledgeRuntime, SelectionCheck};
use learning::application::list_entries::get_entry;
use learning::application::ports::{
    KnowledgeSelectionPort, LanguageSetPort, PortUnavailable, SavedEntry, SelectionVerdict,
    ServedSense,
};
use learning::application::save_entry::{SaveEntry, SaveEntryCommand, SaveEntryError};
use learning::domain::learning_unit::{
    ConceptId, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag, LearningUnitId,
    SenseId,
};
use learning::domain::operation::OperationId;
use learning::infrastructure::PgUnitStore;
use lewo_tests::dictionary_source;
use sha2::{Digest as _, Sha256};
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::task::JoinSet;

const CURRENT_VERSION: u64 = 2;
const RETRIES: usize = 100;
const LIMIT: i64 = 10_000;

const DOG: ConceptId = ConceptId::from_bytes([0xd0; 16]);
const CAT: ConceptId = ConceptId::from_bytes([0xc0; 16]);
const DOG_EN: SenseId = SenseId::from_bytes([0x11; 16]);
const DOG_RU: SenseId = SenseId::from_bytes([0x12; 16]);
const DOG_SR: SenseId = SenseId::from_bytes([0x13; 16]);
const CAT_EN: SenseId = SenseId::from_bytes([0x21; 16]);
const CAT_RU: SenseId = SenseId::from_bytes([0x22; 16]);

fn tag(value: &str) -> LanguageTag {
    LanguageTag::new(value).expect("language tag")
}

/// Current `LanguageSet` {en, ru, sr-Latn} at [`CURRENT_VERSION`] for every owner.
struct Sets;

#[async_trait]
impl LanguageSetPort for Sets {
    async fn current_language_set(
        &self,
        _: ProductUserId,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        let set = LanguageSetSnapshot::new(
            LanguageSetId::from_bytes([0x5e; 16]),
            LanguageSetVersion::new(CURRENT_VERSION).expect("version"),
            vec![tag("en"), tag("ru"), tag("sr-Latn")],
        )
        .expect("language set");
        Ok(Some(set))
    }
}

/// Served senses with their Concept and language; any other sense is unknown.
struct Knowledge(HashMap<SenseId, (ConceptId, &'static str)>);

impl Knowledge {
    fn fixture() -> Self {
        Self(HashMap::from([
            (DOG_EN, (DOG, "en")),
            (DOG_RU, (DOG, "ru")),
            (DOG_SR, (DOG, "sr-Latn")),
            (CAT_EN, (CAT, "en")),
            (CAT_RU, (CAT, "ru")),
        ]))
    }
}

#[async_trait]
impl KnowledgeSelectionPort for Knowledge {
    async fn resolve_selection(
        &self,
        concept_id: ConceptId,
        sense_ids: &[SenseId],
    ) -> Result<SelectionVerdict, PortUnavailable> {
        let mut served = Vec::new();
        for sense_id in sense_ids {
            match self.0.get(sense_id) {
                Some((concept, language)) if *concept == concept_id => served.push(ServedSense {
                    sense_id: *sense_id,
                    language: (*language).to_owned(),
                }),
                _ => return Ok(SelectionVerdict::KnowledgeChanged),
            }
        }
        Ok(SelectionVerdict::Served(served))
    }
}

struct Harness {
    store: PgUnitStore,
    knowledge: Knowledge,
}

impl Harness {
    async fn save(&self, command: &SaveEntryCommand) -> Result<SavedEntry, SaveEntryError> {
        SaveEntry {
            store: &self.store,
            language_sets: &Sets,
            knowledge: &self.knowledge,
        }
        .execute(command)
        .await
    }
}

fn command(
    owner: ProductUserId,
    operation: u8,
    concept_id: ConceptId,
    picks: &[(&str, SenseId)],
) -> SaveEntryCommand {
    SaveEntryCommand {
        owner,
        operation_id: OperationId::from_bytes([operation; 16]),
        language_set_version: LanguageSetVersion::new(CURRENT_VERSION).expect("version"),
        typed_language: tag("en"),
        concept_id,
        selections: picks
            .iter()
            .map(|(language, sense)| (tag(language), *sense))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// Pool whose sessions run as the runtime `lewo_learning` role.
async fn learning_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_learning")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect lewo_learning pool")
}

/// Row counts of units, selections, operations, audit records and outbox events.
async fn stored(admin: &PgPool) -> Result<[i64; 5]> {
    let row: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM learning.learning_units),
                (SELECT count(*) FROM learning.unit_selections),
                (SELECT count(*) FROM learning.vocabulary_operations),
                (SELECT count(*) FROM learning.learning_audit_records),
                (SELECT count(*) FROM learning.learning_outbox)",
    )
    .fetch_one(admin)
    .await?;
    Ok([row.0, row.1, row.2, row.3, row.4])
}

/// Outbox events of `unit_id` whose type and payload are `{unit_id, sense_ids}`.
async fn created_events(
    admin: &PgPool,
    unit_id: LearningUnitId,
    senses: &[SenseId],
) -> Result<i64> {
    let senses: Vec<String> = senses.iter().map(|s| hex::encode(s.as_bytes())).collect();
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM learning.learning_outbox
          WHERE unit_id = $1::uuid
            AND event_type = 'LearningUnitCreatedV1' AND event_version = 1
            AND payload = pg_catalog.jsonb_build_object(
                  'unit_id', $1::uuid,
                  'sense_ids', (SELECT pg_catalog.jsonb_agg(s::uuid ORDER BY n)
                                  FROM unnest($2::text[]) WITH ORDINALITY AS t(s, n)))",
    )
    .bind(hex::encode(unit_id.as_bytes()))
    .bind(senses)
    .fetch_one(admin)
    .await?)
}

/// Seeds `count` units of distinct Concepts for `owner` directly in the table.
async fn seed_units(admin: &PgPool, owner: ProductUserId, count: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO learning.learning_units (unit_id, product_user_id, concept_id,
             language_set_id, language_set_version, typed_lang, created_at)
         SELECT gen_random_uuid(), $1::uuid, gen_random_uuid(), gen_random_uuid(), 2, 'en',
                now()
           FROM generate_series(1, $2::bigint)",
    )
    .bind(hex::encode(owner.as_bytes()))
    .bind(count)
    .execute(admin)
    .await
    .context("seed units")?;
    Ok(())
}

#[tokio::test]
async fn learning_save_entry_is_idempotent_rejects_without_storing_and_emits_one_event()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("learning_save_entry").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let admin = db.connect_pool().await?;
    let pool = learning_pool(&db).await?;
    let harness = Arc::new(Harness {
        store: PgUnitStore::new(pool.clone()),
        knowledge: Knowledge::fixture(),
    });
    let owner = ProductUserId::from_bytes([0xaa; 16]);

    // 100 concurrent retries of one operation id give one unit and one result.
    let first = command(owner, 1, DOG, &[("en", DOG_EN), ("ru", DOG_RU)]);
    let mut retries = JoinSet::new();
    for _ in 0..RETRIES {
        let harness = Arc::clone(&harness);
        let first = first.clone();
        retries.spawn(async move { harness.save(&first).await });
    }
    let results = retries.join_all().await;
    let saved = results[0].clone().expect("first save");
    assert!(saved.created);
    assert_eq!(saved.entry.concept_id, DOG);
    ensure!(
        results.iter().all(|result| *result == Ok(saved.clone())),
        "every retry replays the original result: {results:?}"
    );
    assert_eq!(stored(&admin).await?, [1, 2, 1, 1, 1]);
    assert_eq!(
        created_events(&admin, saved.entry.unit_id, &[DOG_EN, DOG_RU]).await?,
        1
    );

    // The same operation id with a changed payload conflicts (FM-004).
    let changed = command(owner, 1, DOG, &[("en", DOG_EN), ("sr-Latn", DOG_SR)]);
    assert_eq!(
        harness.save(&changed).await,
        Err(SaveEntryError::OperationConflict)
    );

    // Saving the same Concept again returns the existing unit without a new event.
    let again = harness
        .save(&command(
            owner,
            2,
            DOG,
            &[("en", DOG_EN), ("sr-Latn", DOG_SR)],
        ))
        .await
        .expect("duplicate concept");
    assert!(!again.created);
    assert_eq!(again.entry, saved.entry);
    assert_eq!(stored(&admin).await?, [1, 2, 2, 2, 1]);

    // Rejections store nothing (FM-002, FM-003, FR-005).
    let before = stored(&admin).await?;
    let mut stale = command(owner, 3, CAT, &[("en", CAT_EN), ("ru", CAT_RU)]);
    stale.language_set_version = LanguageSetVersion::new(CURRENT_VERSION - 1).expect("version");
    let rejected = [
        (stale, SaveEntryError::LanguageSetChanged),
        (
            command(owner, 4, CAT, &[("en", CAT_EN), ("ru", DOG_RU)]),
            SaveEntryError::KnowledgeChanged,
        ),
        (
            command(
                owner,
                5,
                CAT,
                &[("en", CAT_EN), ("ru", SenseId::from_bytes([0x99; 16]))],
            ),
            SaveEntryError::KnowledgeChanged,
        ),
        (
            command(owner, 6, CAT, &[("en", CAT_EN)]),
            SaveEntryError::NoTranslations,
        ),
    ];
    for (command, error) in rejected {
        assert_eq!(harness.save(&command).await, Err(error));
    }
    assert_eq!(stored(&admin).await?, before, "rejections store nothing");

    // A second Concept creates a second unit with its own event.
    let cat = harness
        .save(&command(owner, 7, CAT, &[("en", CAT_EN), ("ru", CAT_RU)]))
        .await
        .expect("second concept");
    assert!(cat.created);
    assert_eq!(
        created_events(&admin, cat.entry.unit_id, &[CAT_EN, CAT_RU]).await?,
        1
    );

    // The 10,000th unit is saved; the 10,001st is rejected and stores nothing (FM-006).
    let full = ProductUserId::from_bytes([0xbb; 16]);
    seed_units(&admin, full, LIMIT - 1).await?;
    let last = harness
        .save(&command(full, 8, DOG, &[("en", DOG_EN), ("ru", DOG_RU)]))
        .await
        .expect("10,000th unit");
    assert!(last.created);
    let before = stored(&admin).await?;
    assert_eq!(
        harness
            .save(&command(full, 9, CAT, &[("en", CAT_EN), ("ru", CAT_RU)]))
            .await,
        Err(SaveEntryError::VocabularyLimitReached)
    );
    assert_eq!(
        stored(&admin).await?,
        before,
        "the 10,001st unit stores nothing"
    );

    // Exactly one outbox event exists per unit created through save_entry.
    let per_unit: Vec<(String, i64)> = sqlx::query_as(
        "SELECT unit_id::text, count(*) FROM learning.learning_outbox
          GROUP BY unit_id ORDER BY unit_id",
    )
    .fetch_all(&admin)
    .await?;
    let mut created: Vec<String> = sqlx::query_scalar(
        "SELECT unit_id::text FROM learning.learning_units
          WHERE unit_id IN ($1::uuid, $2::uuid, $3::uuid)",
    )
    .bind(hex::encode(saved.entry.unit_id.as_bytes()))
    .bind(hex::encode(cat.entry.unit_id.as_bytes()))
    .bind(hex::encode(last.entry.unit_id.as_bytes()))
    .fetch_all(&admin)
    .await?;
    created.sort();
    assert_eq!(created.len(), 3);
    assert_eq!(
        per_unit,
        created.into_iter().map(|id| (id, 1)).collect::<Vec<_>>()
    );

    pool.close().await;
    admin.close().await;
    db.cleanup().await
}

const FLAG: &str = "A flag of a regiment or ship.";

/// `colour` is translated into Russian and Serbian Latin; `colours` has a structural
/// note that leads to `colour` and an own meaning translated only into Serbian Latin.
const SNAPSHOT: &str = r#"{"word":"colour","lang_code":"en","pos":"noun","senses":[{"glosses":["The property of light perceived as hue."]}],"translations":[{"code":"ru","word":"цвет"},{"code":"sh","word":"boja"}]}
{"word":"colours","lang_code":"en","pos":"noun","senses":[{"glosses":["plural of colour"],"form_of":[{"word":"colour"}]}]}
{"word":"colours","lang_code":"en","pos":"noun","senses":[{"glosses":["A flag of a regiment or ship."]}],"translations":[{"code":"sh","word":"zastava"}]}
"#;

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "sr-Latn")
    }
}

fn knowledge_tag(tag: &str) -> KnowledgeTag {
    KnowledgeTag::parse(tag, &Catalogue).expect("catalogue tag")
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

/// Imports and activates [`SNAPSHOT`] under the operator import role.
async fn import_and_activate(db: &IsolatedDatabase) -> Result<()> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(SNAPSHOT.as_bytes())?;
    let snapshot = encoder.finish()?;
    let digest = SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot)))
        .map_err(|e| anyhow!("{e}"))?;
    let label = VersionLabel::parse("own-meaning-save").map_err(|e| anyhow!("{e:?}"))?;
    let runtime =
        SnapshotImportRuntime::new(role_pool(db, "SET ROLE lewo_knowledge_import").await?);
    runtime
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .context("import snapshot")?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .map_err(|e| anyhow!("activate snapshot: {e:?}"))?;
    Ok(())
}

/// The selection port of the product, over the `knowledge` interface.
struct Selection(KnowledgeRuntime);

#[async_trait]
impl KnowledgeSelectionPort for Selection {
    async fn resolve_selection(
        &self,
        concept_id: ConceptId,
        sense_ids: &[SenseId],
    ) -> Result<SelectionVerdict, PortUnavailable> {
        let ids: Vec<KnowledgeSenseId> = sense_ids
            .iter()
            .map(|id| KnowledgeSenseId::from_bytes(*id.as_bytes()))
            .collect();
        let check = self
            .0
            .resolve_selection(KnowledgeConceptId::from_bytes(*concept_id.as_bytes()), &ids)
            .await
            .map_err(|_| PortUnavailable)?;
        Ok(match check {
            SelectionCheck::Confirmed(senses) => SelectionVerdict::Served(
                senses
                    .into_iter()
                    .map(|sense| ServedSense {
                        sense_id: SenseId::from_bytes(*sense.sense_id.as_bytes()),
                        language: sense.language,
                    })
                    .collect(),
            ),
            SelectionCheck::KnowledgeChanged => SelectionVerdict::KnowledgeChanged,
        })
    }
}

/// Lookup of the English `form` for a Russian speaker who also learns Serbian Latin.
async fn look_up(runtime: &KnowledgeLookupRuntime, form: &str) -> Result<LookupResult> {
    let request = LookupRequest {
        language: knowledge_tag("en"),
        form: form.to_owned(),
        native_language: knowledge_tag("ru"),
        requested_languages: vec![knowledge_tag("ru"), knowledge_tag("sr-Latn")],
    };
    runtime
        .lookup(&request)
        .await
        .map_err(|e| anyhow!("lookup {form}: {e:?}"))
}

/// Saves `meaning` with its typed sense and the preselected senses of `languages`.
async fn save_meaning(
    store: &PgUnitStore,
    selection: &Selection,
    owner: ProductUserId,
    operation: u8,
    meaning: &Meaning,
    languages: &[&str],
) -> Result<SavedEntry> {
    let mut selections = BTreeMap::from([(
        tag("en"),
        SenseId::from_bytes(*meaning.typed.sense_id.as_bytes()),
    )]);
    for language in languages {
        let sense = meaning
            .preselected
            .get(&knowledge_tag(language))
            .with_context(|| format!("preselected {language}: {meaning:#?}"))?;
        selections.insert(tag(language), SenseId::from_bytes(*sense.as_bytes()));
    }
    let command = SaveEntryCommand {
        owner,
        operation_id: OperationId::from_bytes([operation; 16]),
        language_set_version: LanguageSetVersion::new(CURRENT_VERSION).expect("version"),
        typed_language: tag("en"),
        concept_id: ConceptId::from_bytes(*meaning.concept_id.as_bytes()),
        selections,
    };
    SaveEntry {
        store,
        language_sets: &Sets,
        knowledge: selection,
    }
    .execute(&command)
    .await
    .map_err(|e| anyhow!("save {}: {e:?}", meaning.gloss_en.as_str()))
}

#[tokio::test]
async fn own_meaning_of_a_joined_result_is_saved_and_a_base_word_entry_is_unchanged() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("learning_save_entry_own_meaning")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    import_and_activate(&db).await?;
    let knowledge = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let lookups =
        dictionary_source::lookup_runtime(knowledge.clone(), None).map_err(|e| anyhow!("{e:?}"))?;
    let selection = Selection(KnowledgeRuntime::new(knowledge.clone()));
    let pool = learning_pool(&db).await?;
    let store = PgUnitStore::new(pool.clone());
    let owner = ProductUserId::from_bytes([0xcc; 16]);

    // An entry saved from the base word before the joined lookup.
    let colour = look_up(&lookups, "colour").await?;
    ensure!(
        colour.meanings.len() == 1,
        "one meaning of colour: {colour:#?}"
    );
    let base = save_meaning(&store, &selection, owner, 1, &colour.meanings[0], &["ru"]).await?;
    assert!(base.created);

    // `colours` has no Russian translation of its own, so its result is joined with
    // that of `colour`; its own meaning keeps its Serbian Latin translation.
    let colours = look_up(&lookups, "colours").await?;
    ensure!(
        colours
            .meanings
            .first()
            .is_some_and(|m| m.concept_id == colour.meanings[0].concept_id),
        "the base word's meaning comes first: {colours:#?}"
    );
    let own = colours
        .meanings
        .iter()
        .find(|m| m.typed.display_form == "colours" && m.gloss_en.as_str() == FLAG)
        .with_context(|| format!("own meaning of colours: {colours:#?}"))?;
    let serbian: Vec<&str> = own.translations[&knowledge_tag("sr-Latn")]
        .iter()
        .map(|view| view.display_form.as_str())
        .collect();
    assert_eq!(serbian, ["zastava"], "{own:#?}");

    // The own meaning is saved with its English and Serbian Latin senses (DM-002).
    let saved = save_meaning(&store, &selection, owner, 2, own, &["sr-Latn"]).await?;
    assert!(saved.created);
    assert_eq!(
        saved.entry.concept_id,
        ConceptId::from_bytes(*own.concept_id.as_bytes())
    );
    let serbian_sense = SenseId::from_bytes(*own.preselected[&knowledge_tag("sr-Latn")].as_bytes());
    assert_eq!(
        saved.entry.selections,
        BTreeMap::from([
            (
                tag("en"),
                SenseId::from_bytes(*own.typed.sense_id.as_bytes())
            ),
            (tag("sr-Latn"), serbian_sense),
        ])
    );
    assert_eq!(
        get_entry(&store, owner, saved.entry.unit_id).await,
        Ok(saved.entry.clone())
    );

    // The entry saved from the base word reads back unchanged.
    assert_eq!(
        get_entry(&store, owner, base.entry.unit_id).await,
        Ok(base.entry.clone())
    );

    pool.close().await;
    knowledge.close().await;
    db.cleanup().await
}
