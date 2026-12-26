//! Feature 018 operator snapshot import and activation (T027, AC-US5-002, FM-011).
//!
//! Fixture v1 is imported and activated through the `knowledge` public interface
//! under the `lewo_knowledge_import` capability role. A wrong digest and a corrupt
//! line then abort the import; the source versions, L0 and every L2 table stay
//! byte-identical.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::import_snapshot::{
    ImportError, ImportStoreError, SnapshotDigest, SnapshotError, VersionLabel,
};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Text dump of one table, rows in a fixed order.
macro_rules! dump_sql {
    ($table:literal) => {
        concat!(
            "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM ",
            $table,
            " AS t"
        )
    };
}

/// Tables whose content a failed import must leave unchanged: versions, L0 and L2.
const OBSERVED_TABLES: &[&str] = &[
    dump_sql!("knowledge.source_versions"),
    dump_sql!("knowledge.l0_entry_senses"),
    dump_sql!("knowledge.l0_translations"),
    dump_sql!("knowledge.lexemes"),
    dump_sql!("knowledge.concepts"),
    dump_sql!("knowledge.senses"),
    dump_sql!("knowledge.provenance_entries"),
];

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
}

fn fixture_digest(name: &str) -> Result<SnapshotDigest> {
    let text = String::from_utf8(fixture(name)?)?;
    SnapshotDigest::parse_hex(text.trim()).map_err(|error| anyhow::anyhow!("{error}"))
}

fn label(value: &str) -> VersionLabel {
    VersionLabel::parse(value).expect("valid label")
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

/// Deterministic text dump of every observed table, compared byte for byte.
async fn dump(owner: &PgPool) -> Result<Vec<String>> {
    let mut tables = Vec::with_capacity(OBSERVED_TABLES.len());
    for sql in OBSERVED_TABLES {
        let text: String = sqlx::query_scalar(*sql).fetch_one(owner).await?;
        tables.push(format!("{sql}\n{text}"));
    }
    Ok(tables)
}

/// One record of each L2 table with provenance from the active version, so that
/// the byte-identity check covers a non-empty knowledge base.
async fn seed_l2(owner: &PgPool, source_version_id: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO knowledge.lexemes (lexeme_id, lang, normalized_form, subject_type,
             lexical_category, display_form)
         VALUES ('0190f5d2-0000-7000-8000-000000000c01', 'en', 'dog', 'word', 'noun', 'dog')",
    )
    .execute(owner)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.concepts (concept_id, source_id, concept_key, status)
         VALUES ('0190f5d2-0000-7000-8000-000000000c02', 'wiktionary-en-wiktextract',
                 'dog|noun|1', 'candidate')",
    )
    .execute(owner)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.senses (sense_id, lexeme_id, concept_id, gloss, status)
         VALUES ('0190f5d2-0000-7000-8000-000000000c03', '0190f5d2-0000-7000-8000-000000000c01',
                 '0190f5d2-0000-7000-8000-000000000c02', 'a domesticated canid', 'candidate')",
    )
    .execute(owner)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.provenance_entries (record_kind, record_id, source_id,
             declaration_version, source_version_id, licence_spdx, attribution_url,
             retrieved_at, normalization_rule_version, mapping_rule_version,
             combining_rule_version)
         VALUES ('sense', '0190f5d2-0000-7000-8000-000000000c03', 'wiktionary-en-wiktextract',
                 1, $1::uuid, 'CC-BY-SA-4.0', 'https://en.wiktionary.org/wiki/dog',
                 '2026-12-01T00:00:00Z', 'lexeme-normalization/2', 'wiktextract-mapping/3',
                 'knowledge-combining/1')",
    )
    .bind(source_version_id)
    .execute(owner)
    .await?;
    Ok(())
}

/// Fixture v1 with the second line no longer valid JSON. The fixture's deflate data
/// uses stored blocks only, so the line bytes appear verbatim in the file.
fn corrupt_second_line(mut compressed: Vec<u8>) -> Vec<u8> {
    let at = compressed
        .windows(2)
        .position(|pair| pair == b"\n{")
        .expect("fixture has a second line");
    compressed[at + 1] = b'#';
    compressed
}

#[tokio::test]
async fn knowledge_snapshot_import_v1_and_failed_imports_leave_state_unchanged() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    // Import and activation of fixture v1 succeed, each with one audit line.
    let v1 = fixture("v1.jsonl.gz")?;
    let v1_digest = fixture_digest("v1.sha256")?;
    let mut audit = Vec::new();
    let report = runtime
        .import_wiktextract(v1.as_slice(), label("fixture-v1"), v1_digest, &mut audit)
        .await
        .context("import fixture v1")?;
    assert_eq!(report.file_digest, v1_digest);
    assert_eq!(report.lines, 7);
    for lang in ["en", "ru"] {
        assert!(
            report
                .languages
                .get(lang)
                .is_some_and(|counts| counts.entry_senses + counts.translations > 0),
            "v1 stores rows for {lang}: {:?}",
            report.languages
        );
    }
    // Rule `wiktextract-mapping/6` (feature 030 FR-006): translations in codes other
    // than `en`, `ru` and Serbo-Croatian store no row and count as `unmapped_code`.
    assert!(
        report
            .languages
            .keys()
            .all(|lang| ["en", "ru", "sr-Cyrl", "sr-Latn"].contains(&lang.as_str())),
        "v1 stores only catalogue rows: {:?}",
        report.languages
    );
    assert!(
        report.dropped.contains(&("unmapped_code", 17)),
        "report counts the codes outside the table: {:?}",
        report.dropped
    );
    let activation = runtime
        .activate_wiktextract(&label("fixture-v1"), &mut audit)
        .await
        .context("activate fixture v1")?;
    assert_eq!(activation.source_version_id, report.source_version_id);
    assert_eq!(activation.superseded, None);
    assert_eq!(String::from_utf8(audit)?.lines().count(), 2);

    let (active_label, active_id, l0_rows): (String, String, i64) = sqlx::query_as(
        "SELECT v.version_label, v.source_version_id::text,
                (SELECT COUNT(*) FROM knowledge.l0_entry_senses e
                  WHERE e.source_version_id = v.source_version_id)
              + (SELECT COUNT(*) FROM knowledge.l0_translations t
                  WHERE t.source_version_id = v.source_version_id)
           FROM knowledge.source_versions v
          WHERE v.source_id = 'wiktionary-en-wiktextract' AND v.status = 'active'",
    )
    .fetch_one(&owner)
    .await?;
    assert_eq!(active_label, "fixture-v1");
    let stored: u64 = report
        .languages
        .values()
        .map(|counts| counts.entry_senses + counts.translations)
        .sum();
    assert_eq!(u64::try_from(l0_rows)?, stored);

    seed_l2(&owner, &active_id).await?;
    let before = dump(&owner).await?;

    // A wrong digest aborts after every row was loaded: nothing becomes visible.
    let v2 = fixture("v2.jsonl.gz")?;
    let mut audit = Vec::new();
    let wrong = runtime
        .import_wiktextract(v2.as_slice(), label("fixture-v2"), v1_digest, &mut audit)
        .await;
    assert!(
        matches!(wrong, Err(ImportError::DigestMismatch { expected, .. }) if expected == v1_digest),
        "wrong digest must abort: {wrong:?}"
    );
    assert!(audit.is_empty(), "an aborted import writes no audit record");
    assert_eq!(dump(&owner).await?, before, "wrong digest changed state");

    // A corrupt line aborts even with the file's own digest pinned.
    let corrupt = corrupt_second_line(v1);
    let corrupt_digest =
        SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&corrupt))).expect("digest");
    let mut audit = Vec::new();
    let malformed = runtime
        .import_wiktextract(
            corrupt.as_slice(),
            label("fixture-corrupt"),
            corrupt_digest,
            &mut audit,
        )
        .await;
    assert!(
        matches!(&malformed, Err(ImportError::Snapshot(SnapshotError(message)))
            if message.starts_with("snapshot line 2:")),
        "corrupt line must abort: {malformed:?}"
    );
    assert!(audit.is_empty(), "an aborted import writes no audit record");
    assert_eq!(dump(&owner).await?, before, "corrupt line changed state");

    // The aborted labels left nothing behind, so the correct v2 still imports.
    let v2_digest = fixture_digest("v2.sha256")?;
    runtime
        .import_wiktextract(
            v2.as_slice(),
            label("fixture-v2"),
            v2_digest,
            std::io::sink(),
        )
        .await
        .context("import fixture v2 after the aborted attempts")?;
    Ok(())
}

/// Feature 020 FR-004: a translation stores its search key where it differs from the
/// match key, and NULL elsewhere.
#[tokio::test]
async fn knowledge_snapshot_import_writes_search_key_where_it_differs() -> Result<()> {
    use std::io::Write as _;

    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_search_key")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let line = r#"{"word":"dog","lang_code":"en","pos":"noun","senses":[{"glosses":["A domesticated mammal."]}],"translations":[{"code":"ru","word":"Соба\u0301ка"},{"code":"ru","word":"пёс"}]}"#;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(line.as_bytes())?;
    encoder.write_all(b"\n")?;
    let snapshot = encoder.finish()?;
    let digest =
        SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot))).expect("digest");
    runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("stress"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import stressed snapshot")?;

    let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT lookup_key, search_key, display_form FROM knowledge.l0_translations
          WHERE lang = 'ru' ORDER BY position",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        rows,
        vec![
            (
                "соба\u{301}ка".to_owned(),
                Some("собака".to_owned()),
                "Соба\u{301}ка".to_owned()
            ),
            ("пёс".to_owned(), None, "пёс".to_owned()),
        ]
    );
    Ok(())
}

/// Feature 020 FR-005, FR-006, FR-009: `Latin`, `Ekavian` and `Serbia` rows are stored,
/// out-of-scope Serbo-Croatian labels are dropped and counted in the import report.
/// Feature 021 FR-002: the confirming labels are stored after the script tags.
#[tokio::test]
async fn knowledge_snapshot_import_applies_the_serbian_label_table() -> Result<()> {
    use std::io::Write as _;

    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_serbian_labels")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let line = r#"{"word":"milk","lang_code":"en","pos":"noun","senses":[{"glosses":["A white liquid."]}],"translations":[{"code":"sh","word":"mleko","tags":["Latin"]},{"code":"sh","word":"млеко","tags":["Cyrillic","Ekavian"]},{"code":"sh","word":"hleb","tags":["Serbia"]},{"code":"sh","word":"kruh","tags":["Croatia"]},{"code":"sh","word":"mlijeko","tags":["Ijekavian","Serbia"]}]}"#;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(line.as_bytes())?;
    encoder.write_all(b"\n")?;
    let snapshot = encoder.finish()?;
    let digest =
        SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot))).expect("digest");
    let report = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("serbian-labels"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import Serbian label snapshot")?;
    assert!(
        report.dropped.contains(&("sr_out_of_scope_label", 2)),
        "report counts the out-of-scope labels: {:?}",
        report.dropped
    );

    let rows: Vec<(String, String, Vec<String>)> = sqlx::query_as(
        "SELECT lang, display_form, variant_tags FROM knowledge.l0_translations
         ORDER BY position",
    )
    .fetch_all(&owner)
    .await?;
    let row = |lang: &str, form: &str, tags: &[&str]| {
        (
            lang.to_owned(),
            form.to_owned(),
            tags.iter().map(|&t| t.to_owned()).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        rows,
        vec![
            row("sr-Latn", "mleko", &["Latin"]),
            row("sr-Cyrl", "млеко", &["Cyrillic", "Ekavian"]),
            row("sr-Latn", "hleb", &["Serbia"]),
        ]
    );
    Ok(())
}

/// Feature 022 FR-004, AC-US3-001: an unlabelled Serbian row and its `Ekavian` duplicate,
/// in one line or in two lines, are stored as one row with the label after the script
/// tag, and the report counts one duplicate.
#[tokio::test]
async fn knowledge_snapshot_import_merges_labels_of_serbian_duplicates() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_serbian_duplicates")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let milk = |translations: &str| {
        format!(
            r#"{{"word":"milk","lang_code":"en","pos":"noun","senses":[{{"glosses":["A white liquid."]}}],"translations":[{translations}]}}"#
        )
    };
    let unlabelled = r#"{"code":"sh","word":"mleko","tags":["Latin"]}"#;
    let labelled = r#"{"code":"sh","word":"mleko","tags":["Latin","Ekavian"]}"#;
    let one_line = milk(&format!("{unlabelled},{labelled}"));
    let (first, second) = (milk(unlabelled), milk(labelled));
    for (version, lines) in [
        ("one-line", vec![one_line.as_str()]),
        ("two-lines", vec![first.as_str(), second.as_str()]),
    ] {
        let (snapshot, digest) = gzip_lines(&lines)?;
        let report = runtime
            .import_wiktextract(snapshot.as_slice(), label(version), digest, std::io::sink())
            .await
            .with_context(|| format!("import {version}"))?;
        assert!(
            report.dropped.contains(&("duplicates", 1)),
            "{version}: {:?}",
            report.dropped
        );
        let rows: Vec<(String, String, Vec<String>)> = sqlx::query_as(
            "SELECT t.lang, t.display_form, t.variant_tags
               FROM knowledge.l0_translations t
               JOIN knowledge.source_versions v USING (source_version_id)
              WHERE v.version_label = $1",
        )
        .bind(version)
        .fetch_all(&owner)
        .await?;
        assert_eq!(
            rows,
            vec![(
                "sr-Latn".to_owned(),
                "mleko".to_owned(),
                vec!["Latin".to_owned(), "Ekavian".to_owned()]
            )],
            "{version}"
        );
    }
    Ok(())
}

/// Feature 020 FR-008, FR-009: a meaning with a Cyrillic form only gets a derived Latin
/// row with its rule and Cyrillic form, and the import report counts it.
#[tokio::test]
async fn knowledge_snapshot_import_stores_derived_latin_rows() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_derived_latin")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let line = r#"{"word":"life","lang_code":"en","pos":"noun","senses":[{"glosses":["Being alive."]}],"translations":[{"code":"sh","word":"жѝвот","tags":["Cyrillic"]}]}"#;
    let (snapshot, digest) = gzip_lines(&[line])?;
    let report = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("serbian-derived"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import Cyrillic-only snapshot")?;
    assert_eq!(
        report.derived,
        [
            ("sr_derived_latin", 1),
            ("spelling_alt_of", 0),
            ("spelling_gloss", 0)
        ]
    );

    type Row = (String, String, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT lang, display_form, derivation, derived_from
           FROM knowledge.l0_translations ORDER BY position",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        rows,
        vec![
            ("sr-Cyrl".to_owned(), "жѝвот".to_owned(), None, None),
            (
                "sr-Latn".to_owned(),
                "žìvot".to_owned(),
                Some("sr-cyrl-latn/1".to_owned()),
                Some("жѝвот".to_owned())
            ),
        ]
    );

    // Two lines of one meaning list `вода` and `voda`: in either order the meaning
    // has a Latin form, so `voda` is stored as listed and nothing is derived.
    let cyrillic = r#"{"word":"water","lang_code":"en","pos":"noun","senses":[{"glosses":["Liquid."]}],"translations":[{"code":"sh","word":"вода","tags":["Cyrillic"]}]}"#;
    let latin = r#"{"word":"water","lang_code":"en","pos":"noun","senses":[{"glosses":["Liquid."]}],"translations":[{"code":"sh","word":"voda","tags":["Latin"]}]}"#;
    for (version, lines) in [
        ("water-1", [cyrillic, latin]),
        ("water-2", [latin, cyrillic]),
    ] {
        let (snapshot, digest) = gzip_lines(&lines)?;
        let report = runtime
            .import_wiktextract(snapshot.as_slice(), label(version), digest, std::io::sink())
            .await
            .with_context(|| format!("import {version}"))?;
        assert_eq!(
            report.derived,
            [
                ("sr_derived_latin", 0),
                ("spelling_alt_of", 0),
                ("spelling_gloss", 0)
            ],
            "{version}"
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT t.lang, t.display_form, t.derivation, t.derived_from
               FROM knowledge.l0_translations t
               JOIN knowledge.source_versions v USING (source_version_id)
              WHERE v.version_label = $1
              ORDER BY t.lang",
        )
        .bind(version)
        .fetch_all(&owner)
        .await?;
        assert_eq!(
            rows,
            vec![
                ("sr-Cyrl".to_owned(), "вода".to_owned(), None, None),
                ("sr-Latn".to_owned(), "voda".to_owned(), None, None),
            ],
            "{version}"
        );
    }
    Ok(())
}

/// Feature 025 FR-001, FR-002: an imported clipping stores its full word in
/// `alternative_of` and no base form; a sense without a link stores neither.
#[tokio::test]
async fn knowledge_snapshot_import_stores_the_full_word_of_a_clipping() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_alternative_of")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let line = r#"{"word":"tarp","lang_code":"en","pos":"noun","senses":[{"glosses":["Clipping of tarpaulin."],"tags":["abbreviation","alt-of","clipping"],"alt_of":[{"word":"tarpaulin"}]},{"glosses":["A sheet of plastic."]}]}"#;
    let (snapshot, digest) = gzip_lines(&[line])?;
    runtime
        .import_wiktextract(snapshot.as_slice(), label("tarp"), digest, std::io::sink())
        .await
        .context("import clipping snapshot")?;

    type Row = (String, String, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT sense_key, gloss, base_form, alternative_of
           FROM knowledge.l0_entry_senses ORDER BY sense_key",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        rows,
        vec![
            (
                "1:s0".to_owned(),
                "Clipping of tarpaulin.".to_owned(),
                None,
                Some("tarpaulin".to_owned())
            ),
            (
                "1:s1".to_owned(),
                "A sheet of plastic.".to_owned(),
                None,
                None
            ),
        ]
    );
    Ok(())
}

/// One English line of `word` with one sense and an optional `alt_of` word.
fn entry(word: &str, pos: &str, gloss: &str, alt_of: Option<&str>) -> String {
    let alt_of = alt_of.map_or_else(String::new, |target| {
        format!(r#","alt_of":[{{"word":"{target}"}}]"#)
    });
    format!(
        r#"{{"word":"{word}","lang_code":"en","pos":"{pos}","senses":[{{"glosses":["{gloss}"]{alt_of}}}]}}"#
    )
}

/// Feature 027 FR-003, FR-004, FR-005: a spelling candidate is stored with its link
/// and rule when its target is an English word of the file in the same category,
/// whether the target line comes before or after it or is itself held, and without
/// the link otherwise. The report counts each held candidate once.
#[tokio::test]
async fn knowledge_snapshot_import_links_spelling_targets_of_the_whole_file() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_spelling")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let lines = [
        // The target `color` comes before its word `colour`.
        entry("color", "noun", "A spectral composition.", None),
        entry(
            "colour",
            "noun",
            "British standard spelling of color.",
            None,
        ),
        // The target `honor` comes after its word `honour`.
        entry(
            "honour",
            "noun",
            "British standard spelling of honor.",
            Some("honor"),
        ),
        entry("honor", "noun", "Recognition of importance.", None),
        // No line of `neighbor`.
        entry(
            "neighbour",
            "noun",
            "British standard spelling of neighbor.",
            None,
        ),
        // `flavor` is a noun only.
        entry(
            "flavour",
            "verb",
            "British standard spelling of flavor.",
            None,
        ),
        entry("flavor", "noun", "The quality produced by taste.", None),
        // Both are held: each target is a held row.
        entry("grey", "adj", "British standard spelling of gray.", None),
        entry("gray", "adj", "US standard spelling of grey.", Some("grey")),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (snapshot, digest) = gzip_lines(&lines)?;
    let report = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("spelling"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import spelling snapshot")?;

    type Row = (String, String, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT sense_key, display_form, alternative_of, alternative_rule
           FROM knowledge.l0_entry_senses ORDER BY sense_key",
    )
    .fetch_all(&owner)
    .await?;
    let row = |key: &str, word: &str, link: Option<(&str, &str)>| -> Row {
        (
            key.to_owned(),
            word.to_owned(),
            link.map(|(target, _)| target.to_owned()),
            link.map(|(_, rule)| rule.to_owned()),
        )
    };
    assert_eq!(
        rows,
        vec![
            row("1:s0", "color", None),
            row("2:s0", "colour", Some(("color", "spelling-gloss/1"))),
            row("3:s0", "honour", Some(("honor", "spelling-alt-of/1"))),
            row("4:s0", "honor", None),
            row("5:s0", "neighbour", None),
            row("6:s0", "flavour", None),
            row("7:s0", "flavor", None),
            row("8:s0", "grey", Some(("gray", "spelling-gloss/1"))),
            row("9:s0", "gray", Some(("grey", "spelling-alt-of/1"))),
        ]
    );
    for expected in [
        ("spelling_malformed_link", 0),
        ("spelling_same_word", 0),
        ("spelling_missing_target", 1),
        ("spelling_other_category", 1),
    ] {
        assert!(
            report.dropped.contains(&expected),
            "{expected:?} in {:?}",
            report.dropped
        );
    }
    assert_eq!(
        report.derived,
        [
            ("sr_derived_latin", 0),
            ("spelling_alt_of", 2),
            ("spelling_gloss", 2)
        ]
    );
    assert_eq!(report.languages["en"].entry_senses, 9);
    Ok(())
}

/// One English line of `word` whose first sense is a 025 link to `full_word` and
/// whose optional second sense has the definition `gloss`.
fn linked_entry(word: &str, pos: &str, full_word: &str, gloss: Option<&str>) -> String {
    let second = gloss.map_or_else(String::new, |gloss| {
        format!(r#",{{"glosses":["{gloss}"]}}"#)
    });
    format!(
        r#"{{"word":"{word}","lang_code":"en","pos":"{pos}","senses":[{{"glosses":["Alternative form of {full_word}."],"tags":["alternative"],"alt_of":[{{"word":"{full_word}"}}]}}{second}]}}"#
    )
}

/// One English line of `word` with one sense and one Russian translation.
fn translated_entry(word: &str, pos: &str, gloss: &str, translation: &str) -> String {
    format!(
        r#"{{"word":"{word}","lang_code":"en","pos":"{pos}","senses":[{{"glosses":["{gloss}"]}}],"translations":[{{"code":"ru","word":"{translation}"}}]}}"#
    )
}

/// Feature 027 FR-009: a held row keeps no link when its headword has a 025 link to
/// a word with another match key that has a translation, also when that 025 link
/// stands on a later line. An untranslated 025 target and one that differs from the
/// candidate target in letter case only do not stop the link. Every 025 link stays.
#[tokio::test]
async fn knowledge_snapshot_import_keeps_translated_025_targets_first() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_existing_link")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);

    let lines = [
        // A translated 025 target with another match key.
        translated_entry("lightsaber", "noun", "A fictional sword.", "световой меч"),
        linked_entry(
            "saber",
            "noun",
            "lightsaber",
            Some("US standard spelling of sabre."),
        ),
        entry("sabre", "noun", "A sword with a curved blade.", None),
        // An untranslated 025 target.
        linked_entry(
            "grey",
            "adj",
            "Grey County",
            Some("British standard spelling of gray."),
        ),
        entry("gray", "adj", "Of the colour of ash.", None),
        entry("Grey County", "noun", "A county in Ontario.", None),
        // A translated 025 target, the candidate target in another letter case.
        linked_entry(
            "colour",
            "noun",
            "Color",
            Some("British standard spelling of color."),
        ),
        translated_entry("color", "noun", "A spectral composition.", "цвет"),
        // The 025 link of `dike` stands on a later line than the new one.
        entry("dike", "noun", "US standard spelling of dyke.", None),
        entry("dyke", "noun", "An embankment.", None),
        linked_entry("dike", "verb", "deck", None),
        translated_entry("deck", "verb", "To knock down.", "сбить с ног"),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (snapshot, digest) = gzip_lines(&lines)?;
    let report = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("existing-link"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import snapshot with 025 links")?;

    type Row = (String, String, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT sense_key, display_form, alternative_of, alternative_rule
           FROM knowledge.l0_entry_senses
          ORDER BY pg_catalog.split_part(sense_key, ':', 1)::int, sense_key",
    )
    .fetch_all(&owner)
    .await?;
    let row = |key: &str, word: &str, link: Option<(&str, &str)>| -> Row {
        (
            key.to_owned(),
            word.to_owned(),
            link.map(|(target, _)| target.to_owned()),
            link.map(|(_, rule)| rule.to_owned()),
        )
    };
    assert_eq!(
        rows,
        vec![
            row("1:s0", "lightsaber", None),
            row("2:s0", "saber", Some(("lightsaber", "alt-of/1"))),
            row("2:s1", "saber", None),
            row("3:s0", "sabre", None),
            row("4:s0", "grey", Some(("Grey County", "alt-of/1"))),
            row("4:s1", "grey", Some(("gray", "spelling-gloss/1"))),
            row("5:s0", "gray", None),
            row("6:s0", "Grey County", None),
            row("7:s0", "colour", Some(("Color", "alt-of/1"))),
            row("7:s1", "colour", Some(("color", "spelling-gloss/1"))),
            row("8:s0", "color", None),
            row("9:s0", "dike", None),
            row("10:s0", "dyke", None),
            row("11:s0", "dike", Some(("deck", "alt-of/1"))),
            row("12:s0", "deck", None),
        ]
    );
    for expected in [
        ("spelling_missing_target", 0),
        ("spelling_other_category", 0),
        ("spelling_existing_link", 2),
    ] {
        assert!(
            report.dropped.contains(&expected),
            "{expected:?} in {:?}",
            report.dropped
        );
    }
    assert!(
        report.derived.contains(&("spelling_gloss", 2)),
        "{:?}",
        report.derived
    );
    Ok(())
}

/// Feature 027 FM-001: when the target check fails in the database, the import stops
/// and leaves no version and no row.
#[tokio::test]
async fn knowledge_snapshot_import_failed_target_check_leaves_no_version() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_spelling_fails")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    // The import role may still insert senses and read back their language, but no
    // longer the match keys that the target check reads.
    sqlx::query("REVOKE SELECT ON knowledge.l0_entry_senses FROM lewo_knowledge_import")
        .execute(&owner)
        .await?;
    sqlx::query("GRANT SELECT (lang) ON knowledge.l0_entry_senses TO lewo_knowledge_import")
        .execute(&owner)
        .await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?);
    let before = dump(&owner).await?;

    let color = entry("color", "noun", "A spectral composition.", None);
    let colour = entry(
        "colour",
        "noun",
        "British standard spelling of color.",
        None,
    );
    let (snapshot, digest) = gzip_lines(&[&color, &colour])?;
    let mut audit = Vec::new();
    let failed = runtime
        .import_wiktextract(snapshot.as_slice(), label("spelling"), digest, &mut audit)
        .await;
    assert!(
        matches!(
            failed,
            Err(ImportError::Store(ImportStoreError::Unavailable))
        ),
        "a failed target check must abort: {failed:?}"
    );
    assert!(audit.is_empty(), "an aborted import writes no audit record");
    assert_eq!(dump(&owner).await?, before, "failed check changed state");

    // Without a candidate the same role still imports: only the check failed.
    let (snapshot, digest) = gzip_lines(&[&color])?;
    runtime
        .import_wiktextract(snapshot.as_slice(), label("plain"), digest, std::io::sink())
        .await
        .context("import without candidate")?;
    Ok(())
}

/// Feature 027 FR-010, FM-004: with a held-row limit of two, an import that holds two
/// candidates is committed, and one more held row stops the import with an error that
/// names the limit and leaves no version and no row.
#[tokio::test]
async fn knowledge_snapshot_import_stops_above_the_held_row_limit() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_snapshot_import_held_limit")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let runtime = SnapshotImportRuntime::new(import_pool(&db).await?).with_held_limit(2);

    let lines = [
        entry("color", "noun", "A spectral composition.", None),
        entry(
            "colour",
            "noun",
            "British standard spelling of color.",
            None,
        ),
        entry(
            "honour",
            "noun",
            "British standard spelling of honor.",
            Some("honor"),
        ),
        entry(
            "neighbour",
            "noun",
            "British standard spelling of neighbor.",
            None,
        ),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    // Two held rows: at the limit, the import is committed.
    let (snapshot, digest) = gzip_lines(&lines[..3])?;
    let report = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("at-limit"),
            digest,
            std::io::sink(),
        )
        .await
        .context("import at the held-row limit")?;
    assert_eq!(report.languages["en"].entry_senses, 3);
    let before = dump(&owner).await?;

    // Three held rows: the import stops, names the limit and leaves nothing behind.
    let (snapshot, digest) = gzip_lines(&lines)?;
    let mut audit = Vec::new();
    let failed = runtime
        .import_wiktextract(
            snapshot.as_slice(),
            label("above-limit"),
            digest,
            &mut audit,
        )
        .await;
    assert!(
        matches!(failed, Err(ImportError::TooManyHeldRows { limit: 2 })),
        "one more held row must abort: {failed:?}"
    );
    let message = failed.expect_err("aborted").to_string();
    assert!(message.contains('2'), "error names the limit: {message}");
    assert!(audit.is_empty(), "an aborted import writes no audit record");
    assert_eq!(dump(&owner).await?, before, "aborted import changed state");
    Ok(())
}

/// A gzip snapshot of JSON lines and the SHA-256 of its compressed bytes.
fn gzip_lines(lines: &[&str]) -> Result<(Vec<u8>, SnapshotDigest)> {
    use std::io::Write as _;

    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for line in lines {
        encoder.write_all(line.as_bytes())?;
        encoder.write_all(b"\n")?;
    }
    let snapshot = encoder.finish()?;
    let digest =
        SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot))).expect("digest");
    Ok((snapshot, digest))
}
