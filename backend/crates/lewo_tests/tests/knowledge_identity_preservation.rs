//! Feature 020 identity preservation (T009, AC-US1-002, FR-002, DM-001, DM-002).
//!
//! A snapshot lists `за́мок` (castle), `замо́к` (lock) and `соба́ка` (dog). It is imported
//! and activated, the English words are looked up and two learning units are saved.
//! The stored rows are then made those of the previous image: no search keys and
//! provenance of `lexeme-normalization/1`. The same snapshot is imported and activated
//! again under `lexeme-normalization/2`. Every lexeme, concept, sense and learning
//! unit keeps its identifier, `замок` returns both words, and displayed forms keep
//! their marks.

use std::collections::BTreeMap;
use std::io::Write as _;

use anyhow::{Context, Result, anyhow};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, Meaning};
use knowledge::application::references::{
    InboundEventId, ReferencingUnitId, UnitChange, UnitEvent, UnitEventDelivery,
};
use knowledge::domain::concept::ConceptId as KnowledgeConceptId;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::normalization::LEXEME_NORMALIZATION_RULE;
use knowledge::domain::sense::SenseId as KnowledgeSenseId;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use knowledge::interface::{
    KnowledgeLookupRuntime, KnowledgeRuntime, SelectionCheck, sense_references,
};
use learning::application::ports::{
    KnowledgeSelectionPort, LanguageSetPort, PortUnavailable, SelectionVerdict, ServedSense,
};
use learning::application::save_entry::{SaveEntry, SaveEntryCommand};
use learning::domain::learning_unit::{
    ConceptId, LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag as LearningTag,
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

const CASTLE: &str = "за\u{301}мок";
const LOCK: &str = "замо\u{301}к";
const DOG: &str = "соба\u{301}ка";
const PREVIOUS_RULE: &str = "lexeme-normalization/1";
const SET_VERSION: u64 = 1;

const SNAPSHOT: &str = r#"{"word":"castle","lang_code":"en","pos":"noun","senses":[{"glosses":["A large fortified building."]}],"translations":[{"code":"ru","word":"за́мок"}]}
{"word":"lock","lang_code":"en","pos":"noun","senses":[{"glosses":["A device that fastens a door."]}],"translations":[{"code":"ru","word":"замо́к"}]}
{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["A domesticated mammal."]}],"translations":[{"code":"ru","word":"соба́ка"}]}
"#;

/// Every stored identifier with what it identifies; learning rows as whole rows.
const IDENTITY_SQL: &str = "\
SELECT 'lexeme ' || concat_ws(' ', lexeme_id, lang, normalized_form, display_form)
  FROM knowledge.lexemes
UNION ALL
SELECT 'concept ' || concat_ws(' ', concept_id, concept_key) FROM knowledge.concepts
UNION ALL
SELECT 'sense ' || concat_ws(' ', sense_id, lexeme_id, concept_id, status) FROM knowledge.senses
UNION ALL
SELECT 'unit ' || to_jsonb(u)::text FROM learning.learning_units AS u
UNION ALL
SELECT 'selection ' || to_jsonb(s)::text FROM learning.unit_selections AS s
ORDER BY 1";

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "ru")
    }
}

fn lang(tag: &str) -> LanguageTag {
    LanguageTag::parse(tag, &Catalogue).expect("catalogue tag")
}

fn learning_tag(tag: &str) -> LearningTag {
    LearningTag::new(tag).expect("language tag")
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

/// The operator import and activation commands for [`SNAPSHOT`] under `version`.
async fn import_and_activate(db: &IsolatedDatabase, version: &str) -> Result<()> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(SNAPSHOT.as_bytes())?;
    let snapshot = encoder.finish()?;
    let digest = SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot)))
        .map_err(|e| anyhow!("{e}"))?;
    let label = VersionLabel::parse(version).map_err(|e| anyhow!("{e:?}"))?;
    let runtime =
        SnapshotImportRuntime::new(role_pool(db, "SET ROLE lewo_knowledge_import").await?);
    runtime
        .import_wiktextract(snapshot.as_slice(), label.clone(), digest, std::io::sink())
        .await
        .with_context(|| format!("import {version}"))?;
    runtime
        .activate_wiktextract(&label, std::io::sink())
        .await
        .map_err(|e| anyhow!("activate {version}: {e:?}"))?;
    Ok(())
}

async fn lookup(
    runtime: &KnowledgeLookupRuntime,
    language: &str,
    form: &str,
) -> Result<LookupResult> {
    let other = if language == "en" { "ru" } else { "en" };
    let request = LookupRequest {
        language: lang(language),
        form: form.to_owned(),
        native_language: lang(other),
        requested_languages: vec![lang(other)],
    };
    runtime
        .lookup(&request)
        .await
        .map_err(|e| anyhow!("lookup {form}: {e:?}"))
}

/// Concept and the English and Russian senses of the only meaning of `result`.
fn english_meaning(result: &LookupResult) -> (KnowledgeConceptId, [KnowledgeSenseId; 2]) {
    assert_eq!(result.meanings.len(), 1, "one meaning: {result:?}");
    let meaning = &result.meanings[0];
    (
        meaning.concept_id,
        [meaning.typed.sense_id, meaning.preselected[&lang("ru")]],
    )
}

/// (concept, sense, displayed form) of the typed word of every meaning.
fn typed_words(result: &LookupResult) -> Vec<(KnowledgeConceptId, KnowledgeSenseId, String)> {
    let mut words: Vec<_> = result
        .meanings
        .iter()
        .map(|m: &Meaning| (m.concept_id, m.typed.sense_id, m.typed.display_form.clone()))
        .collect();
    words.sort_by(|a, b| a.2.cmp(&b.2));
    words
}

struct Sets;

#[async_trait]
impl LanguageSetPort for Sets {
    async fn current_language_set(
        &self,
        _: ProductUserId,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        let set = LanguageSetSnapshot::new(
            LanguageSetId::from_bytes([0x5e; 16]),
            LanguageSetVersion::new(SET_VERSION).expect("version"),
            vec![learning_tag("en"), learning_tag("ru")],
        )
        .expect("language set");
        Ok(Some(set))
    }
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

/// Saves a unit of `concept` with `senses` (English, Russian) and delivers its event
/// to `knowledge`, as the product does.
async fn save_unit(
    store: &PgUnitStore,
    selection: &Selection,
    knowledge: &PgPool,
    operation: u8,
    concept: KnowledgeConceptId,
    senses: [KnowledgeSenseId; 2],
) -> Result<()> {
    let command = SaveEntryCommand {
        owner: ProductUserId::from_bytes([0xaa; 16]),
        operation_id: OperationId::from_bytes([operation; 16]),
        language_set_version: LanguageSetVersion::new(SET_VERSION).expect("version"),
        typed_language: learning_tag("en"),
        concept_id: ConceptId::from_bytes(*concept.as_bytes()),
        selections: BTreeMap::from([
            (
                learning_tag("en"),
                SenseId::from_bytes(*senses[0].as_bytes()),
            ),
            (
                learning_tag("ru"),
                SenseId::from_bytes(*senses[1].as_bytes()),
            ),
        ]),
    };
    let saved = SaveEntry {
        store,
        language_sets: &Sets,
        knowledge: selection,
    }
    .execute(&command)
    .await
    .map_err(|e| anyhow!("save unit: {e:?}"))?;
    assert!(saved.created);
    let delivery = sense_references(knowledge.clone())
        .apply(&UnitEvent {
            event_id: InboundEventId([operation; 16]),
            unit_id: ReferencingUnitId(*saved.entry.unit_id.as_bytes()),
            change: UnitChange::Created {
                sense_ids: senses.to_vec(),
            },
        })
        .await
        .map_err(|e| anyhow!("deliver unit event: {e:?}"))?;
    assert_eq!(delivery, UnitEventDelivery::Applied);
    Ok(())
}

async fn identities(owner: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(IDENTITY_SQL).fetch_all(owner).await?)
}

#[tokio::test]
async fn knowledge_preserves_every_identifier_under_rule_2() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_identity_preservation")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let knowledge = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let lookups =
        dictionary_source::lookup_runtime(knowledge.clone(), None).map_err(|e| anyhow!("{e:?}"))?;
    let store = PgUnitStore::new(role_pool(&db, "SET ROLE lewo_learning").await?);
    let selection = Selection(KnowledgeRuntime::new(knowledge.clone()));

    import_and_activate(&db, "rule-1").await?;
    let castle = english_meaning(&lookup(&lookups, "en", "castle").await?);
    let lock = english_meaning(&lookup(&lookups, "en", "lock").await?);
    let dog = english_meaning(&lookup(&lookups, "en", "dog").await?);
    save_unit(&store, &selection, &knowledge, 1, castle.0, castle.1).await?;
    save_unit(&store, &selection, &knowledge, 2, dog.0, dog.1).await?;

    // The rows of the previous image: rule 1 keys only, provenance of rule 1.
    for sql in [
        "UPDATE knowledge.l0_translations SET search_key = NULL",
        "UPDATE knowledge.lexemes SET search_key = NULL",
    ] {
        sqlx::query(sql).execute(&owner).await?;
    }
    sqlx::query("UPDATE knowledge.provenance_entries SET normalization_rule_version = $1")
        .bind(PREVIOUS_RULE)
        .execute(&owner)
        .await?;
    let before = identities(&owner).await?;
    let lexemes = before.iter().filter(|r| r.starts_with("lexeme ")).count();
    assert_eq!(
        lexemes, 6,
        "three English and three Russian words: {before:?}"
    );
    assert_eq!(before.iter().filter(|r| r.starts_with("unit ")).count(), 2);

    import_and_activate(&db, "rule-2").await?;
    assert_eq!(
        identities(&owner).await?,
        before,
        "import and activation under rule 2 keep every identifier"
    );
    let keys: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT normalized_form, search_key FROM knowledge.lexemes
          WHERE lang = 'ru' ORDER BY normalized_form",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        keys,
        vec![
            (CASTLE.to_owned(), Some("замок".to_owned())),
            (LOCK.to_owned(), Some("замок".to_owned())),
            (DOG.to_owned(), Some("собака".to_owned())),
        ],
        "two words share one search key and stay two lexemes"
    );
    let rules: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT normalization_rule_version FROM knowledge.provenance_entries",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(rules, [LEXEME_NORMALIZATION_RULE]);

    // `замок` returns both words under their identifiers, with their marks.
    // Feature 021 ADR 0001: the rule 2 version has no L1 records, so each lookup
    // below asks the source, and the final identity check covers what it stores.
    let zamok = lookup(&lookups, "ru", "замок").await?;
    assert_eq!(
        typed_words(&zamok),
        vec![
            (castle.0, castle.1[1], CASTLE.to_owned()),
            (lock.0, lock.1[1], LOCK.to_owned()),
        ]
    );
    let sobaka = lookup(&lookups, "ru", "собака").await?;
    assert_eq!(
        typed_words(&sobaka),
        vec![(dog.0, dog.1[1], DOG.to_owned())]
    );
    let castle_again = lookup(&lookups, "en", "castle").await?;
    assert_eq!(english_meaning(&castle_again), castle);
    assert_eq!(
        castle_again.meanings[0].translations[&lang("ru")][0].display_form,
        CASTLE
    );

    // The saved units are still served, and lookups created no new word.
    for (concept, senses) in [castle, dog] {
        let check = selection
            .0
            .resolve_selection(concept, &senses)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        assert!(
            matches!(check, SelectionCheck::Confirmed(_)),
            "unit of {concept:?} is served: {check:?}"
        );
    }
    assert_eq!(identities(&owner).await?, before);
    Ok(())
}
