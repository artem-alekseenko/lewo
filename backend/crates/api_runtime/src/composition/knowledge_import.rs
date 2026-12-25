//! One-shot knowledge snapshot import composition (feature ADR 0001).
//!
//! This boundary loads only the dedicated knowledge-import credential, establishes one
//! PostgreSQL connection with a fixed search path, and delegates the import, the version
//! activation, the frequency source import, the queue build, the queue read or the coverage
//! report (feature 020 contracts/README.md) to the public interface owned by `knowledge`. It
//! does not load ordinary runtime settings, migration-owner credentials, Firebase
//! configuration, static assets, workers, or HTTP composition. The coverage report takes its
//! language catalogue from the compile-time embedded reviewed catalogue of `language_profile`.

use std::fmt;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::Duration;

use knowledge::application::activate_version::{Activation, ActivationError};
use knowledge::application::build_queue::{
    QueueBuild, QueueBuildError, QueueEntry, QueueReadError,
};
use knowledge::application::coverage::{CoverageReport, Ratio};
use knowledge::application::import_frequency::{
    FrequencyImport, FrequencyImportError, FrequencySource,
};
use knowledge::application::import_snapshot::{
    ImportError, ImportReport, SnapshotDigest, VersionLabel,
};
use knowledge::domain::frequency::Zipf;
use knowledge::domain::language::LanguageCatalogue;
use knowledge::interface::frequency_import::{CoverageReadError, FrequencyImportRuntime};
use knowledge::interface::snapshot_import::SnapshotImportRuntime;
use language_profile::domain::catalogue::ValidatedCatalogue;
use language_profile::interface::catalogue_source::{approved_source_bytes, parse_source_bytes};
use sqlx::ConnectOptions;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use url::Url;

/// Environment variable containing the dedicated knowledge-import URL.
pub const KNOWLEDGE_IMPORT_DATABASE_URL_ENV: &str = "LEWO_DATABASE_KNOWLEDGE_IMPORT_URL";

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IMPORT_URL_BYTES: usize = 4 * 1024;
const SET_SEARCH_PATH: &str = "SET search_path TO knowledge, pg_catalog";

/// Exit code of `queue` and `coverage` without a current build and of `rank` without a
/// loaded source.
pub const EXIT_NOT_READY: u8 = 2;

/// Printed for a value the build does not know.
pub const UNKNOWN_VALUE: &str = "unknown";

/// The closing sentence of every coverage report (data-model.md "Coverage report").
pub const COVERAGE_CLOSING: &str = "Completeness of the meanings the dictionary lists. \
Missing meanings and correctness are not measured.";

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
    LanguageCatalogueInvalid,
    Coverage(CoverageReadError),
}

impl KnowledgeImportRuntimeError {
    /// [`EXIT_NOT_READY`] when no current build exists or a source is not loaded,
    /// otherwise 1 (contracts/README.md "Operator command").
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::QueueRead(QueueReadError::Stale(_))
            | Self::Coverage(CoverageReadError::Read(QueueReadError::Stale(_)))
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
            Self::LanguageCatalogueInvalid => write!(f, "embedded language catalogue is invalid"),
            Self::Coverage(error) => write!(f, "{error}"),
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

/// Tags of the compile-time embedded reviewed language catalogue.
struct ReviewedCatalogue(Vec<String>);

impl LanguageCatalogue for ReviewedCatalogue {
    fn contains(&self, tag: &str) -> bool {
        self.0.iter().any(|option| option == tag)
    }
}

/// The tags of the compile-time embedded reviewed language catalogue in the order of its
/// options: the languages the dictionary source declares (030 data-model.md, Declared
/// languages).
pub fn dictionary_languages() -> Result<Vec<String>, KnowledgeImportRuntimeError> {
    let input = parse_source_bytes(approved_source_bytes())
        .map_err(|_| KnowledgeImportRuntimeError::LanguageCatalogueInvalid)?;
    let catalogue = ValidatedCatalogue::try_from_input(input)
        .map_err(|_| KnowledgeImportRuntimeError::LanguageCatalogueInvalid)?;
    Ok(catalogue
        .options()
        .iter()
        .map(|option| option.bcp47_tag().as_str().to_owned())
        .collect())
}

/// Parses the value of `coverage --top`: one or more whole numbers separated by commas.
pub fn parse_tops(value: &str) -> Result<Vec<u32>, String> {
    value
        .split(',')
        .map(|top| {
            top.parse().map_err(|_| {
                format!("--top must be whole numbers separated by commas, got `{value}`")
            })
        })
        .collect()
}

/// Connects with one import connection and counts the coverage report for the first N
/// units of the current build, for each N of `tops`, or why no build is current.
pub async fn run_coverage_read(
    connection: &KnowledgeImportConnection,
    tops: &[u32],
) -> Result<Vec<CoverageReport>, KnowledgeImportRuntimeError> {
    let languages = dictionary_languages()?;
    let catalogue = ReviewedCatalogue(languages.clone());
    let runtime = FrequencyImportRuntime::new(connect(connection).await?);
    runtime
        .coverage(tops, languages, &catalogue)
        .await
        .map_err(KnowledgeImportRuntimeError::Coverage)
}

/// The plain text of one coverage report: each metric as numerator / denominator, the
/// cells filled only by derived `sr-Latn` rows, the unverified Serbian forms (concept,
/// language and form, tab separated), and [`COVERAGE_CLOSING`] as the last line.
#[must_use]
pub fn coverage_text(report: &CoverageReport) -> String {
    let ratio = |value: Ratio| format!("{} / {}", value.numerator, value.denominator);
    let mut text = format!("coverage of the first {} units\n", report.top);
    let metrics = [
        ("words in the dictionary", report.words_in_dictionary),
        ("words with a translated meaning", report.words_translated),
        ("meanings without translation", report.meanings_untranslated),
        ("meanings with a translation", report.meanings_translated),
        ("filled cells", report.filled_cells),
        ("fully translated meanings", report.fully_translated),
    ];
    for (name, value) in metrics {
        let _ = writeln!(text, "{name}: {}", ratio(value));
    }
    for language in &report.per_language {
        let _ = writeln!(
            text,
            "{}: meanings {}, words {}",
            language.language.as_str(),
            ratio(language.meanings),
            ratio(language.units)
        );
    }
    let _ = writeln!(
        text,
        "meanings with a rank: {}",
        ratio(report.ranked_meanings)
    );
    let _ = writeln!(
        text,
        "cells filled only by derived sr-Latn rows: {}",
        report.derived_latin_cells
    );
    let _ = writeln!(
        text,
        "not verified Serbian forms: {}",
        report.unverified_serbian.len()
    );
    for form in &report.unverified_serbian {
        let _ = writeln!(
            text,
            "  {}\t{}\t{}",
            form.concept_key, form.language, form.display_form
        );
    }
    text.push_str(COVERAGE_CLOSING);
    text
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
    use knowledge::application::coverage::{
        CoverageReport, LanguageCoverage, Ratio, UnverifiedForm,
    };
    use knowledge::application::import_frequency::FrequencySource;
    use knowledge::domain::frequency::Zipf;
    use knowledge::domain::language::LanguageTag;
    use knowledge::interface::frequency_import::CoverageReadError;

    use super::{
        COVERAGE_CLOSING, FrequencyImportRequest, KnowledgeImportConnection,
        KnowledgeImportRuntimeError, ReviewedCatalogue, SnapshotImportRequest, coverage_text,
        dictionary_languages, parse_tops, queue_line,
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

    #[test]
    fn dictionary_languages_are_the_embedded_catalogue_tags_in_option_order() {
        let languages = dictionary_languages().expect("embedded catalogue");
        for tag in ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"] {
            assert!(languages.iter().any(|option| option == tag), "{tag}");
        }
        let sr = languages.iter().position(|tag| tag == "sr");
        let sr_cyrl = languages.iter().position(|tag| tag == "sr-Cyrl");
        let sr_latn = languages.iter().position(|tag| tag == "sr-Latn");
        assert!(sr < sr_cyrl && sr_cyrl < sr_latn, "{languages:?}");
    }

    #[test]
    fn coverage_text_lists_ratios_derived_cells_unverified_forms_and_closing() {
        let catalogue = ReviewedCatalogue(dictionary_languages().expect("embedded catalogue"));
        let ratio = |numerator, denominator| Ratio {
            numerator,
            denominator,
        };
        let report = CoverageReport {
            top: 5,
            words_in_dictionary: ratio(4, 5),
            words_translated: ratio(3, 4),
            meanings_untranslated: ratio(1, 6),
            meanings_translated: ratio(5, 6),
            filled_cells: ratio(7, 12),
            fully_translated: ratio(2, 6),
            per_language: vec![LanguageCoverage {
                language: LanguageTag::parse("sr-Latn", &catalogue).expect("catalogue option"),
                meanings: ratio(5, 6),
                units: ratio(3, 4),
            }],
            ranked_meanings: ratio(2, 6),
            derived_latin_cells: 1,
            unverified_serbian: vec![UnverifiedForm {
                concept_key: "c-field".to_owned(),
                language: "sr-Latn".to_owned(),
                display_form: "polje".to_owned(),
            }],
        };
        assert_eq!(
            coverage_text(&report),
            format!(
                "coverage of the first 5 units\nwords in the dictionary: 4 / 5\n\
                 words with a translated meaning: 3 / 4\nmeanings without translation: 1 / 6\n\
                 meanings with a translation: 5 / 6\nfilled cells: 7 / 12\n\
                 fully translated meanings: 2 / 6\nsr-Latn: meanings 5 / 6, words 3 / 4\n\
                 meanings with a rank: 2 / 6\ncells filled only by derived sr-Latn rows: 1\n\
                 not verified Serbian forms: 1\n  c-field\tsr-Latn\tpolje\n{COVERAGE_CLOSING}"
            )
        );
        assert_eq!(parse_tops("1000,3000"), Ok(vec![1000, 3000]));
        assert!(parse_tops("1000,").is_err());
        let stale = KnowledgeImportRuntimeError::Coverage(CoverageReadError::Read(
            QueueReadError::Stale(StaleBuild::RuleChanged),
        ));
        assert_eq!(
            (stale.exit_code(), stale.to_string().as_str()),
            (2, "rule changed")
        );
    }
}
