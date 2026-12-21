//! Feature 018 lookup on fixture v1 (T031, AC-US1-001, AC-US1-003).
//!
//! Fixture v1 is imported and activated, then `lookup` runs over the PostgreSQL
//! store, quota ledger and `wiktionary-en-wiktextract` source as the runtime
//! `lewo_knowledge` role. English `dog` with set ru, en, fr yields the animal
//! meaning with cue `собака`; Russian `собака` reaches the same Concept. Every
//! served sense carries a Wiktionary entry URL and CC-BY-SA-4.0. Unknown forms
//! give `not_found`. An inflected form without a translation serves its base word.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{Cue, LookupRequest, LookupResult, Meaning, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::ports::store::LookupOutcome;
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::provenance::SourceId;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Fixture v1 labels the `dog` translation group "animal"; no gloss matches that
/// label, so `wiktextract-mapping/1` gives the group its own Concept with this gloss.
const ANIMAL_GLOSS: &str = "animal";
const LICENCE: &str = "CC-BY-SA-4.0";
const ENTRY_URL_PREFIX: &str = "https://en.wiktionary.org/wiki/";

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "fr")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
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

/// Imports and activates fixture v1 under the operator import role.
async fn activate_fixture_v1(db: &IsolatedDatabase) -> Result<()> {
    let runtime =
        SnapshotImportRuntime::new(role_pool(db, "SET ROLE lewo_knowledge_import").await?);
    let digest = String::from_utf8(fixture("v1.sha256")?)?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let label = VersionLabel::parse("fixture-v1").map_err(|e| anyhow::anyhow!("{e}"))?;
    let v1 = fixture("v1.jsonl.gz")?;
    runtime
        .import_wiktextract(v1.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .context("import fixture v1")?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .context("activate fixture v1")?;
    Ok(())
}

fn request(language: &str, form: &str) -> LookupRequest {
    LookupRequest {
        language: lang(language),
        form: form.to_owned(),
        native_language: lang("ru"),
        requested_languages: vec![lang("ru"), lang("en"), lang("fr")],
    }
}

fn animal(result: &LookupResult) -> Result<&Meaning> {
    result
        .meanings
        .iter()
        .find(|meaning| meaning.gloss_en.as_str() == ANIMAL_GLOSS)
        .with_context(|| format!("no animal meaning in {result:#?}"))
}

/// Every served sense carries a Wiktionary entry URL under CC-BY-SA-4.0.
fn assert_attributed(result: &LookupResult) -> Result<()> {
    for meaning in &result.meanings {
        let views = std::iter::once(&meaning.typed).chain(meaning.translations.values().flatten());
        for view in views {
            ensure!(
                !view.provenance.is_empty(),
                "sense {:?} has no provenance",
                view.sense_id
            );
            for entry in &view.provenance {
                ensure!(entry.source_id.as_str() == WIKTIONARY_SOURCE_ID);
                ensure!(
                    entry.licence.as_str() == LICENCE,
                    "licence {}",
                    entry.licence.as_str()
                );
                let url = entry.attribution_url.as_str();
                ensure!(
                    url.len() > ENTRY_URL_PREFIX.len() && url.starts_with(ENTRY_URL_PREFIX),
                    "attribution is not an entry URL: {url}"
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn knowledge_lookup_on_fixture_v1_serves_attributed_shared_concepts() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_lookup").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(WiktionarySource::new(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;

    // English `dog` with set ru, en, fr: the animal meaning with cue `собака`.
    let dog = lookup(&store, &quota, &registry, &request("en", "dog"))
        .await
        .map_err(|e| anyhow::anyhow!("lookup dog: {e:?}"))?;
    assert_eq!(dog.outcome, LookupOutcome::Found, "{dog:#?}");
    let dog_animal = animal(&dog)?;
    assert_eq!(
        dog_animal.cue,
        Cue::Native {
            language: lang("ru"),
            text: "собака".to_owned()
        }
    );
    assert_eq!(dog_animal.typed.display_form, "dog");
    assert!(
        dog_animal.translations.contains_key(&lang("fr")),
        "animal meaning has a French sense: {dog_animal:#?}"
    );
    assert!(dog_animal.missing_languages.is_empty());
    assert!(
        dog_animal.typed.provenance.iter().any(|entry| {
            entry.attribution_url.as_str() == "https://en.wiktionary.org/wiki/dog"
        }),
        "dog sense links its Wiktionary entry: {:?}",
        dog_animal.typed.provenance
    );
    assert_attributed(&dog)?;

    // Russian `собака` reaches the same Concept.
    let sobaka = lookup(&store, &quota, &registry, &request("ru", "собака"))
        .await
        .map_err(|e| anyhow::anyhow!("lookup собака: {e:?}"))?;
    assert_ne!(sobaka.outcome, LookupOutcome::NotFound, "{sobaka:#?}");
    let sobaka_animal = animal(&sobaka)?;
    assert_eq!(sobaka_animal.concept_id, dog_animal.concept_id);
    assert_eq!(sobaka_animal.typed.display_form, "собака");
    assert!(
        sobaka_animal
            .translations
            .get(&lang("en"))
            .is_some_and(|views| views.iter().any(|view| view.display_form == "dog")),
        "собака reaches English dog: {sobaka_animal:#?}"
    );
    assert_attributed(&sobaka)?;

    // Unknown forms give not_found, in the entry language and in a translation one.
    for (language, form) in [("en", "zzyzx"), ("ru", "несуществующее")] {
        let unknown = lookup(&store, &quota, &registry, &request(language, form))
            .await
            .map_err(|e| anyhow::anyhow!("lookup {form}: {e:?}"))?;
        assert_eq!(unknown.outcome, LookupOutcome::NotFound, "{unknown:#?}");
        assert!(unknown.meanings.is_empty());
    }

    // `dogs` and `houndes` have only untranslated senses that name a base word.
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    for (key, form, base) in [("90:s0", "dogs", "dog"), ("91:s0", "houndes", "zzyzx")] {
        sqlx::query(
            "INSERT INTO knowledge.l0_entry_senses
                 (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                  concept_key, base_form)
             SELECT source_version_id, $1, 'en', $2, $2, 'noun', 'plural', $2, $3
             FROM knowledge.source_versions WHERE status = 'active'",
        )
        .bind(key)
        .bind(form)
        .bind(base)
        .execute(&operator)
        .await
        .with_context(|| format!("insert inflected {form}"))?;
    }
    // Asked twice, so the second answer comes from the knowledge base.
    for _ in 0..2 {
        let dogs = lookup(&store, &quota, &registry, &request("en", "dogs"))
            .await
            .map_err(|e| anyhow::anyhow!("lookup dogs: {e:?}"))?;
        assert_eq!(dogs, dog, "dogs serves the stored result of dog");
    }
    // A base word without a translation changes nothing.
    let houndes = lookup(&store, &quota, &registry, &request("en", "houndes"))
        .await
        .map_err(|e| anyhow::anyhow!("lookup houndes: {e:?}"))?;
    assert_eq!(houndes.outcome, LookupOutcome::Partial, "{houndes:#?}");
    assert_eq!(houndes.meanings[0].typed.display_form, "houndes");
    Ok(())
}
