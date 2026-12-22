//! Currency of a queue build, feature 020 (T026, FR-017, AC-US3-003).
//!
//! A build is current when its version is the active one, both digests equal the
//! stored source files and its rule versions equal the running code
//! (data-model.md "Currency"). Queue reads return units of a current build only,
//! and otherwise the reason. Each stale state is made by the owner directly and
//! undone before the next one.

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::build_queue::{QueueEntry, QueueReadError, StaleBuild, build_queue};
use knowledge::domain::frequency::Zipf;
use knowledge::infrastructure::frequency_store::PgQueueStore;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const ACTIVE_VERSION: &str = "0190f5d2-0000-7000-8000-00000000f102";
const NEXT_VERSION: &str = "0190f5d2-0000-7000-8000-00000000f103";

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

/// Both sources, the active version with two English words, and the next
/// version, imported but not active.
async fn seed(owner: &PgPool) -> Result<()> {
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
             INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
             VALUES ('wordfreq-en', 'dog', 5.50), ('wordfreq-en', 'run', 5.00);
             INSERT INTO knowledge.source_versions (source_version_id, source_id,
                 declaration_version, version_label, file_digest, status, imported_at,
                 activated_at, delete_after)
             VALUES ('{ACTIVE_VERSION}', 'wiktionary-en-wiktextract', 1, 'active',
                     pg_catalog.decode(repeat('02', 32), 'hex'), 'active', now(), now(), NULL),
                    ('{NEXT_VERSION}', 'wiktionary-en-wiktextract', 1, 'next',
                     pg_catalog.decode(repeat('03', 32), 'hex'), 'imported', now(), NULL,
                     NULL);
             INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                 lookup_key, display_form, pos, gloss, concept_key, base_form)
             VALUES ('{ACTIVE_VERSION}', '1:0', 'en', 'dog', 'Dog', 'noun',
                     'a domesticated canid', 'c-dog', NULL),
                    ('{ACTIVE_VERSION}', '2:0', 'en', 'run', 'run', 'verb',
                     'to move swiftly', 'c-run', NULL)"
        ),
    )
    .await
}

fn zipf(hundredths: u16) -> Option<Zipf> {
    Zipf::from_hundredths(hundredths)
}

fn current_queue() -> Vec<QueueEntry> {
    vec![
        QueueEntry {
            position: 1,
            key: "dog".to_owned(),
            display_form: "Dog".to_owned(),
            lemma_zipf: zipf(550),
            form_zipf: zipf(550),
        },
        QueueEntry {
            position: 2,
            key: "run".to_owned(),
            display_form: "run".to_owned(),
            lemma_zipf: zipf(500),
            form_zipf: zipf(500),
        },
    ]
}

async fn stale_reason(store: &PgQueueStore) -> Result<StaleBuild> {
    match store.read_queue(10).await {
        Err(QueueReadError::Stale(reason)) => Ok(reason),
        other => anyhow::bail!("expected a stale build, got {other:?}"),
    }
}

#[tokio::test]
async fn knowledge_frequency_currency_reads_only_a_current_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_frequency_currency")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed(&owner).await?;
    let store = PgQueueStore::new(import_pool(&db).await?);

    assert_eq!(stale_reason(&store).await?, StaleBuild::NoBuild);
    assert_eq!(StaleBuild::NoBuild.to_string(), "no build");
    build_queue(&store).await.context("build queue")?;

    // The stored digest keeps the build current, whatever else the source row says.
    assert_eq!(store.read_queue(10).await?, current_queue());
    assert_eq!(store.read_queue(1).await?, current_queue()[..1]);
    execute(
        &owner,
        "UPDATE knowledge.frequency_sources SET version_label = 'relabelled',
             imported_at = now() + interval '1 day'",
    )
    .await?;
    assert_eq!(store.read_queue(10).await?, current_queue());

    // A new digest of either source makes it stale.
    for source in ["wordfreq-en", "wordnet-3"] {
        execute(
            &owner,
            &format!(
                "UPDATE knowledge.frequency_sources
                 SET file_digest = pg_catalog.decode(repeat('cc', 32), 'hex')
                 WHERE source_id = '{source}'"
            ),
        )
        .await?;
        assert_eq!(
            stale_reason(&store).await?,
            StaleBuild::SourceChanged,
            "new digest of {source}"
        );
        assert_eq!(StaleBuild::SourceChanged.to_string(), "source changed");
        let original = if source == "wordfreq-en" { "aa" } else { "bb" };
        execute(
            &owner,
            &format!(
                "UPDATE knowledge.frequency_sources
                 SET file_digest = pg_catalog.decode(repeat('{original}', 32), 'hex')
                 WHERE source_id = '{source}'"
            ),
        )
        .await?;
        assert_eq!(store.read_queue(10).await?, current_queue());
    }

    // An old rule name in any rule column makes it stale.
    for (column, current, old) in [
        (
            "normalization_rule",
            "lexeme-normalization/2",
            "lexeme-normalization/1",
        ),
        ("queue_rule", "frequency-queue/1", "frequency-queue/0"),
        ("link_rule", "wordnet-link/1", "wordnet-link/0"),
    ] {
        execute(
            &owner,
            &format!("UPDATE knowledge.frequency_builds SET {column} = '{old}'"),
        )
        .await?;
        assert_eq!(
            stale_reason(&store).await?,
            StaleBuild::RuleChanged,
            "old {column}"
        );
        execute(
            &owner,
            &format!("UPDATE knowledge.frequency_builds SET {column} = '{current}'"),
        )
        .await?;
        assert_eq!(store.read_queue(10).await?, current_queue());
    }
    assert_eq!(StaleBuild::RuleChanged.to_string(), "rule changed");

    // Another active version makes it stale, even with current digests and rules.
    execute(
        &owner,
        &format!(
            "UPDATE knowledge.source_versions
             SET status = 'superseded', delete_after = now() + interval '5 days'
             WHERE source_version_id = '{ACTIVE_VERSION}';
             UPDATE knowledge.source_versions SET status = 'active', activated_at = now()
             WHERE source_version_id = '{NEXT_VERSION}'"
        ),
    )
    .await?;
    assert_eq!(stale_reason(&store).await?, StaleBuild::VersionChanged);
    assert_eq!(
        QueueReadError::Stale(StaleBuild::VersionChanged).to_string(),
        "dictionary version changed"
    );
    Ok(())
}
