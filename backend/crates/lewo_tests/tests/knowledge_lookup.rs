//! Feature 018 lookup on fixture v1 (T031, AC-US1-001, AC-US1-003).
//!
//! Fixture v1 is imported and activated, then `lookup` runs over the PostgreSQL
//! store, quota ledger and `wiktionary-en-wiktextract` source as the runtime
//! `lewo_knowledge` role. English `dog` with set ru, en, sr-Latn yields the animal
//! meaning with cue `собака`; Russian `собака` reaches the same Concept. Every
//! served sense carries a Wiktionary entry URL and CC-BY-SA-4.0. Unknown forms
//! give `not_found`. An inflected form without a translation serves its base word.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{Cue, LookupRequest, LookupResult, Meaning, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::ports::source::{
    FormLink, FormLinkKind, SourceAnswer, SourceDeclaration, SourceError, SourceRequest,
};
use knowledge::application::ports::store::{KnowledgeStoreError, LexemeRecord, LookupOutcome};
use knowledge::application::registry::SourceRegistry;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::lexeme::SubjectType;
use knowledge::domain::normalization::normalize;
use knowledge::domain::provenance::{Derivation, RuleVersion, SourceId};
use knowledge::domain::sense::{Gloss, SenseId};
use knowledge::infrastructure::knowledge_repository::PgKnowledgeRepository;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Fixture v1 labels the `dog` translation group "animal"; no gloss matches that
/// label, so `wiktextract-mapping/1` gives the group its own Concept with this gloss.
const ANIMAL_GLOSS: &str = "animal";
const LICENCE: &str = "CC-BY-SA-4.0";
const ENTRY_URL_PREFIX: &str = "https://en.wiktionary.org/wiki/";

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru" | "sr-Latn")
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
        requested_languages: vec![lang("ru"), lang("en"), lang("sr-Latn")],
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
        Arc::new(dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;

    // English `dog` with set ru, en, sr-Latn: the animal meaning with cue `собака`.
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
        dog_animal.translations.contains_key(&lang("sr-Latn")),
        "animal meaning has a Serbian sense: {dog_animal:#?}"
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

    // `dogs` and `houndes` have only untranslated senses that name a base word. Each
    // sense is a structural note (feature 028 FR-002), so `dogs` has no own meaning.
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    for (key, form, base) in [("90:s0", "dogs", "dog"), ("91:s0", "houndes", "zzyzx")] {
        sqlx::query(
            "INSERT INTO knowledge.l0_entry_senses
                 (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                  concept_key, base_form)
             SELECT source_version_id, $1, 'en', $2, $2, 'noun', 'plural of ' || $3, $2, $3
             FROM knowledge.source_versions WHERE status = 'active'",
        )
        .bind(key)
        .bind(form)
        .bind(base)
        .execute(&operator)
        .await
        .with_context(|| format!("insert inflected {form}"))?;
    }
    // Feature 021 ADR 0001: `собака` has no L1 record, so its lookup above asked the
    // source and refreshed the retrieval time of the senses it shares with `dog`.
    // `dogs` is compared with `dog` as stored now; `dog` has L1 records, so this
    // lookup is served from the knowledge base.
    let dog = lookup(&store, &quota, &registry, &request("en", "dog"))
        .await
        .map_err(|e| anyhow::anyhow!("lookup dog again: {e:?}"))?;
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

/// Feature 020 FR-004: the source finds an L0 translation by its match key or its
/// search key. A stored `соба́ка` row is reached by `собака`, and the fixture's
/// `собака` row, which has no search key, is still reached as before.
#[tokio::test]
async fn wiktionary_source_finds_l0_rows_by_lookup_key_or_search_key() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_search_key")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              entry AS (
                INSERT INTO knowledge.l0_entry_senses
                    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                     concept_key)
                SELECT source_version_id, '92:s0', 'en', 'hound', 'hound', 'noun',
                       'a hunting dog', 'hound-k'
                FROM v)
         INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, search_key, display_form,
              variant_tags)
         SELECT source_version_id, 'hound-k', 'ru', 'соба\u{301}ка', 'собака', 'соба\u{301}ка', '{}'
         FROM v",
    )
    .execute(&operator)
    .await
    .context("insert stressed translation")?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let source = dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let forms = |key: &str| {
        let request = SourceRequest {
            language: lang("ru"),
            lookup_key: key.to_owned(),
            target_languages: vec![lang("en")],
        };
        let source = &source;
        async move {
            let answer = source
                .lookup(&request)
                .await
                .map_err(|e| anyhow::anyhow!("source lookup: {e:?}"))?;
            Ok::<_, anyhow::Error>(
                answer
                    .senses
                    .into_iter()
                    .map(|sense| (sense.source_sense_key, sense.display_form))
                    .collect::<Vec<_>>(),
            )
        }
    };

    let sobaka = forms("собака").await?;
    assert!(
        sobaka.contains(&("hound-k".to_owned(), "соба\u{301}ка".to_owned())),
        "the stressed row is found by its search key: {sobaka:?}"
    );
    assert!(
        sobaka
            .iter()
            .any(|(key, form)| key != "hound-k" && form == "собака"),
        "the row without a search key is found as before: {sobaka:?}"
    );
    // The match key still reaches the stressed row only.
    assert_eq!(
        forms("соба\u{301}ка").await?,
        vec![("hound-k".to_owned(), "соба\u{301}ка".to_owned())]
    );
    Ok(())
}

/// Feature 025 FR-004: `form_links` returns the links of a form to its full words as
/// alternative links with the gloss of the linking sense. The word named by most senses
/// comes first, then the one named earliest in the file; a sense without a link and a
/// word without links give nothing.
#[tokio::test]
async fn wiktionary_source_returns_alternative_links_in_order_with_glosses() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_alternative_forms")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              alternative_of)
         SELECT source_version_id, t.key, 'en', t.form, t.form, t.pos, t.gloss, t.full_word
         FROM knowledge.source_versions,
              (VALUES ('94:s0', 'fone', 'noun', 'Abbreviation of foehn.', 'foehn'),
                      ('95:s0', 'fone', 'noun', 'Alternative spelling of phone.', 'phone'),
                      ('95:s1', 'fone', 'verb', 'Alternative spelling of phone; to call.',
                       'phone'),
                      ('95:s2', 'fone', 'noun', 'A sense of its own.', NULL),
                      ('96:s0', 'tho', 'adv', 'Alternative form of though.', 'though'),
                      ('97:s0', 'tho', 'pron', 'Alternative form of thou.', 'thou'))
              AS t (key, form, pos, gloss, full_word)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert alternative forms")?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let source = dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let links = |key: &'static str| {
        let source = &source;
        async move {
            let found = source
                .form_links(&lang("en"), key)
                .await
                .map_err(|e| anyhow::anyhow!("form links of {key}: {e:?}"))?;
            ensure!(
                found
                    .iter()
                    .all(|link| link.kind == FormLinkKind::Alternative),
                "only alternative links: {found:?}"
            );
            Ok::<_, anyhow::Error>(
                found
                    .into_iter()
                    .map(|link| (link.word, link.gloss.as_str().to_owned()))
                    .collect::<Vec<_>>(),
            )
        }
    };
    let pairs = |expected: &[(&str, &str)]| -> Vec<(String, String)> {
        expected
            .iter()
            .map(|&(word, gloss)| (word.to_owned(), gloss.to_owned()))
            .collect()
    };

    assert_eq!(
        links("fone").await?,
        pairs(&[
            ("phone", "Alternative spelling of phone."),
            ("phone", "Alternative spelling of phone; to call."),
            ("foehn", "Abbreviation of foehn."),
        ]),
        "the word named by most senses comes first, each link with its gloss"
    );
    assert_eq!(
        links("tho").await?,
        pairs(&[
            ("though", "Alternative form of though."),
            ("thou", "Alternative form of thou."),
        ]),
        "equally named words keep the order of the file"
    );
    assert_eq!(links("dog").await?, pairs(&[]), "a word without links");
    Ok(())
}

/// Feature 028 data-model.md, Form link: one read returns the links of a form with
/// kind, word and gloss of the linking sense. Inflections come before alternatives;
/// inside each kind the word that most senses name comes first, then the one named
/// earliest in the file, then source order. A row with both columns gives two links.
#[tokio::test]
async fn wiktionary_source_returns_form_links_by_kind_in_order_with_glosses() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_form_links")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              base_form, alternative_of)
         SELECT source_version_id, t.key, 'en', 'colours', 'colours', t.pos, t.gloss,
                t.base, t.full_word
         FROM knowledge.source_versions,
              (VALUES ('93:s0', 'noun', 'plural of color; alternative spelling of colors',
                       'color', 'colors'),
                      ('93:s1', 'verb',
                       'third-person singular simple present indicative of colour',
                       'colour', NULL),
                      ('94:s0', 'noun', 'Alternative form of kolours.', NULL, 'kolours'),
                      ('94:s1', 'noun', 'A sense of its own.', NULL, NULL),
                      ('95:s0', 'noun', 'plural of colour', 'colour', NULL))
              AS t (key, pos, gloss, base, full_word)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert form links")?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let source = dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let links = |key: &'static str| {
        let source = &source;
        async move {
            let found = source
                .form_links(&lang("en"), key)
                .await
                .map_err(|e| anyhow::anyhow!("form links of {key}: {e:?}"))?;
            Ok::<_, anyhow::Error>(
                found
                    .into_iter()
                    .map(|link| (link.kind, link.word, link.gloss.as_str().to_owned()))
                    .collect::<Vec<_>>(),
            )
        }
    };

    let both = "plural of color; alternative spelling of colors";
    assert_eq!(
        links("colours").await?,
        vec![
            (
                FormLinkKind::Inflection,
                "colour".to_owned(),
                "third-person singular simple present indicative of colour".to_owned()
            ),
            (
                FormLinkKind::Inflection,
                "colour".to_owned(),
                "plural of colour".to_owned()
            ),
            (
                FormLinkKind::Inflection,
                "color".to_owned(),
                both.to_owned()
            ),
            (
                FormLinkKind::Alternative,
                "colors".to_owned(),
                both.to_owned()
            ),
            (
                FormLinkKind::Alternative,
                "kolours".to_owned(),
                "Alternative form of kolours.".to_owned()
            ),
        ],
        "inflections first; the base word named by most senses leads; equally named full \
         words keep the order of the file; the row with both columns gives two links"
    );
    assert_eq!(links("dog").await?, Vec::new(), "a word without links");
    Ok(())
}

/// Feature 025 FR-004, FR-005 (AC-US1-001, AC-US1-002, AC-US1-004): a form without
/// a native-language translation serves its full word's meanings first, then its own
/// meanings without its structural notes (feature 028 FR-001 to FR-003), with the
/// outcome of the joined list. A full word
/// without a translation gives way to the next one or to the typed result; two words
/// naming each other end; a word with its own translation is served as before. An
/// inflection reaches the full word of its base word (AC-US1-003), also when the base
/// word is translated only into a language other than the native one.
#[tokio::test]
async fn lookup_serves_full_word_meanings_before_the_form_own_ones() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_full_words")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let look = |form: &'static str| {
        let (store, quota, registry) = (&store, &quota, &registry);
        async move {
            lookup(store, quota, registry, &request("en", form))
                .await
                .map_err(|e| anyhow::anyhow!("lookup {form}: {e:?}"))
        }
    };
    // `dog` with its own translation is served before any link exists.
    let dog_before = look("dog").await?;

    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, alternative_of)
         SELECT source_version_id, t.key, 'en', t.form, t.form, t.pos, t.gloss, t.concept,
                t.full_word
         FROM knowledge.source_versions,
              (VALUES ('100:s0', 'tarp', 'noun', 'Clipping of tarpaulin.', 'c-tarp-clip',
                       'tarpaulin'),
                      ('100:s1', 'tarp', 'verb', 'To cover with a tarpaulin.', 'c-tarp-verb',
                       NULL),
                      ('101:s0', 'tarpaulin', 'noun', 'A heavy waterproof cloth.',
                       'c-tarpaulin', NULL),
                      ('102:s0', 'chav', 'noun', 'Alternative form of chavvy.', 'c-chav',
                       'chavvy'),
                      ('103:s0', 'chavvy', 'noun', 'A young lout.', 'c-chavvy', NULL),
                      ('104:s0', 'nite', 'noun', 'Alternative spelling of nyte.', 'c-nite-1',
                       'nyte'),
                      ('104:s1', 'nite', 'noun', 'Alternative spelling of nyte; dark.',
                       'c-nite-2', 'nyte'),
                      ('104:s2', 'nite', 'noun', 'Alternative spelling of night.', 'c-nite-3',
                       'night'),
                      ('105:s0', 'nyte', 'noun', 'An old night.', 'c-nyte', NULL),
                      ('106:s0', 'night', 'noun', 'The time of darkness.', 'c-night', NULL),
                      ('107:s0', 'tix', 'noun', 'Alternative form of tics.', 'c-tix', 'tics'),
                      ('108:s0', 'tics', 'noun', 'Alternative form of tix.', 'c-tics', 'tix'),
                      ('109:s0', 'dog', 'noun', 'Alternative form of dogge.', 'c-dog-alt',
                       'dogge'),
                      ('110:s0', 'dogge', 'noun', 'An old dog.', 'c-dogge', NULL))
              AS t (key, form, pos, gloss, concept, full_word)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert forms and full words")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, t.lang, t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-tarpaulin', 'ru', 'брезент'), ('c-tarpaulin', 'sr-Latn', 'cerada'),
                      ('c-night', 'ru', 'ночь'), ('c-dogge', 'ru', 'псина'))
              AS t (concept, lang, form)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert translations of full words")?;

    // `tarp`: the meaning of `tarpaulin` first with its cue, then the verb; the clipping
    // sense is not listed. Both translations make the joined list `found`.
    let tarp = look("tarp").await?;
    let forms: Vec<(&str, &str)> = tarp
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.as_str(), m.gloss_en.as_str()))
        .collect();
    assert_eq!(
        forms,
        [
            ("tarpaulin", "A heavy waterproof cloth."),
            ("tarp", "To cover with a tarpaulin."),
        ],
        "{tarp:#?}"
    );
    assert_eq!(
        tarp.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "брезент".to_owned()
        }
    );
    assert_eq!(tarp.outcome, LookupOutcome::Found, "{tarp:#?}");
    assert_attributed(&tarp)?;

    // A full word without a translation leaves the typed result, link sense included.
    let chav = look("chav").await?;
    assert_eq!(chav.outcome, LookupOutcome::Partial, "{chav:#?}");
    let chav_forms: Vec<&str> = chav
        .meanings
        .iter()
        .map(|m| m.typed.display_form.as_str())
        .collect();
    assert_eq!(chav_forms, ["chav"], "{chav:#?}");

    // `nyte`, named by most senses, has no translation, so `night` is tried next.
    let nite = look("nite").await?;
    assert_eq!(nite.meanings[0].typed.display_form, "night", "{nite:#?}");
    assert_eq!(
        nite.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "ночь".to_owned()
        }
    );
    // Feature 028 FR-002, FR-003: the two notes of `nite` are left out, but its linked
    // sense that adds "dark" explains itself, so it stays as an own meaning.
    assert_eq!(
        listed(&nite),
        [
            ("night", "The time of darkness."),
            ("nite", "Alternative spelling of nyte; dark."),
        ],
        "{nite:#?}"
    );

    // Two words naming each other: each lookup ends with its own result.
    for form in ["tix", "tics"] {
        let found = look(form).await?;
        assert_eq!(found.outcome, LookupOutcome::Partial, "{found:#?}");
        assert!(
            found.meanings.iter().all(|m| m.typed.display_form == form),
            "{found:#?}"
        );
    }

    // `dog` has its own translation, so its link to `dogge` is not followed.
    assert_eq!(look("dog").await?, dog_before);

    // AC-US1-003, feature 028 FR-001, FR-003: `tarps` → its base word `tarp` → its full
    // word `tarpaulin`. The joined list holds the meaning of `tarpaulin`, then the own
    // verb of the base word, then the own meaning of `tarps`; the notes of `tarps` and
    // `tarp` are not listed.
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, base_form)
         SELECT source_version_id, t.key, 'en', 'tarps', 'tarps', 'noun', t.gloss, t.concept,
                t.base
         FROM knowledge.source_versions,
              (VALUES ('111:s0', 'plural of tarp', 'c-tarps', 'tarp'),
                      ('111:s1', 'Sailors, in slang.', 'c-tarps-sailors', NULL))
              AS t (key, gloss, concept, base)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert tarps")?;
    let tarps = look("tarps").await?;
    assert_eq!(
        listed(&tarps),
        [
            ("tarpaulin", "A heavy waterproof cloth."),
            ("tarp", "To cover with a tarpaulin."),
            ("tarps", "Sailors, in slang."),
        ],
        "{tarps:#?}"
    );
    assert_eq!(
        tarps.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "брезент".to_owned()
        }
    );
    assert_eq!(tarps.outcome, LookupOutcome::Found, "{tarps:#?}");

    // A base word translated only into Serbian does not stop the search: `vets` →
    // `vet` → `veterinarian` reaches the Russian translation of the full word.
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, alternative_of, base_form)
         SELECT source_version_id, t.key, 'en', t.form, t.form, t.pos, t.gloss, t.concept,
                t.full_word, t.base
         FROM knowledge.source_versions,
              (VALUES ('112:s0', 'vet', 'noun', 'Clipping of veterinarian.', 'c-vet-clip',
                       'veterinarian', NULL),
                      ('112:s1', 'vet', 'verb', 'To check carefully.', 'c-vet-verb', NULL,
                       NULL),
                      ('113:s0', 'veterinarian', 'noun', 'An animal doctor.',
                       'c-veterinarian', NULL, NULL),
                      ('114:s0', 'vets', 'noun', 'plural of vet', 'c-vets', NULL, 'vet'))
              AS t (key, form, pos, gloss, concept, full_word, base)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert vets")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, t.lang, t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-vet-verb', 'sr-Latn', 'proveriti'), ('c-veterinarian', 'ru', 'ветеринар'))
              AS t (concept, lang, form)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert translations of vet")?;
    let vets = look("vets").await?;
    let vets_forms: Vec<(&str, &str)> = vets
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.as_str(), m.gloss_en.as_str()))
        .collect();
    assert_eq!(
        vets_forms,
        [
            ("veterinarian", "An animal doctor."),
            ("vet", "To check carefully."),
        ],
        "{vets:#?}"
    );
    assert_eq!(
        vets.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "ветеринар".to_owned()
        }
    );
    assert_eq!(vets.outcome, LookupOutcome::Found, "{vets:#?}");
    Ok(())
}

/// The Wiktionary source whose read of form links fails (feature 028 FM-001).
struct FailingLinks(WiktionarySource);

#[async_trait]
impl KnowledgeSource for FailingLinks {
    fn declaration(&self) -> &SourceDeclaration {
        self.0.declaration()
    }

    fn mapping_rule(&self) -> &str {
        self.0.mapping_rule()
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        self.0.lookup(request).await
    }

    async fn form_links(&self, _: &LanguageTag, _: &str) -> Result<Vec<FormLink>, SourceError> {
        Err(SourceError::Unavailable)
    }
}

/// Display form and gloss of each meaning, in result order.
fn listed(result: &LookupResult) -> Vec<(&str, &str)> {
    result
        .meanings
        .iter()
        .map(|m| (m.typed.display_form.as_str(), m.gloss_en.as_str()))
        .collect()
}

/// Feature 028 FR-001, FR-003, FM-001: when a base word answers, the result holds its
/// meanings and then the typed form's own meaning, without the structural note
/// (AC-US1-001, AC-US1-003). A form with its own native-language translation and a
/// form whose base word has no useful translation keep their result, notes included
/// (AC-US1-004, AC-US1-005). A failed read of links names no base word, so the typed
/// form's result is served with every meaning.
#[tokio::test]
async fn lookup_keeps_the_own_meanings_of_a_form_whose_base_word_answers() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_own_meanings")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, base_form)
         SELECT source_version_id, t.key, 'en', t.form, t.form, 'noun', t.gloss, t.concept,
                t.base
         FROM knowledge.source_versions,
              (VALUES ('120:s0', 'colours', 'plural of colour', 'c-colours-note', 'colour'),
                      ('120:s1', 'colours', 'Flag denoting the nationality of a vessel',
                       'c-colours-flag', NULL),
                      ('121:s0', 'colour', 'The spectral composition of visible light.',
                       'c-colour', NULL),
                      ('122:s0', 'hues', 'plural of hue', 'c-hues-note', 'hue'),
                      ('122:s1', 'hues', 'Shades of one colour.', 'c-hues', NULL),
                      ('123:s0', 'hue', 'A colour.', 'c-hue', NULL),
                      ('124:s0', 'gleams', 'plural of gleam', 'c-gleams-note', 'gleam'),
                      ('124:s1', 'gleams', 'Faint glints.', 'c-gleams', NULL),
                      ('125:s0', 'gleam', 'A faint light.', 'c-gleam', NULL))
              AS t (key, form, gloss, concept, base)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert forms and base words")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, t.lang, t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-colour', 'ru', 'цвет'), ('c-hues', 'ru', 'оттенки'),
                      ('c-hue', 'ru', 'оттенок'))
              AS t (concept, lang, form)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert translations")?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let wiktionary =
        || dictionary_source::source(pool.clone()).map_err(|e| anyhow::anyhow!("{e:?}"));
    let source: Arc<dyn KnowledgeSource> = Arc::new(wiktionary()?);
    let linked = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let failing: Arc<dyn KnowledgeSource> = Arc::new(FailingLinks(wiktionary()?));
    let failing = SourceRegistry::build(&order, &[failing]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let look = |which: &'static str, form: &'static str| {
        let (store, quota) = (&store, &quota);
        let registry = if which == "failing" {
            &failing
        } else {
            &linked
        };
        async move {
            lookup(store, quota, registry, &request("en", form))
                .await
                .map_err(|e| anyhow::anyhow!("lookup {form}: {e:?}"))
        }
    };
    // Untranslated meanings of one word with equal support keep no fixed order.
    let sorted = |result: &LookupResult| {
        let mut listed: Vec<(String, String)> = listed(result)
            .into_iter()
            .map(|(form, gloss)| (form.to_owned(), gloss.to_owned()))
            .collect();
        listed.sort();
        listed
    };
    let pairs = |expected: &[(&str, &str)]| -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(form, gloss)| ((*form).to_owned(), (*gloss).to_owned()))
            .collect()
    };

    // FM-001 first, before any lookup of `colours` is stored: the typed form's result
    // with the note, because no base word is named.
    let unlinked = look("failing", "colours").await?;
    assert_eq!(
        sorted(&unlinked),
        pairs(&[
            ("colours", "Flag denoting the nationality of a vessel"),
            ("colours", "plural of colour"),
        ]),
        "{unlinked:#?}"
    );
    assert_eq!(unlinked.outcome, LookupOutcome::Partial, "{unlinked:#?}");

    // AC-US1-001, AC-US1-003: the translated meaning of `colour` first, then the own
    // meaning of `colours`; the note is not listed.
    let colours = look("wiktionary", "colours").await?;
    assert_eq!(
        listed(&colours),
        [
            ("colour", "The spectral composition of visible light."),
            ("colours", "Flag denoting the nationality of a vessel"),
        ],
        "{colours:#?}"
    );
    assert_eq!(
        colours.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "цвет".to_owned()
        }
    );
    // ru is covered, sr-Latn of the request is not.
    assert_eq!(colours.outcome, LookupOutcome::Partial, "{colours:#?}");
    assert_attributed(&colours)?;

    // AC-US1-004: `hues` has its own Russian translation, so its base word is not
    // asked and its note stays.
    let hues = look("wiktionary", "hues").await?;
    assert_eq!(
        listed(&hues),
        [("hues", "Shades of one colour."), ("hues", "plural of hue")],
        "{hues:#?}"
    );

    // AC-US1-005: `gleam` has no translation either, so `gleams` keeps its result.
    let gleams = look("wiktionary", "gleams").await?;
    assert_eq!(
        sorted(&gleams),
        pairs(&[("gleams", "Faint glints."), ("gleams", "plural of gleam")]),
        "{gleams:#?}"
    );
    assert_eq!(gleams.outcome, LookupOutcome::Partial, "{gleams:#?}");
    Ok(())
}

/// Feature 028 FR-001, FR-003, FR-004: a base word translated only into Serbian is the
/// earlier result. When a later full word answers in the native language, its own
/// meanings follow those of the full word; when no later step answers, they are
/// joined with the typed form's own meanings. Notes of the typed form and of that base
/// word are not listed.
#[tokio::test]
async fn lookup_keeps_the_earlier_result_of_a_base_word_with_serbian_only() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_earlier_result")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "INSERT INTO knowledge.l0_entry_senses
             (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
              concept_key, alternative_of, base_form)
         SELECT source_version_id, t.key, 'en', t.form, t.form, 'noun', t.gloss, t.concept,
                t.full_word, t.base
         FROM knowledge.source_versions,
              (VALUES ('130:s0', 'gaols', 'plural of gaol', 'c-gaols-note', NULL, 'gaol'),
                      ('130:s1', 'gaols', 'Alternative spelling of jails.', 'c-gaols-alt',
                       'jails', NULL),
                      ('130:s2', 'gaols', 'Old prisons, in slang.', 'c-gaols-own', NULL,
                       NULL),
                      ('131:s0', 'gaol', 'A prison.', 'c-gaol', NULL, NULL),
                      ('132:s0', 'jails', 'Places of confinement.', 'c-jails', NULL, NULL),
                      ('133:s0', 'byres', 'plural of byre', 'c-byres-note', NULL, 'byre'),
                      ('133:s1', 'byres', 'Cattle stalls, in slang.', 'c-byres-own', NULL,
                       NULL),
                      ('134:s0', 'byre', 'A cow shed.', 'c-byre', NULL, NULL),
                      ('134:s1', 'byre', 'Alternative form of bire.', 'c-byre-alt', 'bire',
                       NULL),
                      ('135:s0', 'bire', 'An old shed.', 'c-bire', NULL, NULL))
              AS t (key, form, gloss, concept, full_word, base)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert forms, base words and full words")?;
    sqlx::query(
        "INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, t.concept, t.lang, t.form, t.form, '{}'
         FROM knowledge.source_versions,
              (VALUES ('c-gaol', 'sr-Latn', 'zatvor'), ('c-jails', 'ru', 'тюрьмы'),
                      ('c-byre', 'sr-Latn', 'štala'))
              AS t (concept, lang, form)
         WHERE status = 'active'",
    )
    .execute(&operator)
    .await
    .context("insert translations")?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let look = |form: &'static str| {
        let (store, quota, registry) = (&store, &quota, &registry);
        async move {
            lookup(store, quota, registry, &request("en", form))
                .await
                .map_err(|e| anyhow::anyhow!("lookup {form}: {e:?}"))
        }
    };

    // `gaols` → base word `gaol` (Serbian only), then its full word `jails` (Russian):
    // the full word, the earlier result, then the own meaning of `gaols`.
    let gaols = look("gaols").await?;
    assert_eq!(
        listed(&gaols),
        [
            ("jails", "Places of confinement."),
            ("gaol", "A prison."),
            ("gaols", "Old prisons, in slang."),
        ],
        "{gaols:#?}"
    );
    assert_eq!(
        gaols.meanings[0].cue,
        Cue::Native {
            language: lang("ru"),
            text: "тюрьмы".to_owned()
        }
    );
    assert_eq!(gaols.outcome, LookupOutcome::Found, "{gaols:#?}");
    assert_attributed(&gaols)?;

    // `byres` → `byre` (Serbian only) → its full word `bire` without a translation: no
    // later step answers, so the earlier result is joined with the own meaning of
    // `byres`. The note of `byre` is not listed.
    let byres = look("byres").await?;
    assert_eq!(
        listed(&byres),
        [
            ("byre", "A cow shed."),
            ("byres", "Cattle stalls, in slang."),
        ],
        "{byres:#?}"
    );
    assert_eq!(byres.outcome, LookupOutcome::Partial, "{byres:#?}");
    Ok(())
}

/// Feature 020 FR-008: the source answers a derived L0 row with its rule and the
/// Cyrillic form it comes from, whether the row is the looked-up form or a
/// translation. Listed rows and English entry forms answer with none.
#[tokio::test]
async fn wiktionary_source_answers_derived_rows_with_rule_and_cyrillic_form() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_derivation")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              entry AS (
                INSERT INTO knowledge.l0_entry_senses
                    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                     concept_key)
                SELECT source_version_id, '93:s0', 'en', 'love', 'love', 'noun',
                       'strong affection', 'love-k'
                FROM v)
         INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags,
              position, derivation, derived_from)
         SELECT source_version_id, 'love-k', t.lang, t.key, t.form, '{}', t.position,
                t.derivation, t.derived_from
         FROM v, (VALUES ('sr-Cyrl', 'љубав', 'љубав', 0, NULL, NULL),
                         ('sr-Latn', 'ljubav', 'ljubav', 1, 'sr-cyrl-latn/1', 'љубав'))
              AS t (lang, key, form, position, derivation, derived_from)",
    )
    .execute(&operator)
    .await
    .context("insert derived translation")?;

    let catalogue = |tag: &str| {
        LanguageTag::parse(tag, &SerbianCatalogue).map_err(|e| anyhow::anyhow!("{e:?}"))
    };
    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let source = dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let ask = |language: &str, key: &str, targets: &[&str]| -> Result<SourceRequest> {
        Ok(SourceRequest {
            language: catalogue(language)?,
            lookup_key: key.to_owned(),
            target_languages: targets
                .iter()
                .map(|t| catalogue(t))
                .collect::<Result<_>>()?,
        })
    };
    let expected = Some(Derivation {
        rule: RuleVersion::parse("sr-cyrl-latn/1").map_err(|e| anyhow::anyhow!("{e:?}"))?,
        derived_from: "љубав".to_owned(),
    });

    // The derived Latin row as the looked-up form.
    let ljubav = source
        .lookup(&ask("sr-Latn", "ljubav", &["en", "sr-Cyrl"])?)
        .await
        .map_err(|e| anyhow::anyhow!("source lookup: {e:?}"))?;
    let [sense] = ljubav.senses.as_slice() else {
        anyhow::bail!("one sense expected: {ljubav:#?}");
    };
    assert_eq!(sense.display_form, "ljubav");
    assert_eq!(sense.derivation, expected);
    let derivations: Vec<(&str, &str, Option<&Derivation>)> = sense
        .translations
        .iter()
        .map(|t| {
            (
                t.language.as_str(),
                t.display_form.as_str(),
                t.derivation.as_ref(),
            )
        })
        .collect();
    assert_eq!(
        derivations,
        vec![("en", "love", None), ("sr-Cyrl", "љубав", None)],
        "the English title and the listed Cyrillic row have no derivation"
    );

    // The derived row as a translation of the English word.
    let love = source
        .lookup(&ask("en", "love", &["sr-Cyrl", "sr-Latn"])?)
        .await
        .map_err(|e| anyhow::anyhow!("source lookup: {e:?}"))?;
    let [sense] = love.senses.as_slice() else {
        anyhow::bail!("one sense expected: {love:#?}");
    };
    assert_eq!(sense.derivation, None, "the English entry form is listed");
    let derived: Vec<(&str, Option<&Derivation>)> = sense
        .translations
        .iter()
        .map(|t| (t.display_form.as_str(), t.derivation.as_ref()))
        .collect();
    assert_eq!(
        derived,
        vec![("љубав", None), ("ljubav", expected.as_ref())]
    );

    // A listed Cyrillic form is answered without a derivation.
    let cyrillic = source
        .lookup(&ask("sr-Cyrl", "љубав", &["en"])?)
        .await
        .map_err(|e| anyhow::anyhow!("source lookup: {e:?}"))?;
    ensure!(
        cyrillic.senses.len() == 1 && cyrillic.senses[0].derivation.is_none(),
        "{cyrillic:#?}"
    );
    Ok(())
}

/// Feature 020 FR-008 and DM-003: a lookup stores the derivation in the provenance
/// of the derived sense only, with a support count of 1, and an upsert of that
/// sense provenance sets the derivation from the new values in both directions.
#[tokio::test]
async fn lookup_writes_derivation_to_the_derived_sense_provenance() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_derived_provenance")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              entry AS (
                INSERT INTO knowledge.l0_entry_senses
                    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                     concept_key)
                SELECT source_version_id, '93:s0', 'en', 'love', 'love', 'noun',
                       'strong affection', 'love-k'
                FROM v)
         INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags,
              position, derivation, derived_from)
         SELECT source_version_id, 'love-k', t.lang, t.key, t.form, '{}', t.position,
                t.derivation, t.derived_from
         FROM v, (VALUES ('sr-Cyrl', 'љубав', 'љубав', 0, NULL, NULL),
                         ('sr-Latn', 'ljubav', 'ljubav', 1, 'sr-cyrl-latn/1', 'љубав'))
              AS t (lang, key, form, position, derivation, derived_from)",
    )
    .execute(&operator)
    .await
    .context("insert derived translation")?;

    let serbian = |tag: &str| {
        LanguageTag::parse(tag, &SerbianCatalogue).map_err(|e| anyhow::anyhow!("{e:?}"))
    };
    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(dictionary_source::source(pool.clone()).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?;
    let request = LookupRequest {
        language: serbian("en")?,
        form: "love".to_owned(),
        native_language: serbian("sr-Cyrl")?,
        requested_languages: vec![serbian("sr-Cyrl")?, serbian("sr-Latn")?],
    };
    let love = lookup(&store, &quota, &registry, &request)
        .await
        .map_err(|e| anyhow::anyhow!("lookup love: {e:?}"))?;
    let [meaning] = love.meanings.as_slice() else {
        anyhow::bail!("one meaning expected: {love:#?}");
    };
    let expected = Some(Derivation {
        rule: RuleVersion::parse("sr-cyrl-latn/1").map_err(|e| anyhow::anyhow!("{e:?}"))?,
        derived_from: "љубав".to_owned(),
    });
    let derivations = |tag: &str| -> Result<Vec<Option<Derivation>>> {
        let views = meaning
            .translations
            .get(&serbian(tag)?)
            .with_context(|| format!("no {tag} sense: {meaning:#?}"))?;
        let [view] = views.as_slice() else {
            anyhow::bail!("one {tag} sense expected: {views:#?}");
        };
        Ok(view
            .provenance
            .iter()
            .map(|entry| entry.derivation.clone())
            .collect())
    };
    assert_eq!(
        derivations("sr-Latn")?,
        vec![expected.clone()],
        "the derived sense has one provenance entry with rule and Cyrillic form"
    );
    assert_eq!(derivations("sr-Cyrl")?, vec![None]);
    assert!(
        meaning
            .typed
            .provenance
            .iter()
            .all(|e| e.derivation.is_none())
    );

    let mut conn = pool.acquire().await?;
    let marked: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT record_kind, derivation, derived_from FROM knowledge.provenance_entries
         WHERE derivation IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    assert_eq!(
        marked,
        vec![(
            "sense".to_owned(),
            "sr-cyrl-latn/1".to_owned(),
            "љубав".to_owned()
        )],
        "concepts and lexemes carry no derivation"
    );

    // The upsert sets the derivation from the new values, both ways.
    let repository = PgKnowledgeRepository;
    let derived = repository
        .senses_by_concept(&mut conn, meaning.concept_id)
        .await
        .map_err(store_error)?
        .into_iter()
        .find(|sense| sense.language == "sr-Latn")
        .context("stored sr-Latn sense")?;
    for derivation in [None, expected] {
        let provenance: Vec<_> = derived
            .provenance
            .iter()
            .cloned()
            .map(|entry| knowledge::domain::provenance::ProvenanceEntry {
                derivation: derivation.clone(),
                ..entry
            })
            .collect();
        let id = repository
            .upsert_sense(
                &mut conn,
                derived.lexeme_id,
                derived.concept_id,
                &derived.gloss,
                &provenance,
            )
            .await
            .map_err(store_error)?;
        assert_eq!(id, derived.sense_id, "the sense keeps its identifier");
        let reread = repository
            .senses_by_concept(&mut conn, meaning.concept_id)
            .await
            .map_err(store_error)?
            .into_iter()
            .find(|sense| sense.sense_id == id)
            .context("reread sense")?;
        let stored: Vec<Option<Derivation>> = reread
            .provenance
            .iter()
            .map(|entry| entry.derivation.clone())
            .collect();
        assert_eq!(stored, vec![derivation]);
    }
    Ok(())
}

struct SerbianCatalogue;

impl LanguageCatalogue for SerbianCatalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "sr-Cyrl" | "sr-Latn")
    }
}

/// Feature 020 FR-004 and research R7: a new lexeme stores its search key, and
/// senses are found by it. A stored `соба́ка` is reached by `собака` with its key
/// and, after the key is cleared as in a row of the previous image, by the scan of
/// its language. Another Russian word is not returned in either case.
#[tokio::test]
async fn knowledge_repository_finds_senses_by_lexeme_search_key() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_lexeme_search_key")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let mut conn = pool.acquire().await?;
    let dog = store_russian_sense(&mut conn, "Соба\u{301}ка", "dog-k").await?;
    store_russian_sense(&mut conn, "ко\u{301}шка", "cat-k").await?;

    let keys: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT normalized_form, search_key FROM knowledge.lexemes ORDER BY normalized_form",
    )
    .fetch_all(&mut *conn)
    .await?;
    assert_eq!(
        keys,
        vec![
            ("ко\u{301}шка".to_owned(), Some("кошка".to_owned())),
            ("соба\u{301}ка".to_owned(), Some("собака".to_owned())),
        ],
        "every new lexeme stores its search key"
    );

    let found = senses_of(&mut conn, "собака").await?;
    assert_eq!(
        found,
        vec![(dog, "Соба\u{301}ка".to_owned())],
        "found by the stored key"
    );

    sqlx::query("UPDATE knowledge.lexemes SET search_key = NULL")
        .execute(&mut *conn)
        .await
        .context("clear search keys")?;
    let found = senses_of(&mut conn, "собака").await?;
    assert_eq!(
        found,
        vec![(dog, "Соба\u{301}ка".to_owned())],
        "found without a stored key"
    );
    Ok(())
}

fn store_error(error: KnowledgeStoreError) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

/// Stores the Russian `form` as a word with one sense of `concept_key`.
async fn store_russian_sense(
    conn: &mut PgConnection,
    form: &str,
    concept_key: &str,
) -> Result<SenseId> {
    let repository = PgKnowledgeRepository;
    let normalized = normalize("ru", form).map_err(|e| anyhow::anyhow!("{e}"))?;
    let record = LexemeRecord {
        language: &lang("ru"),
        normalized_form: normalized.normalized(),
        display_form: normalized.display(),
        subject_type: SubjectType::Word,
        category: None,
    };
    let lexeme = repository
        .upsert_lexeme(conn, record, &[])
        .await
        .map_err(store_error)?;
    let source = SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let concept = repository
        .upsert_concept(conn, &source, concept_key, &[])
        .await
        .map_err(store_error)?;
    let gloss = Gloss::parse("a domestic animal").map_err(|e| anyhow::anyhow!("{e:?}"))?;
    repository
        .upsert_sense(conn, lexeme, concept, &gloss, &[])
        .await
        .map_err(store_error)
}

/// Sense identifiers and display forms that a Russian lookup of `typed` reads.
async fn senses_of(conn: &mut PgConnection, typed: &str) -> Result<Vec<(SenseId, String)>> {
    let typed = normalize("ru", typed).map_err(|e| anyhow::anyhow!("{e}"))?;
    let senses = PgKnowledgeRepository
        .senses_by_lookup_key(conn, &lang("ru"), &typed)
        .await
        .map_err(store_error)?;
    Ok(senses
        .into_iter()
        .map(|sense| (sense.sense_id, sense.display_form))
        .collect())
}

/// Forms that share their Russian translations but list them in different orders.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_lookups_of_forms_with_shared_translations_all_succeed() -> Result<()> {
    const FORMS: usize = 8;
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_lookup_parallel")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let operator = role_pool(&db, "SET ROLE lewo_knowledge_import").await?;
    sqlx::query(
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              rows AS (SELECT f, i, 'shared' || chr(97 + f) AS form, 'c' || f || '-' || i AS key
                         FROM generate_series(0, 7) AS f, generate_series(0, 39) AS i),
              entries AS (
                INSERT INTO knowledge.l0_entry_senses
                    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                     concept_key)
                SELECT source_version_id, (900 + f) || ':s' || i, 'en', form,
                       CASE WHEN i = 0 THEN upper(form) ELSE form END, 'noun', key, key
                FROM v, rows)
         INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, key, 'ru', w, w, '{}'
         FROM v, rows, LATERAL (SELECT 'слово' || CASE WHEN f % 2 = 0 THEN i ELSE 39 - i END) AS t (w)",
    )
    .execute(&operator)
    .await
    .context("insert forms with shared translations")?;

    let pool = PgPoolOptions::new()
        .max_connections(16)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await?;
    let store = Arc::new(PgLookupStore::new(pool.clone()));
    let quota = Arc::new(PgQuotaLedger::new(pool.clone()));
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(dictionary_source::source(pool).map_err(|e| anyhow::anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow::anyhow!("{e:?}"))?];
    let registry =
        Arc::new(SourceRegistry::build(&order, &[source]).map_err(|e| anyhow::anyhow!("{e}"))?);
    let barrier = Arc::new(tokio::sync::Barrier::new(FORMS));
    let tasks: Vec<_> = ('a'..='h')
        .map(|letter| {
            let (store, quota) = (Arc::clone(&store), Arc::clone(&quota));
            let (registry, barrier) = (Arc::clone(&registry), Arc::clone(&barrier));
            tokio::spawn(async move {
                barrier.wait().await;
                let request = request("en", &format!("shared{letter}"));
                lookup(&*store, &*quota, &registry, &request).await
            })
        })
        .collect();
    assert_eq!(tasks.len(), FORMS);
    for task in tasks {
        let result = task.await?.map_err(|e| anyhow::anyhow!("{e:?}"))?;
        // Serbian is missing everywhere, so the result is partial but translated.
        assert_eq!(result.outcome, LookupOutcome::Partial);
        assert_eq!(result.meanings.len(), 20);
        let typed = result.meanings[0].typed.display_form.as_str();
        assert_eq!(typed, typed.to_lowercase(), "the ordinary word is shown");
        let gloss = result.meanings[0].gloss_en.as_str();
        assert!(gloss.ends_with("-0"), "source order, got {gloss}");
    }
    Ok(())
}
