//! Currency of a queue build, feature 020 (T026, FR-017, AC-US3-003).
//!
//! A build is current when its version is the active one, both digests equal the
//! stored source files and its rule versions equal the running code
//! (data-model.md "Currency"). Queue reads return units of a current build only,
//! and otherwise the reason. Each stale state is made by the owner directly and
//! undone before the next one.
//!
//! Overlaps (T027, FR-018, FM-007, FM-008): an import waits while a build holds
//! the lock `knowledge.frequency`; an activation committed during a build does
//! not wait and leaves that build stale; a build started for the old version
//! never deletes the build of the newer version, which waits for it.

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::build_queue::{
    QueueEntry, QueueReadError, QueueSession, QueueStore, StaleBuild, build_queue,
};
use knowledge::application::import_frequency::{
    FrequencySource, FrequencyStore, FrequencyStoreError,
};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::domain::frequency::Zipf;
use knowledge::domain::provenance::SourceVersionId;
use knowledge::infrastructure::frequency_store::{PgFrequencyStore, PgQueueStore};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::sync::Notify;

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
/// version, imported but not active, with one of them written `DOG`.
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
                     'to move swiftly', 'c-run', NULL),
                    ('{NEXT_VERSION}', '1:0', 'en', 'dog', 'DOG', 'noun',
                     'a domesticated canid', 'c-dog', NULL)"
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

/// Longest wait for a step that must not block, or for a session to wait.
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// Any session of this database waiting for an advisory lock.
const LOCK_WAITER_SQL: &str = "
SELECT EXISTS (
    SELECT 1 FROM pg_catalog.pg_locks l
    JOIN pg_catalog.pg_database d ON d.oid = l.database
    WHERE d.datname = pg_catalog.current_database()
      AND l.locktype = 'advisory' AND NOT l.granted)";

async fn prepared(env: &PostgresTestEnv, name: &str) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database(name).await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed(&owner).await?;
    Ok((db, owner))
}

fn version_id(text: &str) -> Result<SourceVersionId> {
    let bytes = hex::decode(text.replace('-', ""))?;
    let bytes = <[u8; 16]>::try_from(bytes).map_err(|_| anyhow!("not a UUID: {text}"))?;
    Ok(SourceVersionId::from_bytes(bytes))
}

/// The queue of the next version: every Wordfreq key stays a unit, and `dog`
/// displays as its headword `DOG` of that version.
fn next_queue() -> Vec<QueueEntry> {
    let mut queue = current_queue();
    queue[0].display_form = "DOG".to_owned();
    queue
}

/// Returns once a session of this database waits for an advisory lock.
async fn lock_waiter(owner: &PgPool) -> Result<()> {
    let poll = async {
        loop {
            let waiting: bool = sqlx::query_scalar(LOCK_WAITER_SQL).fetch_one(owner).await?;
            if waiting {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WAIT_LIMIT, poll)
        .await
        .context("no session waits for the lock")??;
    Ok(())
}

/// Activates the next version as activation does, without the frequency lock.
/// It must commit without waiting (FR-018).
async fn activate_next(owner: &PgPool) -> Result<()> {
    let sql = format!(
        "UPDATE knowledge.source_versions
         SET status = 'superseded', delete_after = now() + interval '5 days'
         WHERE source_version_id = '{ACTIVE_VERSION}';
         UPDATE knowledge.source_versions SET status = 'active', activated_at = now()
         WHERE source_version_id = '{NEXT_VERSION}'"
    );
    tokio::time::timeout(WAIT_LIMIT, execute(owner, &sql))
        .await
        .context("activation waited for the frequency lock")?
}

async fn build_versions(owner: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT source_version_id::text FROM knowledge.frequency_builds
         ORDER BY source_version_id",
    )
    .fetch_all(owner)
    .await?)
}

/// Queue store whose build, once it holds the lock and has read the active
/// version, sees the next version activated, signals `activated` and, with
/// `second_waits`, keeps the lock until another session waits for it.
struct DuringBuild {
    inner: PgQueueStore,
    owner: PgPool,
    second_waits: bool,
    activated: Notify,
}

impl DuringBuild {
    fn new(inner: PgQueueStore, owner: PgPool, second_waits: bool) -> Self {
        Self {
            inner,
            owner,
            second_waits,
            activated: Notify::new(),
        }
    }

    async fn overlap(&self) -> Result<()> {
        activate_next(&self.owner).await?;
        self.activated.notify_one();
        if self.second_waits {
            lock_waiter(&self.owner).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl QueueStore for DuringBuild {
    async fn begin(&self) -> Result<Box<dyn QueueSession>, FrequencyStoreError> {
        let session = self.inner.begin().await?;
        if let Err(error) = self.overlap().await {
            eprintln!("overlap during build failed: {error:#}");
            return Err(FrequencyStoreError::Unavailable);
        }
        Ok(session)
    }
}

#[tokio::test]
async fn knowledge_frequency_currency_import_waits_for_a_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = prepared(&env, "knowledge_frequency_currency_import_waits").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("build queue")?;

    // A build holds the lock; the import of a new Wordfreq file waits for it.
    let build = store
        .begin()
        .await
        .map_err(|error| anyhow!("begin build: {error:?}"))?;
    let imports = PgFrequencyStore::new(import_pool(&db).await?);
    let label = VersionLabel::parse("3.2.0")?;
    let digest = SnapshotDigest::parse_hex(&"dd".repeat(32))?;
    let import = tokio::spawn(async move {
        let mut session = imports.begin(FrequencySource::WordfreqEn).await?;
        session.replace_source(&label, &digest).await?;
        session.commit().await
    });
    lock_waiter(&owner).await?;
    assert!(!import.is_finished(), "the import must wait for the build");
    assert_eq!(build_versions(&owner).await?, [ACTIVE_VERSION]);

    // When the build commits, the import runs and deletes every build.
    build
        .commit()
        .await
        .map_err(|error| anyhow!("commit build: {error:?}"))?;
    let stored = tokio::time::timeout(WAIT_LIMIT, import)
        .await
        .context("import after the build")??
        .map_err(|error| anyhow!("import failed: {error:?}"))?;
    assert_eq!(stored.builds_deleted, 1);
    assert_eq!(stale_reason(&store).await?, StaleBuild::NoBuild);
    Ok(())
}

#[tokio::test]
async fn knowledge_frequency_currency_activation_during_a_build_leaves_it_stale() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = prepared(&env, "knowledge_frequency_currency_activation").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);

    // The activation commits while the build holds the lock; the build commits
    // for the version it read and is stale (FM-008).
    let during = DuringBuild::new(store.clone(), owner.clone(), false);
    let old = build_queue(&during)
        .await
        .context("build during activation")?;
    assert_eq!(old.source_version_id, version_id(ACTIVE_VERSION)?);
    assert_eq!(build_versions(&owner).await?, [ACTIVE_VERSION]);
    assert_eq!(stale_reason(&store).await?, StaleBuild::VersionChanged);

    // Building again makes the new version current and deletes the old build.
    let rebuilt = build_queue(&store).await.context("build again")?;
    assert_eq!(rebuilt.source_version_id, version_id(NEXT_VERSION)?);
    assert_eq!(rebuilt.builds_deleted, 1);
    assert_eq!(store.read_queue(10).await?, next_queue());
    Ok(())
}

#[tokio::test]
async fn knowledge_frequency_currency_old_build_keeps_the_newer_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = prepared(&env, "knowledge_frequency_currency_old_build").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("first build")?;

    // A build started for the old version holds the lock while the next version
    // is activated; a build of the next version starts and waits for it.
    let during = DuringBuild::new(store.clone(), owner.clone(), true);
    let second = PgQueueStore::new(import_pool(&db).await?);
    let newer_build = async {
        during.activated.notified().await;
        build_queue(&second).await
    };
    let (old, newer) = tokio::time::timeout(WAIT_LIMIT * 3, async {
        tokio::join!(build_queue(&during), newer_build)
    })
    .await
    .context("overlapping builds")?;
    let old = old.context("build of the old version")?;
    assert_eq!(old.source_version_id, version_id(ACTIVE_VERSION)?);
    assert_eq!(old.builds_deleted, 0);

    // The newer build reads the active version after the lock and commits last,
    // so the old build never deletes it.
    let newer = newer.context("build of the newer version")?;
    assert_eq!(newer.source_version_id, version_id(NEXT_VERSION)?);
    assert_eq!(newer.builds_deleted, 1);
    assert_eq!(build_versions(&owner).await?, [NEXT_VERSION]);
    assert_eq!(store.read_queue(10).await?, next_queue());
    Ok(())
}
