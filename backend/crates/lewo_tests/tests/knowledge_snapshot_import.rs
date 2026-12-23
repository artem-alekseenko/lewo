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
    ImportError, SnapshotDigest, SnapshotError, VersionLabel,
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
    assert_eq!(report.derived, [("sr_derived_latin", 1)]);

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
        assert_eq!(report.derived, [("sr_derived_latin", 0)], "{version}");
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
