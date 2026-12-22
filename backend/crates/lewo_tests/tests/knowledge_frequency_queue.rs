//! Queue build of feature 020 (T023, FR-011..013, FR-017, FR-018).
//!
//! Sources and dictionary rows are written by the owner; the build runs under the
//! `lewo_knowledge_import` role. A word absent from the dictionary, an untranslated
//! word and a fully translated word are units; `runs` folds into `run`, `saw` does
//! not fold into `see` because it has a meaning of its own. The build row records
//! the active version, both digests and the rule versions, and builds of other
//! versions are deleted.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::build_queue::build_queue;
use knowledge::infrastructure::frequency_store::PgQueueStore;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const OLD_VERSION: &str = "0190f5d2-0000-7000-8000-00000000f001";
const ACTIVE_VERSION: &str = "0190f5d2-0000-7000-8000-00000000f002";

/// Pool whose single session runs as the operator import role.
async fn import_pool(db: &IsolatedDatabase) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge_import")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect import role pool")
}

async fn execute(owner: &PgPool, sql: &str) -> Result<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(owner)
        .await
        .with_context(|| sql.to_owned())?;
    Ok(())
}

/// Both sources, a superseded version with a build, and the active version.
async fn seed(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        "INSERT INTO knowledge.frequency_sources (source_id, source_name, version_label,
             file_digest, licence_spdx, licence_url, change_notice, imported_at)
         VALUES ('wordfreq-en', 'Wordfreq', '3.1.1', pg_catalog.decode(repeat('aa', 32), 'hex'),
                 'CC-BY-SA-4.0', 'https://example.org/wordfreq', 'fixture', now()),
                ('wordnet-3', 'WordNet', '3.0', pg_catalog.decode(repeat('bb', 32), 'hex'),
                 'LicenseRef-WordNet-3.0', 'https://example.org/wordnet', 'fixture', now())",
    )
    .await?;
    execute(
        owner,
        "INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
         VALUES ('wordfreq-en', 'gonna', 4.00), ('wordfreq-en', 'run', 5.00),
                ('wordfreq-en', 'runs', 5.00), ('wordfreq-en', 'saw', 5.00),
                ('wordfreq-en', 'see', 6.00), ('wordfreq-en', 'dog', 5.50)",
    )
    .await?;
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.source_versions (source_version_id, source_id,
                 declaration_version, version_label, file_digest, status, imported_at,
                 activated_at, delete_after)
             VALUES ('{OLD_VERSION}', 'wiktionary-en-wiktextract', 1, 'old',
                     pg_catalog.decode(repeat('01', 32), 'hex'), 'superseded', now(), now(),
                     now() + interval '5 days'),
                    ('{ACTIVE_VERSION}', 'wiktionary-en-wiktextract', 1, 'active',
                     pg_catalog.decode(repeat('02', 32), 'hex'), 'active', now(), now(), NULL)"
        ),
    )
    .await?;
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
                 wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
             VALUES ('{OLD_VERSION}', pg_catalog.decode(repeat('aa', 32), 'hex'),
                     pg_catalog.decode(repeat('bb', 32), 'hex'), 'lexeme-normalization/2',
                     'frequency-queue/1', 'wordnet-link/1', now());
             INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
                 form_zipf, lemma_zipf, position)
             VALUES ('{OLD_VERSION}', 'old', 'old', 5.00, 5.00, 1)"
        ),
    )
    .await?;
    // `dog` is translated into every target language of the dictionary source,
    // `quokka` into none; `runs` only inflects `run`; `saw` has
    // its own meaning beside the inflection of `see`.
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                 lookup_key, display_form, pos, gloss, concept_key, base_form)
             VALUES ('{ACTIVE_VERSION}', '1:0', 'en', 'dog', 'dog', 'noun',
                     'a domesticated canid', 'c-dog', NULL),
                    ('{ACTIVE_VERSION}', '2:0', 'en', 'quokka', 'quokka', 'noun',
                     'a small wallaby', 'c-quokka', NULL),
                    ('{ACTIVE_VERSION}', '3:0', 'en', 'run', 'run', 'verb',
                     'to move swiftly', 'c-run', NULL),
                    ('{ACTIVE_VERSION}', '4:0', 'en', 'runs', 'runs', 'noun',
                     'plural of run', NULL, 'run'),
                    ('{ACTIVE_VERSION}', '4:1', 'en', 'runs', 'runs', 'verb',
                     'third-person singular of run', NULL, 'run'),
                    ('{ACTIVE_VERSION}', '5:0', 'en', 'saw', 'saw', 'noun',
                     'a cutting tool', 'c-saw', NULL),
                    ('{ACTIVE_VERSION}', '5:1', 'en', 'saw', 'saw', 'verb',
                     'simple past of see', NULL, 'see'),
                    ('{ACTIVE_VERSION}', '6:0', 'en', 'see', 'see', 'verb',
                     'to perceive with the eyes', 'c-see', NULL);
             INSERT INTO knowledge.l0_translations (source_version_id, concept_key, lang,
                 lookup_key, display_form, variant_tags)
             VALUES ('{ACTIVE_VERSION}', 'c-dog', 'fr', 'chien', 'chien', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'it', 'cane', 'cane', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'pt-BR', 'cachorro', 'cachorro', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'pt-PT', 'cão', 'cão', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'ru', 'собака', 'собака', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'ar', 'كلب', 'كلب', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'he', 'כלב', 'כלב', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'sr', 'пас', 'пас', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'sr-Cyrl', 'пас', 'пас', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'sr-Latn', 'pas', 'pas', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'zh', '狗', '狗', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'zh-Hans', '狗', '狗', '{{}}'),
                    ('{ACTIVE_VERSION}', 'c-dog', 'zh-Hant', '狗', '狗', '{{}}')"
        ),
    )
    .await?;
    Ok(())
}

type UnitRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<i32>,
    Option<String>,
);

async fn units(owner: &PgPool) -> Result<Vec<UnitRow>> {
    Ok(sqlx::query_as(
        "SELECT lookup_key, display_form, form_zipf::text, lemma_zipf::text, position,
                folded_into
         FROM knowledge.queue_units
         ORDER BY position NULLS LAST, lookup_key",
    )
    .fetch_all(owner)
    .await?)
}

fn unit(
    key: &str,
    form: Option<&str>,
    lemma: Option<&str>,
    position: Option<i32>,
    folded_into: Option<&str>,
) -> UnitRow {
    (
        key.to_owned(),
        key.to_owned(),
        form.map(str::to_owned),
        lemma.map(str::to_owned),
        position,
        folded_into.map(str::to_owned),
    )
}

#[tokio::test]
async fn knowledge_frequency_queue_builds_units_of_the_active_version() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_frequency_queue")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed(&owner).await?;
    let dog_languages: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT lang) FROM knowledge.l0_translations WHERE concept_key = 'c-dog'",
    )
    .fetch_one(&owner)
    .await?;
    assert_eq!(
        dog_languages, 13,
        "dog is translated into every target language"
    );
    let store = PgQueueStore::new(import_pool(&db).await?);

    let report = build_queue(&store).await.context("build queue")?;
    assert_eq!((report.positioned, report.folded), (6, 1));
    assert_eq!(
        report.builds_deleted, 1,
        "the build of the old version stays"
    );

    // Lemma value of `run`: 10^5 + 10^5 = 10^5.30. `gonna` is absent from the
    // dictionary, `quokka` untranslated, `dog` fully translated: all are units.
    let expected = vec![
        unit("see", Some("6.00"), Some("6.00"), Some(1), None),
        unit("dog", Some("5.50"), Some("5.50"), Some(2), None),
        unit("run", Some("5.00"), Some("5.30"), Some(3), None),
        unit("saw", Some("5.00"), Some("5.00"), Some(4), None),
        unit("gonna", Some("4.00"), Some("4.00"), Some(5), None),
        unit("quokka", None, None, Some(6), None),
        unit("runs", Some("5.00"), None, None, Some("run")),
    ];
    assert_eq!(units(&owner).await?, expected);

    let builds: Vec<(String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT source_version_id::text, pg_catalog.encode(wordfreq_digest, 'hex'),
                pg_catalog.encode(wordnet_digest, 'hex'), normalization_rule, queue_rule,
                link_rule
         FROM knowledge.frequency_builds",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        builds,
        [(
            ACTIVE_VERSION.to_owned(),
            "aa".repeat(32),
            "bb".repeat(32),
            "lexeme-normalization/2".to_owned(),
            "frequency-queue/1".to_owned(),
            "wordnet-link/1".to_owned(),
        )]
    );

    // Building again replaces the build of the active version.
    let again = build_queue(&store).await.context("build queue again")?;
    assert_eq!(again.builds_deleted, 0);
    assert_eq!(units(&owner).await?, expected);
    Ok(())
}
