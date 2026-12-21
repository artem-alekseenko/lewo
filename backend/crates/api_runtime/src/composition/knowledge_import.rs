//! One-shot knowledge snapshot import composition (feature ADR 0001).
//!
//! This boundary loads only the dedicated knowledge-import credential, establishes one
//! PostgreSQL connection with a fixed search path, and delegates the import or the version
//! activation to the public interface owned by `knowledge`. It does not load ordinary
//! runtime settings, migration-owner credentials, Firebase configuration, static assets,
//! workers, or HTTP composition.

use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::Duration;

use knowledge::application::activate_version::{Activation, ActivationError};
use knowledge::application::import_snapshot::{
    ImportError, ImportReport, SnapshotDigest, VersionLabel,
};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sqlx::ConnectOptions;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use url::Url;

/// Environment variable containing the dedicated knowledge-import URL.
pub const KNOWLEDGE_IMPORT_DATABASE_URL_ENV: &str = "LEWO_DATABASE_KNOWLEDGE_IMPORT_URL";

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IMPORT_URL_BYTES: usize = 4 * 1024;
const SET_SEARCH_PATH: &str = "SET search_path TO knowledge, pg_catalog";

/// Opaque knowledge-import connection credential. The raw URL is never exposed.
#[derive(Clone)]
pub struct KnowledgeImportConnection {
    url: String,
}

impl KnowledgeImportConnection {
    /// Construct an injected, validated import credential.
    pub fn new(url: impl Into<String>) -> Result<Self, KnowledgeImportRuntimeError> {
        let url = url.into();
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(KnowledgeImportRuntimeError::MissingImportUrl);
        }
        if trimmed.len() > MAX_IMPORT_URL_BYTES || !is_valid_import_url(trimmed) {
            return Err(KnowledgeImportRuntimeError::InvalidImportUrl);
        }
        Ok(Self {
            url: trimmed.to_owned(),
        })
    }

    /// Load and validate the dedicated import URL from the process environment.
    pub fn from_env() -> Result<Self, KnowledgeImportRuntimeError> {
        match std::env::var(KNOWLEDGE_IMPORT_DATABASE_URL_ENV) {
            Ok(url) => Self::new(url),
            Err(_) => Err(KnowledgeImportRuntimeError::MissingImportUrl),
        }
    }
}

impl fmt::Debug for KnowledgeImportConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KnowledgeImportConnection")
            .field("url", &"REDACTED")
            .finish()
    }
}

/// Validated arguments of the `import` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotImportRequest {
    pub file: PathBuf,
    pub expected_digest: SnapshotDigest,
    pub version_label: VersionLabel,
}

impl SnapshotImportRequest {
    /// Validates the digest and label before any file or database access.
    pub fn parse(
        file: PathBuf,
        sha256: &str,
        version_label: &str,
    ) -> Result<Self, KnowledgeImportRuntimeError> {
        Ok(Self {
            file,
            expected_digest: SnapshotDigest::parse_hex(sha256)
                .map_err(KnowledgeImportRuntimeError::Import)?,
            version_label: VersionLabel::parse(version_label)
                .map_err(KnowledgeImportRuntimeError::Import)?,
        })
    }
}

/// Bounded one-shot composition failures.
#[derive(Debug)]
pub enum KnowledgeImportRuntimeError {
    MissingImportUrl,
    InvalidImportUrl,
    ImportDatabaseUnavailable,
    SnapshotFileUnreadable(std::io::Error),
    Import(ImportError),
    Activation(ActivationError),
}

impl fmt::Display for KnowledgeImportRuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingImportUrl => write!(f, "{KNOWLEDGE_IMPORT_DATABASE_URL_ENV} is not set"),
            Self::InvalidImportUrl => {
                write!(f, "{KNOWLEDGE_IMPORT_DATABASE_URL_ENV} is not a valid URL")
            }
            Self::ImportDatabaseUnavailable => write!(f, "import database unavailable"),
            Self::SnapshotFileUnreadable(error) => {
                write!(f, "snapshot file cannot be opened: {error}")
            }
            Self::Import(error) => write!(f, "{error}"),
            Self::Activation(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for KnowledgeImportRuntimeError {}

/// Opens the snapshot, connects with one import connection and runs one import.
/// The audit record is written to standard output.
pub async fn run_snapshot_import(
    connection: &KnowledgeImportConnection,
    request: SnapshotImportRequest,
) -> Result<ImportReport, KnowledgeImportRuntimeError> {
    let file =
        File::open(&request.file).map_err(KnowledgeImportRuntimeError::SnapshotFileUnreadable)?;
    let runtime = SnapshotImportRuntime::new(connect(connection).await?);
    runtime
        .import_wiktextract(
            BufReader::new(file),
            request.version_label,
            request.expected_digest,
            std::io::stdout(),
        )
        .await
        .map_err(KnowledgeImportRuntimeError::Import)
}

/// Connects with one import connection and activates the imported version `label`.
/// The audit record is written to standard output.
pub async fn run_version_activation(
    connection: &KnowledgeImportConnection,
    label: &VersionLabel,
) -> Result<Activation, KnowledgeImportRuntimeError> {
    let runtime = SnapshotImportRuntime::new(connect(connection).await?);
    runtime
        .activate_wiktextract(label, std::io::stdout())
        .await
        .map_err(KnowledgeImportRuntimeError::Activation)
}

async fn connect(
    connection: &KnowledgeImportConnection,
) -> Result<sqlx::PgPool, KnowledgeImportRuntimeError> {
    let options = connection
        .url
        .parse::<PgConnectOptions>()
        .map_err(|_| KnowledgeImportRuntimeError::InvalidImportUrl)?
        .application_name("lewo-knowledge-import")
        .disable_statement_logging();
    let connect = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(CONNECTION_TIMEOUT)
        .after_connect(|database_connection, _metadata| {
            Box::pin(async move {
                sqlx::query(SET_SEARCH_PATH)
                    .execute(&mut *database_connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options);
    tokio::time::timeout(CONNECTION_TIMEOUT, connect)
        .await
        .map_err(|_| KnowledgeImportRuntimeError::ImportDatabaseUnavailable)?
        .map_err(|_| KnowledgeImportRuntimeError::ImportDatabaseUnavailable)
}

fn is_valid_import_url(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    matches!(parsed.scheme(), "postgres" | "postgresql")
        && parsed.host_str().is_some()
        && !parsed.username().is_empty()
        && raw.parse::<PgConnectOptions>().is_ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{KnowledgeImportConnection, KnowledgeImportRuntimeError, SnapshotImportRequest};

    #[test]
    fn import_connection_debug_is_redacted() {
        let connection =
            KnowledgeImportConnection::new("postgresql://import_user:secret@db.invalid:5432/lewo")
                .expect("valid URL");
        let debug = format!("{connection:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("import_user"));
    }

    #[test]
    fn rejects_missing_or_invalid_url_and_bad_arguments() {
        assert!(matches!(
            KnowledgeImportConnection::new("  "),
            Err(KnowledgeImportRuntimeError::MissingImportUrl)
        ));
        assert!(matches!(
            KnowledgeImportConnection::new("postgresql://db.invalid/lewo"),
            Err(KnowledgeImportRuntimeError::InvalidImportUrl)
        ));
        assert!(matches!(
            SnapshotImportRequest::parse(PathBuf::from("a.gz"), "abc", "v1"),
            Err(KnowledgeImportRuntimeError::Import(_))
        ));
        assert!(matches!(
            SnapshotImportRequest::parse(PathBuf::from("a.gz"), &"0f".repeat(32), ""),
            Err(KnowledgeImportRuntimeError::Import(_))
        ));
    }
}
