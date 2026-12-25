//! Feature 021 activation statistics (T002, AC-US1-001, FR-005, research R1).
//!
//! Activation analyses `knowledge.l0_entry_senses` and `knowledge.l0_translations`
//! after it has found the version and before revalidation, so revalidation does not
//! plan on statistics that predate the import. Import and activation run as
//! `lewo_knowledge_import`. Only a manual `ANALYZE` sets `last_analyze`; autovacuum
//! sets `last_autoanalyze`.
//!
//! Feature 029: an import that holds rows with a spelling candidate analyses the same
//! tables before it checks their targets.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use knowledge::application::activate_version::{ActivationError, ActivationStoreError};
use knowledge::application::import_snapshot::{
    ImportError, ImportStoreError, SnapshotDigest, VersionLabel,
};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sha2::{Digest as _, Sha256};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};

const VERSION: &str = "fixture-v1";
const L0_TABLES: &[&str] = &["l0_entry_senses", "l0_translations"];

fn label(value: &str) -> VersionLabel {
    VersionLabel::parse(value).expect("valid label")
}

fn fixture(name: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/wiktextract");
    fs::read(path.join(name)).with_context(|| format!("read fixture {name}"))
}

/// Operator runtime on a one-connection pool of the import role.
async fn import_runtime(db: &IsolatedDatabase) -> Result<SnapshotImportRuntime> {
    let pool = PgPoolOptions::new()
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
        .context("connect import pool")?;
    Ok(SnapshotImportRuntime::new(pool))
}

/// Microseconds since the epoch of the last manual ANALYZE of `table`, if any.
async fn last_analyze(owner: &PgPool, table: &str) -> Result<Option<i64>> {
    // A new transaction sees the current cumulative statistics.
    let value = sqlx::query_scalar(
        "SELECT (extract(epoch FROM last_analyze) * 1000000)::bigint
         FROM pg_catalog.pg_stat_user_tables
         WHERE schemaname = 'knowledge' AND relname = $1",
    )
    .bind(table)
    .fetch_one(owner)
    .await
    .with_context(|| format!("statistics of {table}"))?;
    Ok(value)
}

#[tokio::test]
async fn knowledge_activation_statistics_activation_analyses_both_l0_tables() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_activation_statistics")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;

    let digest = String::from_utf8(fixture("v1.sha256")?)?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow!("{e}"))?;
    let snapshot = fixture("v1.jsonl.gz")?;
    import_runtime(&db)
        .await?
        .import_wiktextract(snapshot.as_slice(), label(VERSION), digest, std::io::sink())
        .await
        .context("import v1")?;
    let imported_at: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM imported_at) * 1000000)::bigint
         FROM knowledge.source_versions WHERE version_label = $1",
    )
    .bind(VERSION)
    .fetch_one(&owner)
    .await?;

    // An unknown label is refused before anything is analysed.
    let unknown = import_runtime(&db)
        .await?
        .activate_wiktextract(&label("fixture-unknown"), std::io::sink())
        .await;
    assert!(
        matches!(
            unknown,
            Err(ActivationError::Store(ActivationStoreError::UnknownVersion))
        ),
        "unknown label: {unknown:?}"
    );
    for table in L0_TABLES {
        assert_eq!(
            last_analyze(&owner, table).await?,
            None,
            "an unknown label must not analyse {table}"
        );
    }

    import_runtime(&db)
        .await?
        .activate_wiktextract(&label(VERSION), std::io::sink())
        .await
        .map_err(|e| anyhow!("activate v1: {e}"))?;
    for table in L0_TABLES {
        let analysed = last_analyze(&owner, table)
            .await?
            .with_context(|| format!("activation must analyse {table}"))?;
        assert!(
            analysed > imported_at,
            "{table} analysed at {analysed}, not after the import at {imported_at}"
        );
    }

    owner.close().await;
    db.cleanup().await
}

/// 022 AC-US2-001, FR-003: without `MAINTAIN` on an L0 table the activation stops
/// with a named error before it analyses anything, and the version stays imported.
#[tokio::test]
async fn knowledge_activation_statistics_activation_refuses_missing_maintain() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_activation_statistics_maintain")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;

    let digest = String::from_utf8(fixture("v1.sha256")?)?;
    let digest = SnapshotDigest::parse_hex(digest.trim()).map_err(|e| anyhow!("{e}"))?;
    let snapshot = fixture("v1.jsonl.gz")?;
    import_runtime(&db)
        .await?
        .import_wiktextract(snapshot.as_slice(), label(VERSION), digest, std::io::sink())
        .await
        .context("import v1")?;
    sqlx::query("REVOKE MAINTAIN ON knowledge.l0_translations FROM lewo_knowledge_import")
        .execute(&owner)
        .await
        .context("revoke MAINTAIN")?;

    let refused = import_runtime(&db)
        .await?
        .activate_wiktextract(&label(VERSION), std::io::sink())
        .await;
    assert!(
        matches!(
            refused,
            Err(ActivationError::Store(
                ActivationStoreError::MissingMaintain
            ))
        ),
        "activation without MAINTAIN: {refused:?}"
    );
    let status: String =
        sqlx::query_scalar("SELECT status FROM knowledge.source_versions WHERE version_label = $1")
            .bind(VERSION)
            .fetch_one(&owner)
            .await?;
    assert_eq!(status, "imported", "the version must stay imported");
    for table in L0_TABLES {
        assert_eq!(
            last_analyze(&owner, table).await?,
            None,
            "a refused activation must not analyse {table}"
        );
    }

    owner.close().await;
    db.cleanup().await
}

/// 029 AC-001, AC-002: an import with spelling candidates analyses both L0 tables; without
/// `MAINTAIN` it stops with a named error and leaves no version.
#[tokio::test]
async fn knowledge_activation_statistics_import_with_spelling_links_analyses() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("knowledge_import_statistics")
        .await?;
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    let owner = db.connect_pool().await?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&fixture("spelling_pairs.jsonl")?)?;
    let snapshot = encoder.finish()?;
    let digest = SnapshotDigest::parse_hex(&hex::encode(Sha256::digest(&snapshot)))
        .map_err(|e| anyhow!("{e}"))?;

    sqlx::query("REVOKE MAINTAIN ON knowledge.l0_translations FROM lewo_knowledge_import")
        .execute(&owner)
        .await
        .context("revoke MAINTAIN")?;
    let refused = import_runtime(&db)
        .await?
        .import_wiktextract(snapshot.as_slice(), label(VERSION), digest, std::io::sink())
        .await;
    assert!(
        matches!(
            refused,
            Err(ImportError::Store(ImportStoreError::MissingMaintain))
        ),
        "import without MAINTAIN: {refused:?}"
    );
    let versions: i64 = sqlx::query_scalar("SELECT count(*) FROM knowledge.source_versions")
        .fetch_one(&owner)
        .await?;
    assert_eq!(versions, 0, "a refused import must leave no version");

    sqlx::query("GRANT MAINTAIN ON knowledge.l0_translations TO lewo_knowledge_import")
        .execute(&owner)
        .await
        .context("grant MAINTAIN")?;
    import_runtime(&db)
        .await?
        .import_wiktextract(snapshot.as_slice(), label(VERSION), digest, std::io::sink())
        .await
        .context("import the spelling pairs")?;
    for table in L0_TABLES {
        last_analyze(&owner, table)
            .await?
            .with_context(|| format!("the import must analyse {table}"))?;
    }

    owner.close().await;
    db.cleanup().await
}
