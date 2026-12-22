//! One-shot knowledge snapshot import composition (feature ADR 0001).
//!
//! This boundary loads only the dedicated knowledge-import credential, establishes one
//! PostgreSQL connection with a fixed search path, and delegates the import, the version
//! activation, the frequency source import, the queue build or the queue read (feature 020
//! contracts/README.md) to the public interface owned by `knowledge`. It does not load ordinary
//! runtime settings, migration-owner credentials, Firebase configuration, static assets,
//! workers, or HTTP composition.

use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::Duration;

use knowledge::application::activate_version::{Activation, ActivationError};
use knowledge::application::build_queue::{
    QueueBuild, QueueBuildError, QueueEntry, QueueReadError,
};
use knowledge::application::import_frequency::{
    FrequencyImport, FrequencyImportError, FrequencySource,
};
use knowledge::application::import_snapshot::{
    ImportError, ImportReport, SnapshotDigest, VersionLabel,
};
use knowledge::domain::frequency::Zipf;
use knowledge::interface::frequency_import::FrequencyImportRuntime;
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use sqlx::ConnectOptions;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use url::Url;

/// Environment variable containing the dedicated knowledge-import URL.
pub const KNOWLEDGE_IMPORT_DATABASE_URL_ENV: &str = "LEWO_DATABASE_KNOWLEDGE_IMPORT_URL";

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IMPORT_URL_BYTES: usize = 4 * 1024;
const SET_SEARCH_PATH: &str = "SET search_path TO knowledge, pg_catalog";

/// Exit code of `queue` without a current build and of `rank` without a loaded source.
pub const EXIT_NOT_READY: u8 = 2;

/// Printed for a value the build does not know.
pub const UNKNOWN_VALUE: &str = "unknown";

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

/// Validated arguments of the `frequency` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrequencyImportRequest {
    pub source: FrequencySource,
    pub file: PathBuf,
    pub expected_digest: SnapshotDigest,
    pub version_label: VersionLabel,
}

impl FrequencyImportRequest {
    /// Validates source, digest and label before any file or database access.
    pub fn parse(
        source: &str,
        file: PathBuf,
        sha256: &str,
        version_label: &str,
    ) -> Result<Self, KnowledgeImportRuntimeError> {
        let snapshot = SnapshotImportRequest::parse(file, sha256, version_label)?;
        Ok(Self {
            source: FrequencySource::parse(source)
                .map_err(KnowledgeImportRuntimeError::FrequencyImport)?,
            file: snapshot.file,
            expected_digest: snapshot.expected_digest,
            version_label: snapshot.version_label,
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
    FrequencyImport(FrequencyImportError),
    QueueBuild(QueueBuildError),
    QueueRead(QueueReadError),
}

impl KnowledgeImportRuntimeError {
    /// [`EXIT_NOT_READY`] when no current build exists or a source is not loaded,
    /// otherwise 1 (contracts/README.md "Operator command").
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::QueueRead(QueueReadError::Stale(_))
            | Self::QueueBuild(QueueBuildError::SourceNotLoaded(_)) => EXIT_NOT_READY,
            _ => 1,
        }
    }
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
            Self::FrequencyImport(error) => write!(f, "{error}"),
            Self::QueueBuild(error) => write!(f, "{error}"),
            Self::QueueRead(error) => write!(f, "{error}"),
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

/// Opens the source file, connects with one import connection and loads it. The
/// audit record is written to standard output.
pub async fn run_frequency_import(
    connection: &KnowledgeImportConnection,
    request: FrequencyImportRequest,
) -> Result<FrequencyImport, KnowledgeImportRuntimeError> {
    let file =
        File::open(&request.file).map_err(KnowledgeImportRuntimeError::SnapshotFileUnreadable)?;
    let runtime = FrequencyImportRuntime::new(connect(connection).await?);
    runtime
        .import_source(
            request.source,
            BufReader::new(file),
            request.version_label,
            request.expected_digest,
            std::io::stdout(),
        )
        .await
        .map_err(KnowledgeImportRuntimeError::FrequencyImport)
}

/// Connects with one import connection and builds the queue and meaning ranks of
/// the active dictionary version.
pub async fn run_queue_build(
    connection: &KnowledgeImportConnection,
) -> Result<QueueBuild, KnowledgeImportRuntimeError> {
    let runtime = FrequencyImportRuntime::new(connect(connection).await?);
    runtime
        .build_queue()
        .await
        .map_err(KnowledgeImportRuntimeError::QueueBuild)
}

/// Connects with one import connection and reads the first `limit` units of the
/// current build, or why none is current.
pub async fn run_queue_read(
    connection: &KnowledgeImportConnection,
    limit: u32,
) -> Result<Vec<QueueEntry>, KnowledgeImportRuntimeError> {
    let runtime = FrequencyImportRuntime::new(connect(connection).await?);
    runtime
        .read_queue(limit)
        .await
        .map_err(KnowledgeImportRuntimeError::QueueRead)
}

/// One TSV line of `queue`: position, key, display form, lemma Zipf, form Zipf;
/// an absent value prints as [`UNKNOWN_VALUE`].
#[must_use]
pub fn queue_line(entry: &QueueEntry) -> String {
    let zipf =
        |value: Option<Zipf>| value.map_or_else(|| UNKNOWN_VALUE.to_owned(), |z| z.to_string());
    format!(
        "{}\t{}\t{}\t{}\t{}",
        entry.position,
        entry.key,
        entry.display_form,
        zipf(entry.lemma_zipf),
        zipf(entry.form_zipf)
    )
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

    use knowledge::application::build_queue::{QueueEntry, QueueReadError, StaleBuild};
    use knowledge::application::import_frequency::FrequencySource;
    use knowledge::domain::frequency::Zipf;

    use super::{
        FrequencyImportRequest, KnowledgeImportConnection, KnowledgeImportRuntimeError,
        SnapshotImportRequest, queue_line,
    };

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

    #[test]
    fn frequency_request_names_one_of_two_sources() {
        let digest = "0f".repeat(32);
        let request =
            FrequencyImportRequest::parse("wordnet-3", PathBuf::from("w.gz"), &digest, "3.0")
                .expect("valid request");
        assert_eq!(request.source, FrequencySource::Wordnet3);
        assert!(matches!(
            FrequencyImportRequest::parse("subtlex", PathBuf::from("w.gz"), &digest, "1"),
            Err(KnowledgeImportRuntimeError::FrequencyImport(_))
        ));
    }

    #[test]
    fn queue_line_prints_unknown_values_and_stale_reads_exit_two() {
        let entry = QueueEntry {
            position: 6,
            key: "quokka".to_owned(),
            display_form: "Quokka".to_owned(),
            lemma_zipf: None,
            form_zipf: Zipf::from_hundredths(150),
        };
        assert_eq!(queue_line(&entry), "6\tquokka\tQuokka\tunknown\t1.50");
        let stale =
            KnowledgeImportRuntimeError::QueueRead(QueueReadError::Stale(StaleBuild::NoBuild));
        assert_eq!(
            (stale.exit_code(), stale.to_string().as_str()),
            (2, "no build")
        );
        assert_eq!(
            KnowledgeImportRuntimeError::ImportDatabaseUnavailable.exit_code(),
            1
        );
    }
}
