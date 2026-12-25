//! Coverage report of feature 020 (T029, FR-019, AC-US4-001).
//!
//! The owner writes a current build of the active version by hand; the report is
//! read under the `lewo_knowledge_import` role. Every metric of data-model.md
//! "Coverage report" is compared, as numerator and denominator, with a count made
//! by hand for the first 3 and the first 10 units. Every report language has a
//! gap. Rows of a superseded version, rows in `sr` (not a report language beside
//! its script variants) and a folded unit are not counted. Without a current
//! build the read stops.
//!
//! Units in queue order (English senses and their concepts):
//!
//! | # | Unit | Concepts |
//! |---|---|---|
//! | 1 | water | c-water-1, c-water-2 |
//! | 2 | run | c-run |
//! | 3 | gonna | no English sense |
//! | 4 | bank | c-bank-1, and a sense without a concept |
//! | 5 | the | one sense without a concept |
//! | 6 | field | c-field |
//! | 7 | dog | c-dog |
//! | 8 | hound | c-dog |
//!
//! Rows are seeded in ru, sr-Cyrl and sr-Latn only, besides the rows in `sr`.
//! Report languages `T` of the declared tags en, ru, sr, sr-Cyrl, sr-Latn (3):
//! ru, sr-Cyrl, sr-Latn. Cells with a row: c-water-1 all 3 (and `sr`); c-water-2
//! ru, sr-Latn; c-run none (only `sr`, and `ru` in the superseded version);
//! c-bank-1 sr-Cyrl, sr-Latn (derived only); c-field ru, sr-Cyrl, sr-Latn; c-dog
//! sr-Latn. Ranked: c-water-1, c-water-2, c-dog.
//!
//! T030 (AC-US4-002, contracts/README.md "Operator command"): the composition of
//! `coverage --top N[,N...]` exits 2 with the reason while no current build
//! exists, and its text shows each metric as numerator / denominator, the
//! derived Latin cells and the unverified Serbian forms on their own lines, and
//! ends with the closing sentence of data-model.md.
//!
//! Feature 030 T012 (FR-010): the printed report is checked for any number and
//! order of declared languages: the lines of ru, sr-Cyrl and sr-Latn are exact,
//! every other language line counts 0 meanings, and the filled cells are counted
//! over the printed languages.
//!
//! Feature 021 T005 (FR-002): the labelled `je` form carries the tags that
//! `wiktextract-mapping/3` stores for it, script tag first, and is not counted as
//! an unverified Serbian form.
//!
//! Feature 021 T003 (FR-006, AC-US1-002): with sequential scans off for the test
//! database, the operator run increases the index scans of
//! `l0_entry_senses_lookup_idx` and prints the same report.
//!
//! Feature 023 T003 (FR-003, AC-US2-001): a coverage read started while a build
//! holds the lock `knowledge.frequency` waits, and after the build commits it
//! reports the units of the new build.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use api_runtime::composition::knowledge_import::{
    COVERAGE_CLOSING, KnowledgeImportConnection, coverage_text, parse_tops, run_coverage_read,
};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::build_queue::{QueueReadError, StaleBuild};
use knowledge::application::coverage::{
    CoverageData, CoverageReport, LanguageCoverage, Ratio, UnverifiedForm, coverage_report,
    report_languages,
};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::infrastructure::coverage_store::PgCoverageStore;
use knowledge::infrastructure::wiktextract::mapping::{MappingCounts, map_line};
use knowledge::infrastructure::wiktextract::model::parse_line;
use knowledge::infrastructure::wiktionary_source::wiktionary_declaration;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const OLD_VERSION: &str = "0190f5d2-0000-7000-8000-00000000c001";
const ACTIVE_VERSION: &str = "0190f5d2-0000-7000-8000-00000000c002";

/// Every declared tag is a catalogue option in this fixture.
struct All;

impl LanguageCatalogue for All {
    fn contains(&self, _tag: &str) -> bool {
        true
    }
}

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

/// Concept, language, match key, display form, tags, derived from.
type TranslationRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

/// Sources, both dictionary versions, English senses and translation rows.
async fn seed_dictionary(owner: &PgPool) -> Result<()> {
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
             INSERT INTO knowledge.source_versions (source_version_id, source_id,
                 declaration_version, version_label, file_digest, status, imported_at,
                 activated_at, delete_after)
             VALUES ('{OLD_VERSION}', 'wiktionary-en-wiktextract', 1, 'old',
                     pg_catalog.decode(repeat('01', 32), 'hex'), 'superseded', now(), now(),
                     now() + interval '5 days'),
                    ('{ACTIVE_VERSION}', 'wiktionary-en-wiktextract', 1, 'active',
                     pg_catalog.decode(repeat('02', 32), 'hex'), 'active', now(), now(), NULL);
             INSERT INTO knowledge.l0_entry_senses (source_version_id, sense_key, lang,
                 lookup_key, display_form, pos, gloss, concept_key, base_form)
             VALUES ('{ACTIVE_VERSION}', '1:0', 'en', 'water', 'water', 'noun',
                     'a clear liquid', 'c-water-1', NULL),
                    ('{ACTIVE_VERSION}', '1:1', 'en', 'water', 'water', 'verb',
                     'to pour water on', 'c-water-2', NULL),
                    ('{ACTIVE_VERSION}', '2:0', 'en', 'run', 'run', 'verb',
                     'to move swiftly', 'c-run', NULL),
                    ('{ACTIVE_VERSION}', '4:0', 'en', 'bank', 'bank', 'noun',
                     'the edge of a river', 'c-bank-1', NULL),
                    ('{ACTIVE_VERSION}', '4:1', 'en', 'bank', 'bank', 'noun',
                     'a row of similar things', NULL, NULL),
                    ('{ACTIVE_VERSION}', '5:0', 'en', 'the', 'the', 'article',
                     'definite article', NULL, NULL),
                    ('{ACTIVE_VERSION}', '6:0', 'en', 'field', 'field', 'noun',
                     'open land', 'c-field', NULL),
                    ('{ACTIVE_VERSION}', '7:0', 'en', 'dog', 'dog', 'noun',
                     'a domesticated canid', 'c-dog', NULL),
                    ('{ACTIVE_VERSION}', '8:0', 'en', 'hound', 'hound', 'noun',
                     'a dog', 'c-dog', NULL),
                    ('{OLD_VERSION}', '2:0', 'en', 'run', 'run', 'verb',
                     'to move swiftly', 'c-run', NULL)"
        ),
    )
    .await?;
    let rows: [TranslationRow; 17] = [
        ("c-water-1", "ru", "вода", "вода", "{}", None),
        ("c-water-1", "sr-Cyrl", "voda", "вода", "{Cyrillic}", None),
        ("c-water-1", "sr-Latn", "voda", "voda", "{}", None),
        // `sr` has script variants among the declared tags: never a report language.
        ("c-water-1", "sr", "voda", "voda", "{}", None),
        ("c-water-2", "ru", "поливать", "поливать", "{}", None),
        // `je` with a confirming label, as the mapping stores it (`LABELLED_SOURCE`).
        (
            "c-water-2",
            "sr-Latn",
            "zalijevati",
            "zalijevati",
            "{Latin,Serbian}",
            None,
        ),
        ("c-run", "sr", "trčati", "trčati", "{}", None),
        ("c-bank-1", "sr-Cyrl", "obala", "обала", "{Cyrillic}", None),
        ("c-bank-1", "sr-Latn", "obala", "obala", "{}", Some("обала")),
        ("c-field", "ru", "поле", "поле", "{}", None),
        // `je` without a label or pair, in both scripts.
        ("c-field", "sr-Cyrl", "polje", "поље", "{Cyrillic}", None),
        ("c-field", "sr-Latn", "polje", "polje", "{}", None),
        ("c-dog", "sr-Latn", "pas", "pas", "{}", None),
        // Rows of meanings outside `M` or of another version are never counted.
        ("c-cat", "ru", "кошка", "кошка", "{}", None),
        ("c-cat", "sr-Latn", "mačka", "mačka", "{}", None),
        ("c-dog", "ru", "собака", "собака", "{}", None),
        ("c-run", "ru", "бежать", "бежать", "{}", None),
    ];
    for (index, (concept, lang, key, form, tags, derived_from)) in rows.iter().enumerate() {
        // The last two rows belong to the superseded version.
        let version = if index >= rows.len() - 2 {
            OLD_VERSION
        } else {
            ACTIVE_VERSION
        };
        let (derivation, derived_from) = derived_from.map_or_else(
            || ("NULL".to_owned(), "NULL".to_owned()),
            |from| ("'sr-cyrl-latn/1'".to_owned(), format!("'{from}'")),
        );
        execute(
            owner,
            &format!(
                "INSERT INTO knowledge.l0_translations (source_version_id, concept_key, lang,
                     lookup_key, display_form, variant_tags, derivation, derived_from)
                 VALUES ('{version}', '{concept}', '{lang}', '{key}', '{form}', '{tags}',
                         {derivation}, {derived_from})"
            ),
        )
        .await?;
    }
    Ok(())
}

/// Source translation of the labelled `je` row of the fixture.
const LABELLED_SOURCE: &str = r#"{"code":"sh","word":"zalijevati","tags":["Latin","Serbian"]}"#;

/// `variant_tags` that the mapping stores for one translation of a single-sense line,
/// as a text array literal.
fn stored_tags(translation: &str) -> String {
    let line = parse_line(&format!(
        r#"{{"word":"water","lang_code":"en","pos":"verb",
            "senses":[{{"glosses":["to pour water on"]}}],"translations":[{translation}]}}"#
    ))
    .expect("line decodes");
    let mapped = map_line(1, &line, &mut MappingCounts::default());
    let [row] = mapped.translations.as_slice() else {
        panic!("one row: {:?}", mapped.translations);
    };
    format!("{{{}}}", row.variant_tags.join(","))
}

/// A current build of the active version: its units and meaning ranks.
async fn seed_build(owner: &PgPool) -> Result<()> {
    execute(
        owner,
        &format!(
            "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
                 wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
             VALUES ('{ACTIVE_VERSION}', pg_catalog.decode(repeat('aa', 32), 'hex'),
                     pg_catalog.decode(repeat('bb', 32), 'hex'), 'lexeme-normalization/2',
                     'frequency-queue/1', 'wordnet-link/1', now());
             INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
                 form_zipf, lemma_zipf, position, folded_into)
             VALUES ('{ACTIVE_VERSION}', 'water', 'water', 6.00, 6.00, 1, NULL),
                    ('{ACTIVE_VERSION}', 'run', 'run', 5.90, 5.95, 2, NULL),
                    ('{ACTIVE_VERSION}', 'runs', 'runs', 5.10, NULL, NULL, 'run'),
                    ('{ACTIVE_VERSION}', 'gonna', 'gonna', 5.80, 5.80, 3, NULL),
                    ('{ACTIVE_VERSION}', 'bank', 'bank', 5.70, 5.70, 4, NULL),
                    ('{ACTIVE_VERSION}', 'the', 'the', 5.60, 5.60, 5, NULL),
                    ('{ACTIVE_VERSION}', 'field', 'field', 5.50, 5.50, 6, NULL),
                    ('{ACTIVE_VERSION}', 'dog', 'dog', 5.40, 5.40, 7, NULL),
                    ('{ACTIVE_VERSION}', 'hound', 'hound', 4.00, 4.00, 8, NULL);
             INSERT INTO knowledge.meaning_ranks (source_version_id, concept_key, english_key,
                 wordnet_sense_key, tag_count, prefix_rank)
             VALUES ('{ACTIVE_VERSION}', 'c-water-1', 'water', 'water%1:27:00::', 40, 1),
                    ('{ACTIVE_VERSION}', 'c-water-2', 'water', 'water%2:30:00::', 10, 2),
                    ('{ACTIVE_VERSION}', 'c-bank-1', 'bank', 'bank%1:17:01::', 25, NULL),
                    ('{ACTIVE_VERSION}', 'c-dog', 'dog', 'dog%1:05:00::', 42, 1)"
        ),
    )
    .await
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator,
    }
}

fn tag(value: &str) -> LanguageTag {
    LanguageTag::parse(value, &All).expect("catalogue option")
}

/// (language, meanings with a row, units with a meaning in it).
fn per_language(counts: &[(&str, u64, u64)], m: u64, d: u64) -> Vec<LanguageCoverage> {
    counts
        .iter()
        .map(|&(language, meanings, units)| LanguageCoverage {
            language: tag(language),
            meanings: ratio(meanings, m),
            units: ratio(units, d),
        })
        .collect()
}

fn unverified(concept_key: &str, language: &str, display_form: &str) -> UnverifiedForm {
    UnverifiedForm {
        concept_key: concept_key.to_owned(),
        language: language.to_owned(),
        display_form: display_form.to_owned(),
    }
}

#[tokio::test]
async fn knowledge_coverage_counts_every_metric_of_the_fixture() -> Result<()> {
    // FR-002: the fixture's labelled form has the tags the mapping stores.
    assert_eq!(stored_tags(LABELLED_SOURCE), "{Latin,Serbian}");
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_coverage").await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed_dictionary(&owner).await?;
    let store = PgCoverageStore::new(import_pool(&db).await?);
    // The declaration reports the seeded languages, and never `en` or `sr`.
    let declared = report_languages(&wiktionary_declaration()?.languages, &All)?;
    let declared: Vec<&str> = declared.iter().map(LanguageTag::as_str).collect();
    for seeded in ["ru", "sr-Cyrl", "sr-Latn"] {
        assert!(declared.contains(&seeded), "{seeded} in {declared:?}");
    }
    assert!(!declared.contains(&"en") && !declared.contains(&"sr"));
    let fixture: Vec<String> = ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"]
        .map(str::to_owned)
        .to_vec();
    let languages = report_languages(&fixture, &All)?;
    let tags: Vec<&str> = languages.iter().map(LanguageTag::as_str).collect();
    assert_eq!(tags, ["ru", "sr-Cyrl", "sr-Latn"]);

    // Without a current build the read stops with the reason.
    assert!(matches!(
        store.read_coverage(10, &languages).await,
        Err(QueueReadError::Stale(StaleBuild::NoBuild))
    ));
    seed_build(&owner).await?;
    let data = store.read_coverage(10, &languages).await?;

    // First 3 units: U = 3, D = 2 (water, run), M = 3 (c-water-1, c-water-2, c-run).
    assert_eq!(
        coverage_report(&data, 3, &languages),
        CoverageReport {
            top: 3,
            words_in_dictionary: ratio(2, 3),
            words_translated: ratio(1, 2),
            meanings_untranslated: ratio(1, 3),
            meanings_translated: ratio(2, 3),
            // 3 + 2 + 0.
            filled_cells: ratio(5, 9),
            fully_translated: ratio(1, 3),
            per_language: per_language(&[("ru", 2, 1), ("sr-Cyrl", 1, 1), ("sr-Latn", 2, 1)], 3, 2),
            ranked_meanings: ratio(2, 3),
            derived_latin_cells: 0,
            unverified_serbian: Vec::new(),
        }
    );

    // First 10 units: all 8 positioned units, U = 8, D = 7 (all but gonna),
    // M = 6 (c-water-1, c-water-2, c-run, c-bank-1, c-field, c-dog).
    assert_eq!(
        coverage_report(&data, 10, &languages),
        CoverageReport {
            top: 10,
            words_in_dictionary: ratio(7, 8),
            // water, bank, field, dog, hound; not run, not the.
            words_translated: ratio(5, 7),
            meanings_untranslated: ratio(1, 6),
            meanings_translated: ratio(5, 6),
            // 3 + 2 + 0 + 2 + 3 + 1.
            filled_cells: ratio(11, 18),
            // c-water-1, c-field.
            fully_translated: ratio(2, 6),
            per_language: per_language(&[("ru", 3, 2), ("sr-Cyrl", 3, 3), ("sr-Latn", 5, 5)], 6, 7),
            ranked_meanings: ratio(3, 6),
            derived_latin_cells: 1,
            unverified_serbian: vec![
                unverified("c-field", "sr-Cyrl", "поље"),
                unverified("c-field", "sr-Latn", "polje"),
            ],
        }
    );
    Ok(())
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

fn unit_keys(data: &CoverageData) -> Vec<String> {
    data.units.iter().map(|unit| unit.key.clone()).collect()
}

#[tokio::test]
async fn knowledge_coverage_read_waits_for_a_running_build() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_coverage_lock")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed_dictionary(&owner).await?;
    seed_build(&owner).await?;
    let store = PgCoverageStore::new(import_pool(&db).await?);
    let languages = report_languages(&wiktionary_declaration()?.languages, &All)?;
    assert_eq!(
        unit_keys(&store.read_coverage(3, &languages).await?),
        ["water", "run", "gonna"]
    );

    // AC-US2-001: a build holds the lock and has replaced the units; a read
    // started now waits for it.
    let mut build = owner.begin().await?;
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1, 0))")
        .bind("knowledge.frequency")
        .execute(&mut *build)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "TRUNCATE knowledge.queue_units;
         INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
             form_zipf, lemma_zipf, position, folded_into)
         VALUES ('{ACTIVE_VERSION}', 'dog', 'dog', 6.50, 6.50, 1, NULL),
                ('{ACTIVE_VERSION}', 'water', 'water', 6.00, 6.00, 2, NULL),
                ('{ACTIVE_VERSION}', 'run', 'run', 5.90, 5.95, 3, NULL)"
    )))
    .execute(&mut *build)
    .await?;
    let reader = tokio::spawn(async move { store.read_coverage(3, &languages).await });
    wait_for_lock_waiter(&owner).await?;
    assert!(!reader.is_finished(), "the read waits for the build");

    // After the build commits, the read reports its units.
    build.commit().await?;
    let data = reader
        .await?
        .map_err(|error| anyhow!("coverage read: {error}"))?;
    assert_eq!(unit_keys(&data), ["dog", "water", "run"]);
    Ok(())
}

/// Import URL of `db` whose sessions start as the operator import role.
fn import_connection(db: &IsolatedDatabase) -> Result<KnowledgeImportConnection> {
    let mut url = url::Url::parse(&db.database_url()).context("database URL")?;
    url.query_pairs_mut()
        .append_pair("options", "-c role=lewo_knowledge_import");
    KnowledgeImportConnection::new(url.to_string()).context("import connection")
}

/// Index scans of `l0_entry_senses_lookup_idx` the statistics report now.
async fn lookup_index_scans(owner: &PgPool) -> Result<i64> {
    sqlx::query("SELECT pg_catalog.pg_stat_clear_snapshot()")
        .execute(owner)
        .await?;
    sqlx::query_scalar(
        "SELECT idx_scan FROM pg_catalog.pg_stat_user_indexes
         WHERE schemaname = 'knowledge' AND indexrelname = 'l0_entry_senses_lookup_idx'",
    )
    .fetch_one(owner)
    .await
    .context("lookup index scans")
}

/// Waits until the closed sessions of a run have reported more index scans than `before`.
async fn wait_for_lookup_index_scans(owner: &PgPool, before: i64) -> Result<()> {
    for _ in 0..150 {
        if lookup_index_scans(owner).await? > before {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    anyhow::bail!("coverage did not scan l0_entry_senses_lookup_idx")
}

#[tokio::test]
async fn knowledge_coverage_operator_command_prints_the_report_text() -> Result<()> {
    assert_eq!(
        parse_tops("1000,3000").map_err(anyhow::Error::msg)?,
        [1000, 3000]
    );
    assert!(parse_tops("1000,").is_err());
    assert!(parse_tops("ten").is_err());

    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_coverage_operator")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    seed_dictionary(&owner).await?;
    let connection = import_connection(&db)?;

    let error = run_coverage_read(&connection, &[10])
        .await
        .expect_err("no current build");
    assert_eq!(
        (error.exit_code(), error.to_string()),
        (2, "no build".to_owned())
    );

    seed_build(&owner).await?;
    // FR-006: with sequential scans off, the run reads L0 through its lookup index.
    execute(
        &owner,
        &format!("ALTER DATABASE \"{}\" SET enable_seqscan = off", db.name()),
    )
    .await?;
    let before = lookup_index_scans(&owner).await?;
    let reports = run_coverage_read(&connection, &[3, 10])
        .await
        .context("coverage")?;
    wait_for_lookup_index_scans(&owner, before).await?;
    let texts: Vec<String> = reports.iter().map(coverage_text).collect();
    assert_eq!(texts.len(), 2);
    assert!(
        texts[0].starts_with("coverage of the first 3 units\nwords in the dictionary: 2 / 3\n")
    );
    assert!(texts[0].ends_with(&format!(
        "not verified Serbian forms: 0\n{COVERAGE_CLOSING}"
    )));
    // FR-010: the printed languages come from the declaration, in any number and
    // order. The seeded ones have exact lines; every other one counts 0 meanings.
    let printed: Vec<&str> = texts[1]
        .lines()
        .skip_while(|line| !line.starts_with("fully translated meanings: "))
        .skip(1)
        .take_while(|line| !line.starts_with("meanings with a rank: "))
        .map(|line| line.split_once(": ").map_or(line, |(tag, _)| tag))
        .collect();
    for seeded in ["ru", "sr-Cyrl", "sr-Latn"] {
        assert_eq!(
            printed.iter().filter(|&&tag| tag == seeded).count(),
            1,
            "{seeded} in {printed:?}"
        );
    }
    let language_line = |tag: &str| match tag {
        "ru" => "ru: meanings 3 / 6, words 2 / 7".to_owned(),
        "sr-Cyrl" => "sr-Cyrl: meanings 3 / 6, words 3 / 7".to_owned(),
        "sr-Latn" => "sr-Latn: meanings 5 / 6, words 5 / 7".to_owned(),
        other => format!("{other}: meanings 0 / 6, words 0 / 7"),
    };
    let language_lines: Vec<String> = printed.iter().map(|tag| language_line(tag)).collect();
    // 3 + 2 + 0 + 2 + 3 + 1 cells over 6 meanings times the printed languages.
    let cells = 6 * printed.len();
    assert_eq!(
        texts[1],
        format!(
            "coverage of the first 10 units
words in the dictionary: 7 / 8
words with a translated meaning: 5 / 7
meanings without translation: 1 / 6
meanings with a translation: 5 / 6
filled cells: 11 / {cells}
fully translated meanings: {fully} / 6
{languages}
meanings with a rank: 3 / 6
cells filled only by derived sr-Latn rows: 1
not verified Serbian forms: 2
  c-field\tsr-Cyrl\tпоље
  c-field\tsr-Latn\tpolje
Completeness of the meanings the dictionary lists. Missing meanings and correctness are not measured.",
            // c-water-1 and c-field have a row in every seeded language only.
            fully = if printed.len() == 3 { 2 } else { 0 },
            languages = language_lines.join("\n"),
        )
    );
    Ok(())
}
