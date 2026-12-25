//! Queue build of feature 020 (T023, FR-011..013, FR-017, FR-018).
//!
//! Sources and dictionary rows are written by the owner; the build runs under the
//! `lewo_knowledge_import` role. A word absent from the dictionary, an untranslated
//! word and a fully translated word are units; `runs` folds into `run`, `saw` does
//! not fold into `see` because it has a meaning of its own. The build row records
//! the active version, both digests and the rule versions, and builds of other
//! versions are deleted.
//!
//! T024 (AC-US3-001, DM-005, FM-002, FM-009): ten builds of equal inputs store
//! byte-equal units, an interrupted build leaves the previous build unchanged,
//! and a build without a loaded source stops with that source as its reason.
//!
//! T025 (FR-014, FR-015, DM-006): meaning ranks link WordNet senses to meanings
//! of the same English word only, with one prefix over all its parts of speech.
//! A linked top sense starts the prefix, an unlinked top sense or a tie at the
//! top leaves none, and two English words with one WordNet gloss never share a
//! rank.
//!
//! 022 T002 (FR-002, AC-US1-001, AC-US1-002): with many pages of units, a
//! second build of equal inputs keeps the size of `queue_units`, and a failed
//! build after the table was emptied keeps every previous unit.
//!
//! 023 T001 (FR-001): pages of English meanings hold only keys with WordNet
//! senses, whole keys in byte order; pages of one key and of all keys return the
//! same meanings in the same order.
//!
//! 023 T002 (FR-002, AC-US1-001): builds with pages of one key and of many keys
//! store byte-equal units and meaning ranks.
//!
//! 024 T002 (FR-002, FR-004, AC-US1-001): builds with pages of one headword key
//! and of many keys store byte-equal units and meaning ranks; a display form is
//! stored as written when it differs from its key.
//!
//! 023 T003 (FR-003, AC-US2-001): a queue read started while a build holds the
//! lock `knowledge.frequency` waits, and after the build commits it reports the
//! new build.
//!
//! T028 (FM-003, contracts/README.md "Operator command"): the composition of the
//! `queue` command exits 2 with the reason while no current build exists, prints
//! an absent value as `unknown`, and `rank` exits 2 when a source is not loaded;
//! other failures exit 1.
//!
//! 027 T013 (FR-006): like the 025 case, a link stored with a spelling rule
//! changes no unit and no meaning rank.

use std::num::NonZeroU32;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use api_runtime::composition::knowledge_import::{
    FrequencyImportRequest, KnowledgeImportConnection, queue_line, run_frequency_import,
    run_queue_build, run_queue_read,
};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::build_queue::{
    BuildRow, EnglishMeaning, Headword, MeaningRankRow, QueueBuildError, QueueEntry, QueueSession,
    QueueStore, QueueUnitRow, build_queue, build_queue_paged,
};
use knowledge::application::import_frequency::{
    FormFrequencyRow, FrequencySource, FrequencyStoreError, SenseCountRow,
};
use knowledge::application::import_snapshot::SnapshotDigest;
use knowledge::domain::provenance::SourceVersionId;
use knowledge::infrastructure::frequency_store::PgQueueStore;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::sync::oneshot;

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

const WORDFREQ_SOURCE_SQL: &str = "INSERT INTO knowledge.frequency_sources (source_id,
         source_name, version_label, file_digest, licence_spdx, licence_url, change_notice,
         imported_at)
     VALUES ('wordfreq-en', 'Wordfreq', '3.1.1', pg_catalog.decode(repeat('aa', 32), 'hex'),
             'CC-BY-SA-4.0', 'https://example.org/wordfreq', 'fixture', now())";

const WORDNET_SOURCE_SQL: &str = "INSERT INTO knowledge.frequency_sources (source_id,
         source_name, version_label, file_digest, licence_spdx, licence_url, change_notice,
         imported_at)
     VALUES ('wordnet-3', 'WordNet', '3.0', pg_catalog.decode(repeat('bb', 32), 'hex'),
             'LicenseRef-WordNet-3.0', 'https://example.org/wordnet', 'fixture', now())";

/// Both sources, a superseded version with a build, and the active version.
async fn seed(owner: &PgPool) -> Result<()> {
    execute(owner, WORDFREQ_SOURCE_SQL).await?;
    execute(owner, WORDNET_SOURCE_SQL).await?;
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

/// Migrated database seeded with both sources, the old build and the active version.
async fn seeded(env: &PostgresTestEnv, name: &str) -> Result<(IsolatedDatabase, PgPool)> {
    let db = env.create_isolated_database(name).await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed(&owner).await?;
    Ok((db, owner))
}

/// Text of every unit row, in key order: the bytes a build stored.
async fn units_text(owner: &PgPool) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(string_agg(q::text, E'\\n' ORDER BY q.source_version_id, q.lookup_key),
                         '')
         FROM knowledge.queue_units q",
    )
    .fetch_one(owner)
    .await?)
}

/// Text of every build row and every unit row.
async fn stored_builds(owner: &PgPool) -> Result<(String, String)> {
    let builds: String = sqlx::query_scalar(
        "SELECT coalesce(string_agg(b::text, E'\\n' ORDER BY b.source_version_id), '')
         FROM knowledge.frequency_builds b",
    )
    .fetch_one(owner)
    .await?;
    Ok((builds, units_text(owner).await?))
}

#[tokio::test]
async fn knowledge_frequency_queue_ten_builds_store_byte_equal_units() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_repeat").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);

    build_queue(&store).await.context("first build")?;
    let first = units_text(&owner).await?;
    assert_eq!(first.lines().count(), 7, "every unit is stored: {first}");
    for build in 2..=10 {
        build_queue(&store)
            .await
            .with_context(|| format!("build {build}"))?;
        assert_eq!(
            units_text(&owner).await?,
            first,
            "build {build} of equal inputs"
        );
    }
    Ok(())
}

/// Store whose build is interrupted after its units are written.
struct InterruptedStore(PgQueueStore);

struct InterruptedSession(Box<dyn QueueSession>);

#[async_trait]
impl QueueStore for InterruptedStore {
    async fn begin(&self) -> Result<Box<dyn QueueSession>, FrequencyStoreError> {
        Ok(Box::new(InterruptedSession(self.0.begin().await?)))
    }
}

#[async_trait]
impl QueueSession for InterruptedSession {
    fn active_version(&self) -> Option<SourceVersionId> {
        self.0.active_version()
    }

    fn source_digest(&self, source: FrequencySource) -> Option<SnapshotDigest> {
        self.0.source_digest(source)
    }

    async fn form_frequencies(&mut self) -> Result<Vec<FormFrequencyRow>, FrequencyStoreError> {
        self.0.form_frequencies().await
    }

    async fn headwords_page(
        &mut self,
        version: SourceVersionId,
        after: Option<&str>,
        keys: u32,
    ) -> Result<Vec<Headword>, FrequencyStoreError> {
        self.0.headwords_page(version, after, keys).await
    }

    async fn sense_counts(&mut self) -> Result<Vec<SenseCountRow>, FrequencyStoreError> {
        self.0.sense_counts().await
    }

    async fn english_meanings_page(
        &mut self,
        version: SourceVersionId,
        after: Option<&str>,
        keys: u32,
    ) -> Result<Vec<EnglishMeaning>, FrequencyStoreError> {
        self.0.english_meanings_page(version, after, keys).await
    }

    async fn replace_build(&mut self, build: &BuildRow) -> Result<u64, FrequencyStoreError> {
        self.0.replace_build(build).await
    }

    async fn insert_units(
        &mut self,
        version: SourceVersionId,
        rows: &[QueueUnitRow],
    ) -> Result<(), FrequencyStoreError> {
        self.0.insert_units(version, rows).await?;
        Err(FrequencyStoreError::Unavailable)
    }

    async fn insert_meaning_ranks(
        &mut self,
        version: SourceVersionId,
        rows: &[MeaningRankRow],
    ) -> Result<(), FrequencyStoreError> {
        self.0.insert_meaning_ranks(version, rows).await
    }

    async fn commit(self: Box<Self>) -> Result<(), FrequencyStoreError> {
        self.0.commit().await
    }
}

#[tokio::test]
async fn knowledge_frequency_queue_interrupted_build_keeps_the_old_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_interrupted").await?;
    let pool = import_pool(&db).await?;

    // Interrupted before any build of the active version: the build of the old
    // version and its unit are not deleted.
    let before = stored_builds(&owner).await?;
    assert!(before.1.contains("old"), "the old build has a unit");
    let interrupted = InterruptedStore(PgQueueStore::new(pool.clone()));
    let error = build_queue(&interrupted)
        .await
        .expect_err("the build is interrupted");
    assert_eq!(
        error,
        QueueBuildError::Store(FrequencyStoreError::Unavailable)
    );
    assert_eq!(stored_builds(&owner).await?, before);

    // Interrupted after a build, with changed inputs: the previous build stays.
    build_queue(&PgQueueStore::new(pool))
        .await
        .context("build")?;
    execute(
        &owner,
        "UPDATE knowledge.form_frequencies SET zipf = 7.00 WHERE lookup_key = 'gonna'",
    )
    .await?;
    let built = stored_builds(&owner).await?;
    let error = build_queue(&interrupted)
        .await
        .expect_err("the build is interrupted");
    assert_eq!(
        error,
        QueueBuildError::Store(FrequencyStoreError::Unavailable)
    );
    assert_eq!(stored_builds(&owner).await?, built);
    Ok(())
}

/// Store whose build, once it holds the lock, reports `locked` and waits for
/// `release` before it writes.
struct HeldStore {
    store: PgQueueStore,
    locked: Mutex<Option<oneshot::Sender<()>>>,
    release: Mutex<Option<oneshot::Receiver<()>>>,
}

#[async_trait]
impl QueueStore for HeldStore {
    async fn begin(&self) -> Result<Box<dyn QueueSession>, FrequencyStoreError> {
        let session = self.store.begin().await?;
        let locked = self.locked.lock().ok().and_then(|mut sender| sender.take());
        let release = self
            .release
            .lock()
            .ok()
            .and_then(|mut receiver| receiver.take());
        if let (Some(locked), Some(release)) = (locked, release) {
            locked
                .send(())
                .map_err(|()| FrequencyStoreError::Unavailable)?;
            release
                .await
                .map_err(|_| FrequencyStoreError::Unavailable)?;
        }
        Ok(session)
    }
}

/// Waits until some session waits for an advisory lock.
async fn wait_for_lock_waiter(owner: &PgPool) -> Result<()> {
    for _ in 0..200 {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_catalog.pg_locks WHERE locktype = 'advisory' AND NOT granted",
        )
        .fetch_one(owner)
        .await?;
        if waiting > 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("no session waits for the lock knowledge.frequency")
}

#[tokio::test]
async fn knowledge_frequency_queue_read_waits_for_a_running_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_read_lock").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("first build")?;
    let keys = |entries: &[QueueEntry]| -> Vec<String> {
        entries.iter().map(|entry| entry.key.clone()).collect()
    };
    assert_eq!(
        keys(&store.read_queue(10).await?),
        ["see", "dog", "run", "saw", "gonna", "quokka"]
    );
    execute(
        &owner,
        "UPDATE knowledge.form_frequencies SET zipf = 7.00 WHERE lookup_key = 'gonna'",
    )
    .await?;

    // AC-US2-001: the build holds the lock; a read started now waits for it.
    let (locked_sender, locked) = oneshot::channel();
    let (release, release_receiver) = oneshot::channel();
    let held = HeldStore {
        store: PgQueueStore::new(import_pool(&db).await?),
        locked: Mutex::new(Some(locked_sender)),
        release: Mutex::new(Some(release_receiver)),
    };
    let observe = async {
        locked.await.context("the build holds the lock")?;
        let reader = tokio::spawn(async move { store.read_queue(10).await });
        // An early return drops `release`, which ends the build.
        wait_for_lock_waiter(&owner).await?;
        assert!(!reader.is_finished(), "the read waits for the build");
        release
            .send(())
            .map_err(|()| anyhow!("release the build"))?;
        Ok::<_, anyhow::Error>(reader)
    };
    let (built, reader) = tokio::join!(build_queue(&held), observe);
    built.context("second build")?;

    // After the build commits, the read reports the new build.
    assert_eq!(
        keys(&reader?.await??),
        ["gonna", "see", "dog", "run", "saw", "quokka"]
    );
    Ok(())
}

/// Wordfreq forms absent from the dictionary; each is one queue unit.
const MANY_FORMS: i64 = 25_000;

/// Bytes of `queue_units` with its indexes, and the byte allowance of one page
/// per index and the table.
async fn queue_size(owner: &PgPool) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT pg_catalog.pg_total_relation_size('knowledge.queue_units'),
                current_setting('block_size')::int8
                    * (1 + (SELECT count(*) FROM pg_catalog.pg_index
                            WHERE indrelid = 'knowledge.queue_units'::regclass))",
    )
    .fetch_one(owner)
    .await?)
}

#[tokio::test]
async fn knowledge_frequency_queue_second_build_keeps_the_table_size() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_size").await?;
    execute(
        &owner,
        &format!(
            "INSERT INTO knowledge.form_frequencies (source_id, lookup_key, zipf)
             SELECT 'wordfreq-en', 'form' || lpad(i::text, 6, '0'), 1.00 + (i % 300) / 100.0
             FROM generate_series(1, {MANY_FORMS}) AS i"
        ),
    )
    .await?;
    let pool = import_pool(&db).await?;
    let store = PgQueueStore::new(pool.clone());

    // AC-US1-001: a second build of equal inputs leaves the table at the size of
    // the first, give or take one page per relation.
    build_queue(&store).await.context("first build")?;
    let first = units_text(&owner).await?;
    assert!(
        first.lines().count() > usize::try_from(MANY_FORMS)?,
        "every form is a unit"
    );
    let (first_size, allowance) = queue_size(&owner).await?;
    assert!(
        first_size > allowance * 20,
        "the units fill many pages: {first_size} bytes"
    );
    build_queue(&store).await.context("second build")?;
    let (second_size, _) = queue_size(&owner).await?;
    assert!(
        second_size <= first_size + allowance,
        "second build {second_size} bytes, first {first_size}, allowance {allowance}"
    );
    assert_eq!(units_text(&owner).await?, first);

    // AC-US1-002: a build that fails after emptying the table and writing units
    // rolls back, and every previous unit is present.
    let error = build_queue(&InterruptedStore(PgQueueStore::new(pool)))
        .await
        .expect_err("the build is interrupted");
    assert_eq!(
        error,
        QueueBuildError::Store(FrequencyStoreError::Unavailable)
    );
    assert_eq!(units_text(&owner).await?, first);
    Ok(())
}

#[tokio::test]
async fn knowledge_frequency_queue_missing_source_stops_with_its_reason() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_missing_source").await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    let before = stored_builds(&owner).await?;

    let cases = [
        (FrequencySource::Wordnet3, WORDNET_SOURCE_SQL),
        (FrequencySource::WordfreqEn, WORDFREQ_SOURCE_SQL),
    ];
    for (source, restore_sql) in cases {
        execute(
            &owner,
            &format!(
                "DELETE FROM knowledge.frequency_sources WHERE source_id = '{}'",
                source.as_str()
            ),
        )
        .await?;
        let error = build_queue(&store)
            .await
            .expect_err("a build needs both sources");
        assert_eq!(error, QueueBuildError::SourceNotLoaded(source));
        assert_eq!(
            error.to_string(),
            format!("source not loaded: {}", source.as_str())
        );
        assert_eq!(stored_builds(&owner).await?, before, "nothing changes");
        execute(&owner, restore_sql).await?;
    }
    Ok(())
}

type RankRow = (String, String, String, i32, Option<i32>);

fn rank(concept: &str, word: &str, sense: &str, count: i32, prefix: Option<i32>) -> RankRow {
    (
        concept.to_owned(),
        word.to_owned(),
        sense.to_owned(),
        count,
        prefix,
    )
}

/// WordNet senses and dictionary meanings of `bank`, `bat`, `bass`, `car` and
/// `auto`.
async fn seed_meaning_ranks(owner: &PgPool) -> Result<()> {
    // `bank`: three linked senses over two parts of speech. `bat`: the top sense
    // has no dictionary meaning. `bass`: the two top counts are equal. `car` and
    // `auto` share one WordNet gloss and each lists the same meaning text.
    execute(
        owner,
        "INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
             tag_count)
         VALUES ('wordnet-3', 'bank%1:17:01::', 'bank', 'n',
                 'sloping land beside a body of water; \"they pulled the canoe up\"', 25),
                ('wordnet-3', 'bank%1:14:00::', 'bank', 'n',
                 'a financial institution that accepts deposits', 20),
                ('wordnet-3', 'bank%2:40:00::', 'bank', 'v',
                 'do business with a bank or keep an account at a bank', 22),
                ('wordnet-3', 'bat%1:05:00::', 'bat', 'n',
                 'nocturnal mouselike mammal with forelimbs modified to form wings', 10),
                ('wordnet-3', 'bat%1:06:00::', 'bat', 'n',
                 'a club used for hitting a ball in various games', 4),
                ('wordnet-3', 'bass%1:07:01::', 'bass', 'n',
                 'the lowest part of the musical range', 5),
                ('wordnet-3', 'bass%1:13:01::', 'bass', 'n',
                 'the lean flesh of a saltwater fish of the family Serranidae', 5),
                ('wordnet-3', 'car%1:06:00::', 'car', 'n',
                 'a motor vehicle with four wheels; usually propelled by an engine', 70),
                ('wordnet-3', 'auto%1:06:00::', 'auto', 'n',
                 'a motor vehicle with four wheels; usually propelled by an engine', 8)",
    )
    .await?;
    let meanings = [
        (
            "10:0",
            "bank",
            "noun",
            "the sloping land beside a river or other body of water",
        ),
        (
            "10:1",
            "bank",
            "noun",
            "a financial institution that accepts deposits and lends money",
        ),
        ("10:2", "bank", "verb", "to keep an account at a bank"),
        (
            "11:0",
            "bat",
            "noun",
            "a club used for hitting the ball in cricket or baseball",
        ),
        ("12:0", "bass", "noun", "the lowest part in musical harmony"),
        (
            "12:1",
            "bass",
            "noun",
            "an edible saltwater fish of the family Serranidae",
        ),
        (
            "13:0",
            "car",
            "noun",
            "a motor vehicle with four wheels and an engine",
        ),
        (
            "14:0",
            "auto",
            "noun",
            "a motor vehicle with four wheels and an engine",
        ),
    ];
    for (sense_key, word, pos, gloss) in meanings {
        execute(
            owner,
            &format!(
                "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                     lookup_key, display_form, pos, gloss, concept_key, base_form)
                 VALUES ('{ACTIVE_VERSION}', '{sense_key}', 'en', '{word}', '{word}', '{pos}',
                         '{gloss}', 'c-{word}-{sense_key}', NULL)"
            ),
        )
        .await?;
    }
    Ok(())
}

/// Text of every meaning rank row, in key order: the bytes a build stored.
async fn ranks_text(owner: &PgPool) -> Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(string_agg(m::text, E'\\n'
                             ORDER BY m.source_version_id, m.concept_key), '')
         FROM knowledge.meaning_ranks m",
    )
    .fetch_one(owner)
    .await?)
}

#[tokio::test]
async fn knowledge_frequency_queue_stores_meaning_ranks_of_each_word() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_meaning_ranks").await?;
    seed_meaning_ranks(&owner).await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("build queue")?;

    let ranks: Vec<RankRow> = sqlx::query_as(
        "SELECT concept_key, english_key, wordnet_sense_key, tag_count, prefix_rank
         FROM knowledge.meaning_ranks
         WHERE source_version_id::text = $1
         ORDER BY english_key, prefix_rank NULLS LAST, wordnet_sense_key",
    )
    .bind(ACTIVE_VERSION)
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        ranks,
        [
            // Two words, one gloss: each sense ranks the meaning of its own word.
            rank("c-auto-14:0", "auto", "auto%1:06:00::", 8, Some(1)),
            // Linked top sense: one prefix over nouns and verbs, by count.
            rank("c-bank-10:0", "bank", "bank%1:17:01::", 25, Some(1)),
            rank("c-bank-10:2", "bank", "bank%2:40:00::", 22, Some(2)),
            rank("c-bank-10:1", "bank", "bank%1:14:00::", 20, Some(3)),
            // Tie at the top: both senses linked, no prefix.
            rank("c-bass-12:0", "bass", "bass%1:07:01::", 5, None),
            rank("c-bass-12:1", "bass", "bass%1:13:01::", 5, None),
            // Unlinked top sense: the linked rarer sense is not ranked.
            rank("c-bat-11:0", "bat", "bat%1:06:00::", 4, None),
            rank("c-car-13:0", "car", "car%1:06:00::", 70, Some(1)),
        ]
    );
    for (concept, word, sense, ..) in &ranks {
        assert!(
            concept.starts_with(&format!("c-{word}-")) && sense.starts_with(&format!("{word}%")),
            "a rank belongs to one English word: {concept} {word} {sense}"
        );
    }
    Ok(())
}

/// Feature 025 FR-002: a full word stored on senses changes no unit and no
/// meaning rank of the next build.
#[tokio::test]
async fn knowledge_frequency_queue_alternative_of_changes_no_unit_or_rank() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_alternative_of").await?;
    seed_meaning_ranks(&owner).await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("build without links")?;
    let before = (units_text(&owner).await?, ranks_text(&owner).await?);
    assert!(!before.0.is_empty() && !before.1.is_empty());

    // Ranked meanings, an untranslated word, an inflection and a word with an
    // inflection sense all name `car` as their full word.
    let linked = sqlx::query(
        "UPDATE knowledge.l0_entry_senses SET alternative_of = 'car'
          WHERE source_version_id::text = $1 AND lookup_key <> 'car'",
    )
    .bind(ACTIVE_VERSION)
    .execute(&owner)
    .await?
    .rows_affected();
    assert_eq!(linked, 15, "every sense but that of car names it");

    build_queue(&store).await.context("build with links")?;
    assert_eq!(
        (units_text(&owner).await?, ranks_text(&owner).await?),
        before,
        "units and meaning ranks are byte-equal"
    );
    Ok(())
}

/// Feature 027 FR-006: a spelling link with its rule changes no unit and no
/// meaning rank of the next build.
#[tokio::test]
async fn knowledge_frequency_queue_spelling_link_changes_no_unit_or_rank() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_spelling_link").await?;
    seed_meaning_ranks(&owner).await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    build_queue(&store).await.context("build without links")?;
    let before = (units_text(&owner).await?, ranks_text(&owner).await?);
    assert!(!before.0.is_empty() && !before.1.is_empty());

    // Ranked meanings link by a whole-sense spelling rule, every other sense by
    // a gloss spelling rule; all name `car` as their target.
    let linked = sqlx::query(
        "UPDATE knowledge.l0_entry_senses SET alternative_of = 'car',
                alternative_rule = CASE WHEN lookup_key IN ('bank', 'bass', 'bat', 'auto')
                                        THEN 'spelling-alt-of/1'
                                        ELSE 'spelling-gloss/1' END
          WHERE source_version_id::text = $1 AND lookup_key <> 'car'",
    )
    .bind(ACTIVE_VERSION)
    .execute(&owner)
    .await?
    .rows_affected();
    assert_eq!(linked, 15, "every sense but that of car names it");
    let rules: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT alternative_rule FROM knowledge.l0_entry_senses
          WHERE alternative_rule IS NOT NULL ORDER BY 1",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(rules, ["spelling-alt-of/1", "spelling-gloss/1"]);

    build_queue(&store)
        .await
        .context("build with spelling links")?;
    assert_eq!(
        (units_text(&owner).await?, ranks_text(&owner).await?),
        before,
        "units and meaning ranks are byte-equal"
    );
    Ok(())
}

#[tokio::test]
async fn knowledge_frequency_queue_page_size_keeps_units_and_ranks() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_page_size").await?;
    seed_meaning_ranks(&owner).await?;
    // 024 T002: `ok` has two senses whose display forms differ from its key;
    // the first in byte order is its display form.
    execute(
        &owner,
        &format!(
            "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                 lookup_key, display_form, pos, gloss, concept_key, base_form)
             VALUES ('{ACTIVE_VERSION}', '30:0', 'en', 'ok', 'OK', 'adj', 'all right',
                     'c-ok', NULL),
                    ('{ACTIVE_VERSION}', '30:1', 'en', 'ok', 'O.K.', 'adj', 'acceptable',
                     'c-ok-2', NULL)"
        ),
    )
    .await?;
    let store = PgQueueStore::new(import_pool(&db).await?);

    build_queue(&store).await.context("default build")?;
    let default = (units_text(&owner).await?, ranks_text(&owner).await?);
    assert_eq!(default.1.lines().count(), 8, "every rank is stored");
    let displays: Vec<(String, String)> = sqlx::query_as(
        "SELECT lookup_key, display_form FROM knowledge.queue_units
         WHERE lookup_key IN ('ok', 'runs') ORDER BY lookup_key",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        displays,
        [
            ("ok".to_owned(), "O.K.".to_owned()),
            ("runs".to_owned(), "runs".to_owned())
        ],
        "a differing display form is kept; an equal one displays as the key"
    );
    // One key per page puts a boundary between every two keys, including after
    // the three meanings of `bank` and the two senses of `ok`, `runs` and `saw`.
    let large = NonZeroU32::new(1_000_000).context("non-zero")?;
    for (page_keys, headword_page_keys) in [
        (NonZeroU32::MIN, NonZeroU32::MIN),
        (large, large),
        (large, NonZeroU32::MIN),
        (NonZeroU32::MIN, large),
    ] {
        build_queue_paged(&store, page_keys, headword_page_keys)
            .await
            .with_context(|| {
                format!("build with pages of {page_keys} and {headword_page_keys} keys")
            })?;
        assert_eq!(
            (units_text(&owner).await?, ranks_text(&owner).await?),
            default,
            "pages of {page_keys} meaning keys and {headword_page_keys} headword keys \
             store byte-equal units and ranks"
        );
    }
    Ok(())
}

/// Every page of English meanings read with at most `keys` keys per page.
async fn meaning_pages(
    session: &mut dyn QueueSession,
    version: SourceVersionId,
    keys: u32,
) -> Result<Vec<Vec<EnglishMeaning>>> {
    let mut pages: Vec<Vec<EnglishMeaning>> = Vec::new();
    loop {
        let after = pages
            .last()
            .and_then(|page| page.last())
            .map(|meaning| meaning.key.clone());
        let page = session
            .english_meanings_page(version, after.as_deref(), keys)
            .await
            .map_err(|error| anyhow!("read a page of meanings: {error:?}"))?;
        if page.is_empty() {
            return Ok(pages);
        }
        pages.push(page);
    }
}

#[tokio::test]
async fn knowledge_frequency_queue_meaning_pages_hold_whole_keys_with_senses() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_meaning_pages").await?;
    // `bank` has three meanings; `bark` has a WordNet sense but no meaning;
    // `Bass` sorts before `auto` in byte order. The seeded words `dog`, `run`,
    // `saw`, `see` and `quokka` have meanings but no WordNet sense.
    execute(
        &owner,
        "INSERT INTO knowledge.sense_counts (source_id, sense_key, lookup_key, pos, gloss,
             tag_count)
         VALUES ('wordnet-3', 'auto%1', 'auto', 'n', 'a motor vehicle', 8),
                ('wordnet-3', 'bank%1', 'bank', 'n', 'sloping land', 25),
                ('wordnet-3', 'bank%2', 'bank', 'n', 'a financial institution', 20),
                ('wordnet-3', 'bark%1', 'bark', 'n', 'tough outer covering', 3),
                ('wordnet-3', 'bass%1', 'bass', 'n', 'the lowest part', 5),
                ('wordnet-3', 'Bass%1', 'Bass', 'n', 'a brewery', NULL),
                ('wordnet-3', 'car%1', 'car', 'n', 'a motor vehicle', 70)",
    )
    .await?;
    execute(
        &owner,
        &format!(
            "INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                 lookup_key, display_form, pos, gloss, concept_key, base_form)
             VALUES ('{ACTIVE_VERSION}', '20:0', 'en', 'auto', 'auto', 'noun', 'a car',
                     'c-auto', NULL),
                    ('{ACTIVE_VERSION}', '21:2', 'en', 'bank', 'bank', 'verb',
                     'to keep money', NULL, NULL),
                    ('{ACTIVE_VERSION}', '21:0', 'en', 'bank', 'bank', 'noun',
                     'land beside a river', 'c-shore', NULL),
                    ('{ACTIVE_VERSION}', '21:1', 'en', 'bank', 'bank', 'noun',
                     'a financial institution', 'c-money', NULL),
                    ('{ACTIVE_VERSION}', '22:0', 'en', 'bass', 'bass', 'noun',
                     'the lowest part in harmony', 'c-low', NULL),
                    ('{ACTIVE_VERSION}', '23:0', 'en', 'Bass', 'Bass', 'noun',
                     'a brewery', 'c-brewery', NULL),
                    ('{ACTIVE_VERSION}', '24:0', 'en', 'car', 'car', 'noun', 'a car',
                     'c-car', NULL),
                    ('{OLD_VERSION}', '24:0', 'en', 'car', 'car', 'noun',
                     'a car of the old version', 'c-car-old', NULL)"
        ),
    )
    .await?;
    let store = PgQueueStore::new(import_pool(&db).await?);
    let mut session = store
        .begin()
        .await
        .map_err(|error| anyhow!("begin: {error:?}"))?;
    let version = session.active_version().context("active version")?;

    let all = meaning_pages(session.as_mut(), version, 1_000).await?;
    assert_eq!(all.len(), 1, "one page holds every key");
    let all = all.concat();
    let rows: Vec<(&str, &str)> = all
        .iter()
        .map(|meaning| (meaning.key.as_str(), meaning.gloss.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Bass", "a brewery"),
            ("auto", "a car"),
            ("bank", "land beside a river"),
            ("bank", "a financial institution"),
            ("bank", "to keep money"),
            ("bass", "the lowest part in harmony"),
            ("car", "a car"),
        ],
        "keys with senses in byte order, meanings by sense key"
    );

    for keys in [1, 2] {
        let pages = meaning_pages(session.as_mut(), version, keys).await?;
        assert_eq!(
            pages.concat(),
            all,
            "pages of {keys} keys read every meaning"
        );
        let mut seen: Vec<&str> = Vec::new();
        for page in &pages {
            let mut page_keys: Vec<&str> = page.iter().map(|m| m.key.as_str()).collect();
            page_keys.dedup();
            assert!(page_keys.len() <= keys as usize, "at most {keys} keys");
            for key in page_keys {
                assert!(!seen.contains(&key), "{key} is never split across pages");
                seen.push(key);
            }
        }
    }
    let ones = meaning_pages(session.as_mut(), version, 1).await?;
    assert_eq!(ones[2].len(), 3, "the three meanings of bank are one page");
    Ok(())
}

/// Import URL of `db` whose sessions start as the operator import role.
fn import_connection(db: &IsolatedDatabase) -> Result<KnowledgeImportConnection> {
    let mut url = url::Url::parse(&db.database_url()).context("database URL")?;
    url.query_pairs_mut()
        .append_pair("options", "-c role=lewo_knowledge_import");
    KnowledgeImportConnection::new(url.to_string()).context("import connection")
}

#[tokio::test]
async fn knowledge_frequency_queue_operator_commands_report_unknown_and_missing_builds()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let (db, owner) = seeded(&env, "knowledge_frequency_queue_operator").await?;
    let connection = import_connection(&db)?;

    // Only the build of the superseded version exists.
    let error = run_queue_read(&connection, 10)
        .await
        .expect_err("no current build");
    assert_eq!(
        (error.exit_code(), error.to_string()),
        (2, "dictionary version changed".to_owned())
    );

    let build = run_queue_build(&connection).await.context("rank")?;
    assert_eq!((build.positioned, build.folded), (6, 1));
    let lines: Vec<String> = run_queue_read(&connection, 10)
        .await
        .context("queue")?
        .iter()
        .map(queue_line)
        .collect();
    assert_eq!(
        lines,
        [
            "1\tsee\tsee\t6.00\t6.00",
            "2\tdog\tdog\t5.50\t5.50",
            "3\trun\trun\t5.30\t5.00",
            "4\tsaw\tsaw\t5.00\t5.00",
            "5\tgonna\tgonna\t4.00\t4.00",
            "6\tquokka\tquokka\tunknown\tunknown",
        ]
    );

    execute(
        &owner,
        "DELETE FROM knowledge.frequency_sources WHERE source_id = 'wordnet-3'",
    )
    .await?;
    let error = run_queue_read(&connection, 10)
        .await
        .expect_err("the build lost a source");
    assert_eq!(
        (error.exit_code(), error.to_string()),
        (2, "source changed".to_owned())
    );
    let error = run_queue_build(&connection)
        .await
        .expect_err("rank needs both sources");
    assert_eq!(
        (error.exit_code(), error.to_string()),
        (2, "source not loaded: wordnet-3".to_owned())
    );

    let request = FrequencyImportRequest::parse(
        "wordnet-3",
        std::path::PathBuf::from("/nonexistent/WNdb-3.0.tar.gz"),
        &"0f".repeat(32),
        "3.0",
    )?;
    let error = run_frequency_import(&connection, request)
        .await
        .expect_err("missing file");
    assert_eq!(error.exit_code(), 1);
    Ok(())
}
