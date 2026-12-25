//! Order of meanings by the linked prefix, feature 020 (T031, FR-016).
//!
//! Fixture v1 is activated and the English word `spring` gets five dictionary
//! meanings. Four have Russian and Serbian translations; `resilience` has Russian
//! only. `leap` shares the meaning `a leap`. A current frequency build then ranks
//! `source of water` 1, `coil` 2 and `resilience` 3 for `spring`, gives `season` a
//! row without a rank, and ranks `a leap` 1 for `leap`. Lookup of `spring` as the
//! runtime `lewo_knowledge` role puts the ranked meanings first in rank order
//! among equally complete ones. The meaning ranked for `leap` stays unranked, and
//! the meaning missing Serbian stays last whatever its rank.
//!
//! T032 (AC-US5-001, FM-003, FM-008): results that must not change are compared
//! byte for byte, as their full `Debug` text, with the results of the same lookup
//! without frequency data. With a current build this holds for `bank`, which has
//! no rank rows, `pitch`, whose two top senses tie and so has no prefix, and the
//! Russian word `ключ`, which reaches two ranked meanings of `spring`. For
//! `spring` itself it holds when the sources are loaded without a build, when
//! the only build is of a version superseded since (FM-008), and when a source
//! digest changed after the build.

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
use knowledge::infrastructure::wiktionary_source::WIKTIONARY_SOURCE_ID;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use lewo_tests::dictionary_source;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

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
             ('sp-a', 'ru', 'весна'), ('sp-a', 'sr-Latn', 'proleće'),
             ('sp-b', 'ru', 'пружина'), ('sp-b', 'sr-Latn', 'opruga'),
             ('sp-c', 'ru', 'родник'), ('sp-c', 'sr-Latn', 'izvor'),
             ('sp-d', 'ru', 'прыжок'), ('sp-d', 'sr-Latn', 'skok'),
             ('sp-e', 'ru', 'упругость')) AS t (concept_key, lang, word)",
    )
    .await
}

/// Both frequency sources as loaded by the import, without a build.
async fn seed_frequency_sources(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
             file_digest, licence_spdx, licence_url, change_notice, imported_at)
         VALUES ('wordfreq-en', 'Wordfreq', '3.1.1',
                 pg_catalog.decode(repeat('aa', 32), 'hex'), 'CC-BY-SA-4.0',
                 'https://example.org/wordfreq', 'fixture', now()),
                ('wordnet-3', 'WordNet', '3.0', pg_catalog.decode(repeat('bb', 32), 'hex'),
                 'LicenseRef-WordNet-3.0', 'https://example.org/wordnet', 'fixture', now())",
    )
    .await
}

/// The ranks of the module description, for `spring` and `leap`.
const SPRING_RANKS: &str = "('sp-c', 'spring', 'spring%1:17:00::', 40, 1),
     ('sp-b', 'spring', 'spring%1:06:00::', 30, 2),
     ('sp-e', 'spring', 'spring%1:07:00::', 20, 3),
     ('sp-a', 'spring', 'spring%1:28:00::', 5, NULL),
     ('sp-d', 'leap', 'leap%1:04:00::', 50, 1)";

/// A build of the version `version_where` selects, with current digests and
/// rules, holding `ranks` as (concept key, English key, sense key, count, rank).
async fn seed_build(owner: &PgPool, version_where: &str, ranks: &str) -> Result<()> {
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
                 wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
             SELECT source_version_id, pg_catalog.decode(repeat('aa', 32), 'hex'),
                    pg_catalog.decode(repeat('bb', 32), 'hex'), '{LEXEME_NORMALIZATION_RULE}',
                    '{FREQUENCY_QUEUE_RULE}', '{LINK_RULE}', now()
             FROM knowledge.source_versions WHERE {version_where};
             INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
                 wordnet_sense_key, tag_count, prefix_rank)
             SELECT b.source_version_id, concept_key, english_key, sense_key, tag_count, rank
             FROM knowledge.frequency_builds b
             JOIN knowledge.source_versions v ON v.source_version_id = b.source_version_id,
                 (VALUES {ranks}) AS r (concept_key, english_key, sense_key, tag_count, rank)
             WHERE {version_where}"
        ),
    )
    .await
}

/// A current build of the active version with the ranks of the module description.
async fn seed_current_build(owner: &PgPool) -> Result<()> {
    seed_frequency_sources(owner).await?;
    seed_build(owner, "status = 'active'", SPRING_RANKS).await
}

fn glosses(result: &LookupResult) -> Vec<&str> {
    result
        .meanings
        .iter()
        .map(|meaning| meaning.gloss_en.as_str())
        .collect()
}

/// A database with fixture v1 active, the `spring` meanings seeded and lookup
/// wired as the runtime `lewo_knowledge` role.
struct Harness {
    _env: PostgresTestEnv,
    _db: IsolatedDatabase,
    owner: PgPool,
    store: PgLookupStore,
    quota: PgQuotaLedger,
    registry: SourceRegistry,
}

impl Harness {
    async fn start() -> Result<Self> {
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
            Arc::new(dictionary_source::source(pool).map_err(|e| anyhow!("{e:?}"))?);
        let order = [SourceId::parse(WIKTIONARY_SOURCE_ID).map_err(|e| anyhow!("{e:?}"))?];
        let registry = SourceRegistry::build(&order, &[source]).map_err(|e| anyhow!("{e}"))?;
        Ok(Self {
            _env: env,
            _db: db,
            owner,
            store,
            quota,
            registry,
        })
    }

    /// Lookup of `form` typed in `language` by a Russian speaker learning
    /// English and Serbian.
    async fn lookup(&self, language: &str, form: &str) -> Result<LookupResult> {
        let request = LookupRequest {
            language: lang(language),
            form: form.to_owned(),
            native_language: lang("ru"),
            requested_languages: vec![lang("ru"), lang("en"), lang("sr-Latn")],
        };
        lookup(&self.store, &self.quota, &self.registry, &request)
            .await
            .map_err(|e| anyhow!("lookup {language} {form}: {e:?}"))
    }

    /// Asserts that `form` gives the same bytes and value as `before`.
    async fn assert_unchanged(&self, language: &str, form: &str, before: &str) -> Result<()> {
        let now = format!("{:#?}", self.lookup(language, form).await?);
        assert_eq!(
            now.as_bytes(),
            before.as_bytes(),
            "{language} {form}: {now}"
        );
        Ok(())
    }
}

/// `bank` with three meanings and no rank rows, `pitch` with three meanings
/// whose two top senses tie, and the Russian `ключ` for `coil` and `source of
/// water`, all with Russian and Serbian translations.
async fn seed_words_without_prefix(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        "WITH v AS (SELECT source_version_id FROM knowledge.source_versions
                     WHERE status = 'active'),
              senses (sense_key, word, gloss, concept_key) AS (VALUES
                ('802:s0', 'bank', 'edge of a river', 'bk-a'),
                ('802:s1', 'bank', 'money house', 'bk-b'),
                ('802:s2', 'bank', 'row of things', 'bk-c'),
                ('803:s0', 'pitch', 'field for a game', 'pt-a'),
                ('803:s1', 'pitch', 'height of a sound', 'pt-b'),
                ('803:s2', 'pitch', 'black resin', 'pt-c')),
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
             ('bk-a', 'ru', 'берег'), ('bk-a', 'sr-Latn', 'obala'),
             ('bk-b', 'ru', 'банк'), ('bk-b', 'sr-Latn', 'banka'),
             ('bk-c', 'ru', 'ряд'), ('bk-c', 'sr-Latn', 'red'),
             ('pt-a', 'ru', 'поле'), ('pt-a', 'sr-Latn', 'teren'),
             ('pt-b', 'ru', 'высота'), ('pt-b', 'sr-Latn', 'visina'),
             ('pt-c', 'ru', 'смола'), ('pt-c', 'sr-Latn', 'smola'),
             ('sp-b', 'ru', 'ключ'), ('sp-c', 'ru', 'ключ')) AS t (concept_key, lang, word)",
    )
    .await
}

/// Rows of `pitch` in a build: the two top senses tie, so no sense is ranked.
const PITCH_TIE: &str = "('pt-c', 'pitch', 'pitch%1:27:00::', 25, NULL),
     ('pt-b', 'pitch', 'pitch%1:07:00::', 25, NULL),
     ('pt-a', 'pitch', 'pitch%1:15:00::', 10, NULL)";

#[tokio::test]
async fn knowledge_meaning_order_puts_the_linked_prefix_of_the_shown_word_first() -> Result<()> {
    let h = Harness::start().await?;

    // Without a build: completeness, then source order.
    let before = h.lookup("en", "spring").await?;
    assert_eq!(
        glosses(&before),
        ["season", "coil", "source of water", "a leap", "resilience"],
        "{before:#?}"
    );

    seed_current_build(&h.owner).await?;
    let after = h.lookup("en", "spring").await?;
    // Prefix meanings first in rank order; `season` has a row without a rank and
    // `a leap` is ranked for `leap` only, so both follow in source order; the
    // meaning missing Serbian stays last although it has rank 3.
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

#[tokio::test]
async fn knowledge_meaning_order_leaves_words_without_a_prefix_byte_equal() -> Result<()> {
    let h = Harness::start().await?;
    seed_words_without_prefix(&h.owner).await?;

    // Without frequency data. `spring` first stores its meanings in source order,
    // so `ключ` lists `coil` before `source of water`, the reverse of their ranks.
    // Feature 021 ADR 0001: `ключ` has no L1 record, so its first lookup asks the
    // source, which reaches no other meaning; the next one is storage-only.
    let spring = h.lookup("en", "spring").await?;
    let ru = h.lookup("ru", "ключ").await?;
    assert_eq!(glosses(&ru), ["coil", "source of water"], "{ru:#?}");
    let words = [("en", "bank"), ("en", "pitch"), ("ru", "ключ")];
    let mut before = Vec::new();
    for (language, form) in words {
        before.push(format!("{:#?}", h.lookup(language, form).await?));
    }

    seed_frequency_sources(&h.owner).await?;
    seed_build(
        &h.owner,
        "status = 'active'",
        &format!("{SPRING_RANKS}, {PITCH_TIE}"),
    )
    .await?;
    // The build is current: it reorders `spring`.
    assert_ne!(h.lookup("en", "spring").await?, spring);
    // `bank` has no rank rows, `pitch` ties at the top, and `ключ` is typed in
    // Russian although both of its meanings are ranked for `spring`.
    for ((language, form), before) in words.into_iter().zip(&before) {
        h.assert_unchanged(language, form, before).await?;
    }
    Ok(())
}

#[tokio::test]
async fn knowledge_meaning_order_without_a_current_build_is_byte_equal() -> Result<()> {
    let h = Harness::start().await?;
    let before = format!("{:#?}", h.lookup("en", "spring").await?);

    // FM-003: the sources are loaded, but nothing is built.
    seed_frequency_sources(&h.owner).await?;
    h.assert_unchanged("en", "spring", &before).await?;

    // FM-008: the only build is of a version that was active when it started and
    // has been superseded since, with the ranks of the module description.
    execute(
        &h.owner,
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at,
             activated_at, delete_after)
         SELECT gen_random_uuid(), source_id, declaration_version, 'fixture-v0',
                    pg_catalog.decode(repeat('0f', 32), 'hex'), 'superseded',
                    now() - interval '2 days', now() - interval '2 days',
                    now() + interval '5 days'
         FROM knowledge.source_versions WHERE status = 'active'",
    )
    .await?;
    seed_build(&h.owner, "version_label = 'fixture-v0'", SPRING_RANKS).await?;
    h.assert_unchanged("en", "spring", &before).await?;

    // A build of the active version is current and reorders `spring` ...
    seed_build(&h.owner, "status = 'active'", SPRING_RANKS).await?;
    let ranked = format!("{:#?}", h.lookup("en", "spring").await?);
    assert_ne!(ranked, before);
    // ... until a source changes after it was built.
    execute(
        &h.owner,
        "UPDATE knowledge.frequency_sources
         SET file_digest = pg_catalog.decode(repeat('cc', 32), 'hex')
         WHERE source_id = 'wordfreq-en'",
    )
    .await?;
    h.assert_unchanged("en", "spring", &before).await?;
    Ok(())
}
