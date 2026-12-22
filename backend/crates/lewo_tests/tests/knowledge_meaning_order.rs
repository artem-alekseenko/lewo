//! Order of meanings by the linked prefix, feature 020 (T031, FR-016).
//!
//! Fixture v1 is activated and the English word `spring` gets five dictionary
//! meanings. Four have Russian and French translations; `resilience` has Russian
//! only. `leap` shares the meaning `a leap`. A current frequency build then ranks
//! `source of water` 1, `coil` 2 and `resilience` 3 for `spring`, gives `season` a
//! row without a rank, and ranks `a leap` 1 for `leap`. Lookup of `spring` as the
//! runtime `lewo_knowledge` role puts the ranked meanings first in rank order
//! among equally complete ones. The meaning ranked for `leap` stays unranked, and
//! the meaning missing French stays last whatever its rank.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::build_queue::FREQUENCY_QUEUE_RULE;
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::application::lookup::{LookupRequest, LookupResult, lookup};
use knowledge::application::ports::KnowledgeSource;
use knowledge::application::registry::SourceRegistry;
use knowledge::application::wordnet_link::LINK_RULE;
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::normalization::LEXEME_NORMALIZATION_RULE;
use knowledge::domain::provenance::SourceId;
use knowledge::infrastructure::lookup_store::PgLookupStore;
use knowledge::infrastructure::quota_ledger::PgQuotaLedger;
use knowledge::infrastructure::wiktionary_source::{WIKTIONARY_SOURCE_ID, WiktionarySource};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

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
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow!("{e}"))?;
    let label = VersionLabel::parse("fixture-v1").map_err(|e| anyhow!("{e}"))?;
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

async fn execute(owner: &PgPool, sql: &str) -> Result<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(owner)
        .await
        .with_context(|| sql.to_owned())?;
    Ok(())
}

/// The meanings of `spring` and the one of `leap` in the active version.
async fn seed_dictionary(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              senses (sense_key, word, gloss, concept_key) AS (VALUES
                ('800:s0', 'spring', 'season', 'sp-a'),
                ('800:s1', 'spring', 'coil', 'sp-b'),
                ('800:s2', 'spring', 'source of water', 'sp-c'),
                ('800:s3', 'spring', 'a leap', 'sp-d'),
                ('800:s4', 'spring', 'resilience', 'sp-e'),
                ('801:s0', 'leap', 'a leap', 'sp-d')),
              entries AS (
                INSERT INTO knowledge.l0_entry_senses
                    (source_version_id, sense_key, lang, lookup_key, display_form, pos, gloss,
                     concept_key)
                SELECT source_version_id, sense_key, 'en', word, word, 'noun', gloss,
                       concept_key
                FROM v, senses)
         INSERT INTO knowledge.l0_translations
             (source_version_id, concept_key, lang, lookup_key, display_form, variant_tags)
         SELECT source_version_id, concept_key, lang, word, word, '{}'
         FROM v, (VALUES
             ('sp-a', 'ru', 'весна'), ('sp-a', 'fr', 'printemps'),
             ('sp-b', 'ru', 'пружина'), ('sp-b', 'fr', 'ressort'),
             ('sp-c', 'ru', 'родник'), ('sp-c', 'fr', 'source'),
             ('sp-d', 'ru', 'прыжок'), ('sp-d', 'fr', 'saut'),
             ('sp-e', 'ru', 'упругость')) AS t (concept_key, lang, word)",
    )
    .await
}

/// A current build of the active version with the ranks of the module description.
async fn seed_current_build(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
                 file_digest, licence_spdx, licence_url, change_notice, imported_at)
             VALUES ('wordfreq-en', 'Wordfreq', '3.1.1',
                     pg_catalog.decode(repeat('aa', 32), 'hex'), 'CC-BY-SA-4.0',
                     'https://example.org/wordfreq', 'fixture', now()),
                    ('wordnet-3', 'WordNet', '3.0', pg_catalog.decode(repeat('bb', 32), 'hex'),
                     'LicenseRef-WordNet-3.0', 'https://example.org/wordnet', 'fixture', now());
             INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
                 wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
             SELECT source_version_id, pg_catalog.decode(repeat('aa', 32), 'hex'),
                    pg_catalog.decode(repeat('bb', 32), 'hex'), '{LEXEME_NORMALIZATION_RULE}',
                    '{FREQUENCY_QUEUE_RULE}', '{LINK_RULE}', now()
             FROM knowledge.source_versions WHERE status = 'active';
             INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
                 wordnet_sense_key, tag_count, prefix_rank)
             SELECT source_version_id, concept_key, english_key, sense_key, tag_count, rank
             FROM knowledge.frequency_builds, (VALUES
                 ('sp-c', 'spring', 'spring%1:17:00::', 40, 1),
                 ('sp-b', 'spring', 'spring%1:06:00::', 30, 2),
                 ('sp-e', 'spring', 'spring%1:07:00::', 20, 3),
                 ('sp-a', 'spring', 'spring%1:28:00::', 5, NULL),
                 ('sp-d', 'leap', 'leap%1:04:00::', 50, 1))
                 AS r (concept_key, english_key, sense_key, tag_count, rank)"
        ),
    )
    .await
}

fn glosses(result: &LookupResult) -> Vec<&str> {
    result
        .meanings
        .iter()
        .map(|meaning| meaning.gloss_en.as_str())
        .collect()
}

#[tokio::test]
async fn knowledge_meaning_order_puts_the_linked_prefix_of_the_shown_word_first() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_meaning_order")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    activate_fixture_v1(&db).await?;
    let owner = db.connect_pool().await?;
    seed_dictionary(&owner).await?;

    let pool = role_pool(&db, "SET ROLE lewo_knowledge").await?;
    let store = PgLookupStore::new(pool.clone());
    let quota = PgQuotaLedger::new(pool.clone());
    let source: Arc<dyn KnowledgeSource> =
        Arc::new(WiktionarySource::new(pool).map_err(|e| anyhow!("{e:?}"))?);
    let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow!("{e:?}"))?];
    let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow!("{e}"))?;
    let request = LookupRequest {
        language: lang("en"),
        form: "spring".to_owned(),
        native_language: lang("ru"),
        requested_languages: vec![lang("ru"), lang("en"), lang("fr")],
    };

    // Without a build: completeness, then source order.
    let before = lookup(&store, &quota, &registry, &request)
        .await
        .map_err(|e| anyhow!("lookup spring without a build: {e:?}"))?;
    assert_eq!(
        glosses(&before),
        ["season", "coil", "source of water", "a leap", "resilience"],
        "{before:#?}"
    );

    seed_current_build(&owner).await?;
    let after = lookup(&store, &quota, &registry, &request)
        .await
        .map_err(|e| anyhow!("lookup spring with a build: {e:?}"))?;
    // Prefix meanings first in rank order; `season` has a row without a rank and
    // `a leap` is ranked for `leap` only, so both follow in source order; the
    // meaning missing French stays last although it has rank 3.
    assert_eq!(
        glosses(&after),
        ["source of water", "coil", "season", "a leap", "resilience"],
        "{after:#?}"
    );
    assert_eq!(after.outcome, before.outcome);

    // Only the order changed.
    let mut reordered = after.meanings.clone();
    reordered.sort_by_key(|meaning| {
        before
            .meanings
            .iter()
            .position(|old| old.concept_id == meaning.concept_id)
    });
    ensure!(
        reordered == before.meanings,
        "the ranked result holds other meanings: {after:#?}"
    );
    Ok(())
}
