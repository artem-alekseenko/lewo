//! Frequency source import of feature 020 (T021, FR-010, data-model.md
//! "Retention", FM-001).
//!
//! Files are built in the test and loaded under the `lewo_knowledge_import` role.
//! A file with the stored digest changes nothing, a file unlike `--sha256` keeps
//! the old rows, and a new file replaces its source and deletes every build.

use std::io::{Cursor, Write as _};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use flate2::Compression;
use flate2::write::GzEncoder;
use knowledge::application::import_frequency::{
    FrequencyImport, FrequencyImportError, FrequencyOutcome, FrequencySource, StoredSource,
    import_frequency,
};
use knowledge::application::import_snapshot::{SnapshotDigest, VersionLabel};
use knowledge::infrastructure::frequency_files::{WordfreqReader, WordnetRecords, read_wordnet};
use knowledge::infrastructure::frequency_store::PgFrequencyStore;
use knowledge::infrastructure::import_audit::JsonLinesImportAudit;
use sha2::{Digest as _, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

/// Text dump of the source and build tables, rows in a fixed order.
const DUMP_SQL: &[&str] = &[
    "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM knowledge.frequency_sources t",
    "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM knowledge.form_frequencies t",
    "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM knowledge.sense_counts t",
    "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM knowledge.frequency_builds t",
    "SELECT COALESCE(string_agg(t::text, E'\\n' ORDER BY t::text), '') FROM knowledge.queue_units t",
];

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).expect("write gzip");
    encoder.finish().expect("finish gzip")
}

fn digest_of(bytes: &[u8]) -> SnapshotDigest {
    SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(bytes))).expect("digest")
}

/// A gzip `cB` file: list `i` holds the forms of `-i` centibels (Zipf 9 - i/100).
fn wordfreq_file(lists: &[&[&str]]) -> Vec<u8> {
    let mut out = vec![0x90 | u8::try_from(lists.len() + 1).expect("lists")];
    out.push(0x82);
    for text in ["format", "cB", "version"] {
        out.push(0xa0 | u8::try_from(text.len()).expect("short"));
        out.extend_from_slice(text.as_bytes());
    }
    out.push(0x01);
    for list in lists {
        out.push(0x90 | u8::try_from(list.len()).expect("short list"));
        for form in *list {
            out.push(0xa0 | u8::try_from(form.len()).expect("short form"));
            out.extend_from_slice(form.as_bytes());
        }
    }
    gzip(&out)
}

const TAR_BLOCK: usize = 512;

/// A gzip ustar archive of regular files.
fn tar_gz(members: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, body) in members {
        let mut header = [0_u8; TAR_BLOCK];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", body.len()).as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[148..156].fill(b' ');
        let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(body.as_bytes());
        out.resize(out.len().next_multiple_of(TAR_BLOCK), 0);
    }
    out.resize(out.len() + 2 * TAR_BLOCK, 0);
    gzip(&out)
}

fn wordnet_file() -> Vec<u8> {
    tar_gz(&[
        (
            "dict/index.sense",
            "dog%1:05:00:: 02084071 1 42\ndog%2:38:00:: 02005948 1 0\n",
        ),
        (
            "dict/data.noun",
            "02084071 05 n 01 dog 0 000 | a domesticated canid  \n",
        ),
        (
            "dict/data.verb",
            "02005948 38 v 01 dog 0 000 01 + 08 00 | go after with the intent to catch  \n",
        ),
        ("dict/data.adj", ""),
        ("dict/data.adv", ""),
    ])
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

async fn dump(owner: &PgPool) -> Result<Vec<String>> {
    let mut tables = Vec::with_capacity(DUMP_SQL.len());
    for sql in DUMP_SQL {
        tables.push(sqlx::query_scalar(*sql).fetch_one(owner).await?);
    }
    Ok(tables)
}

/// Imports a Wordfreq file pinned to `expected` and returns the report and audit text.
async fn import_wordfreq(
    store: &PgFrequencyStore,
    file: &[u8],
    version: &str,
    expected: SnapshotDigest,
) -> (Result<FrequencyImport, FrequencyImportError>, String) {
    let audit = JsonLinesImportAudit::new(Vec::new());
    let reader = WordfreqReader::new(Cursor::new(file)).expect("wordfreq header");
    let result = import_frequency(
        store,
        &audit,
        reader,
        FrequencySource::WordfreqEn,
        label(version),
        expected,
    )
    .await;
    let text = String::from_utf8(audit.into_inner()).expect("utf-8 audit");
    (result, text)
}

/// A dictionary version with one build and one queue unit, written by the owner.
async fn seed_build(owner: &PgPool) -> Result<()> {
    sqlx::query(
        "INSERT INTO knowledge.source_versions (source_version_id, source_id,
             declaration_version, version_label, file_digest, status, imported_at)
         VALUES ('0190f5d2-0000-7000-8000-00000000f001', 'wiktionary-en-wiktextract', 1,
                 'fixture', pg_catalog.decode(repeat('ab', 32), 'hex'), 'imported', now())",
    )
    .execute(owner)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.frequency_builds (source_version_id, wordfreq_digest,
             wordnet_digest, normalization_rule, queue_rule, link_rule, built_at)
         SELECT '0190f5d2-0000-7000-8000-00000000f001', w.file_digest, n.file_digest,
                'lexeme-normalization/2', 'frequency-queue/1', 'wordnet-link/1', now()
         FROM knowledge.frequency_sources w, knowledge.frequency_sources n
         WHERE w.source_id = 'wordfreq-en' AND n.source_id = 'wordnet-3'",
    )
    .execute(owner)
    .await?;
    sqlx::query(
        "INSERT INTO knowledge.queue_units (source_version_id, lookup_key, display_form,
             form_zipf, lemma_zipf, position)
         VALUES ('0190f5d2-0000-7000-8000-00000000f001', 'the', 'the', 7.50, 7.50, 1)",
    )
    .execute(owner)
    .await?;
    Ok(())
}

#[tokio::test]
async fn knowledge_frequency_import_keeps_or_replaces_a_source_by_its_digest() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_frequency_import")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let store = PgFrequencyStore::new(import_pool(&db).await?);

    // First Wordfreq file: `The` and `the` share one key and keep the higher value.
    let first = wordfreq_file(&[&["the"], &[], &["The", "of"]]);
    let (result, audit) = import_wordfreq(&store, &first, "3.1.1", digest_of(&first)).await;
    let report = result.context("import first wordfreq file")?;
    assert_eq!(
        report.outcome,
        FrequencyOutcome::Loaded(StoredSource {
            rows: 2,
            builds_deleted: 0
        })
    );
    assert_eq!((report.records, report.skipped), (3, 0));
    let line: serde_json::Value = serde_json::from_str(audit.trim())?;
    assert_eq!(audit.lines().count(), 1);
    assert_eq!(line["audit"], "knowledge_frequency_import");
    assert_eq!(line["source_id"], "wordfreq-en");
    assert_eq!(line["outcome"], "loaded");
    assert_eq!(line["rows"], 2);
    assert!(line["duration_ms"].is_u64());
    let forms: Vec<(String, String)> = sqlx::query_as(
        "SELECT lookup_key, zipf::text FROM knowledge.form_frequencies
         WHERE source_id = 'wordfreq-en' ORDER BY lookup_key",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        forms,
        [
            ("of".to_owned(), "8.98".to_owned()),
            ("the".to_owned(), "9.00".to_owned())
        ]
    );

    // WordNet senses with their counts; a sense without a count is unknown.
    let wordnet = wordnet_file();
    let senses = read_wordnet(Cursor::new(wordnet.as_slice())).context("read wordnet")?;
    let audit = JsonLinesImportAudit::new(Vec::new());
    let report = import_frequency(
        &store,
        &audit,
        WordnetRecords::from(senses),
        FrequencySource::Wordnet3,
        label("3.0"),
        digest_of(&wordnet),
    )
    .await
    .context("import wordnet")?;
    assert!(matches!(
        report.outcome,
        FrequencyOutcome::Loaded(StoredSource { rows: 2, .. })
    ));
    let counts: Vec<(String, String, String, Option<i32>)> = sqlx::query_as(
        "SELECT sense_key, lookup_key, pos, tag_count FROM knowledge.sense_counts
         ORDER BY sense_key",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        counts,
        [
            (
                "dog%1:05:00::".to_owned(),
                "dog".to_owned(),
                "n".to_owned(),
                Some(42)
            ),
            (
                "dog%2:38:00::".to_owned(),
                "dog".to_owned(),
                "v".to_owned(),
                None
            ),
        ]
    );

    seed_build(&owner).await?;
    let before = dump(&owner).await?;

    // The stored digest changes nothing, even under another label.
    let (result, audit) = import_wordfreq(&store, &first, "again", digest_of(&first)).await;
    assert_eq!(
        result.context("import stored file")?.outcome,
        FrequencyOutcome::Unchanged
    );
    assert!(audit.contains("\"outcome\":\"unchanged\""));
    assert_eq!(dump(&owner).await?, before, "stored digest changed rows");

    // A file unlike `--sha256` is refused after its rows were written; the old rows
    // stay. The pinned digest is neither the stored one nor the file's.
    let second = wordfreq_file(&[&["and"], &["the"]]);
    let pinned = digest_of(b"another file");
    let (result, audit) = import_wordfreq(&store, &second, "3.1.2", pinned).await;
    assert!(
        matches!(result, Err(FrequencyImportError::DigestMismatch { .. })),
        "{result:?}"
    );
    assert!(audit.is_empty());
    assert_eq!(dump(&owner).await?, before, "refused file changed rows");

    // A new file replaces its source and deletes every build; WordNet stays.
    let (result, _) = import_wordfreq(&store, &second, "3.1.2", digest_of(&second)).await;
    assert_eq!(
        result.context("import second wordfreq file")?.outcome,
        FrequencyOutcome::Loaded(StoredSource {
            rows: 2,
            builds_deleted: 1
        })
    );
    let forms: Vec<(String, String)> = sqlx::query_as(
        "SELECT lookup_key, zipf::text FROM knowledge.form_frequencies ORDER BY lookup_key",
    )
    .fetch_all(&owner)
    .await?;
    assert_eq!(
        forms,
        [
            ("and".to_owned(), "9.00".to_owned()),
            ("the".to_owned(), "8.99".to_owned())
        ]
    );
    let (label_now, digest_now): (String, Vec<u8>) = sqlx::query_as(
        "SELECT version_label, file_digest FROM knowledge.frequency_sources
         WHERE source_id = 'wordfreq-en'",
    )
    .fetch_one(&owner)
    .await?;
    assert_eq!(label_now, "3.1.2");
    assert_eq!(digest_now, digest_of(&second).as_bytes());
    let after = dump(&owner).await?;
    assert_eq!(after[2], before[2], "wordnet rows changed");
    assert_eq!((after[3].as_str(), after[4].as_str()), ("", ""));
    Ok(())
}
