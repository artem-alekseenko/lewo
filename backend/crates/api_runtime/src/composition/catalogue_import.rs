//! One-shot language-catalogue import composition.
//!
//! This boundary loads only the dedicated catalogue-publisher credential, establishes
//! one least-privileged PostgreSQL connection with a fixed search path, and delegates
//! publication to the public interface owned by `language_profile`. It does not load
//! ordinary runtime settings, migration-owner credentials, Firebase configuration,
//! static assets, workers, or HTTP composition.

use std::fmt;
use std::time::Duration;

use language_profile::application::import_catalogue::{
    ImportCatalogueError, ImportCatalogueResult,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use thiserror::Error;
use url::Url;

/// Environment variable containing the dedicated catalogue-publisher URL.
pub const CATALOGUE_PUBLISH_DATABASE_URL_ENV: &str = "LEWO_DATABASE_CATALOGUE_PUBLISH_URL";

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PUBLISHER_URL_BYTES: usize = 4 * 1024;
const EXPECTED_SEARCH_PATH: &str = "language_profile, pg_catalog";
const SET_SEARCH_PATH: &str = "SET search_path TO language_profile, pg_catalog";

/// Opaque catalogue-publisher connection credential.
///
/// The raw URL stays private and is never available through a public getter.
#[derive(Clone)]
pub struct CataloguePublisherConnection {
    url: String,
}

impl CataloguePublisherConnection {
    /// Construct an injected, validated publisher credential for tests or process wiring.
    pub fn new(url: impl Into<String>) -> Result<Self, CatalogueImportRuntimeError> {
        let url = url.into();
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(CatalogueImportRuntimeError::MissingPublisherUrl);
        }
        if trimmed.len() > MAX_PUBLISHER_URL_BYTES {
            return Err(CatalogueImportRuntimeError::InvalidPublisherUrl);
        }
        validate_publisher_url(trimmed)?;
        Ok(Self {
            url: trimmed.to_owned(),
        })
    }

    /// Load and validate the dedicated publisher URL from the process environment.
    pub fn from_env() -> Result<Self, CatalogueImportRuntimeError> {
        match std::env::var(CATALOGUE_PUBLISH_DATABASE_URL_ENV) {
            Ok(url) => Self::new(url),
            Err(_) => Err(CatalogueImportRuntimeError::MissingPublisherUrl),
        }
    }
}

impl fmt::Debug for CataloguePublisherConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CataloguePublisherConnection")
            .field("url", &"REDACTED")
            .finish()
    }
}

/// Connected one-shot catalogue import capability.
///
/// Pool details and the module-owned concrete repository remain private.
pub struct CatalogueImportSession {
    pool: PgPool,
    runtime: CatalogueRuntime,
}

impl CatalogueImportSession {
    /// Connect with one bounded publisher connection and a fixed per-connection search path.
    pub async fn connect(
        connection: &CataloguePublisherConnection,
    ) -> Result<Self, CatalogueImportRuntimeError> {
        let options = connection
            .url
            .parse::<PgConnectOptions>()
            .map_err(|_| CatalogueImportRuntimeError::InvalidPublisherUrl)?
            .application_name("lewo-catalogue-import")
            .statement_cache_capacity(64)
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

        let pool = tokio::time::timeout(CONNECTION_TIMEOUT, connect)
            .await
            .map_err(|_| CatalogueImportRuntimeError::PublisherUnavailable)?
            .map_err(|_| CatalogueImportRuntimeError::PublisherUnavailable)?;
        let runtime = CatalogueRuntime::new(pool.clone());
        Ok(Self { pool, runtime })
    }

    /// Publish or verify the compile-time embedded reviewed catalogue.
    pub async fn import_approved(
        &self,
    ) -> Result<ImportCatalogueResult, CatalogueImportRuntimeError> {
        self.runtime
            .import_approved()
            .await
            .map_err(CatalogueImportRuntimeError::Import)
    }

    /// Bounded diagnostic proving the publisher pool hook fixed its effective search path.
    ///
    /// The observed value is intentionally not returned or included in an error.
    pub async fn search_path_is_fixed(&self) -> Result<bool, CatalogueImportRuntimeError> {
        let observed = sqlx::query_scalar::<_, String>("SHOW search_path")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| CatalogueImportRuntimeError::PublisherUnavailable)?;
        Ok(observed == EXPECTED_SEARCH_PATH)
    }
}

impl fmt::Debug for CatalogueImportSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CatalogueImportSession")
            .field("pool", &"PgPool(REDACTED)")
            .field("runtime", &"CatalogueRuntime(REDACTED)")
            .finish()
    }
}

/// Bounded one-shot composition failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CatalogueImportRuntimeError {
    #[error("publisher_url_missing")]
    MissingPublisherUrl,
    #[error("publisher_url_invalid")]
    InvalidPublisherUrl,
    #[error("publisher_unavailable")]
    PublisherUnavailable,
    #[error("{0}")]
    Import(ImportCatalogueError),
}

/// Connect and run one approved catalogue publication attempt.
pub async fn run_approved_catalogue_import(
    connection: &CataloguePublisherConnection,
) -> Result<ImportCatalogueResult, CatalogueImportRuntimeError> {
    CatalogueImportSession::connect(connection)
        .await?
        .import_approved()
        .await
}

fn validate_publisher_url(raw: &str) -> Result<(), CatalogueImportRuntimeError> {
    if raw.chars().any(char::is_control) {
        return Err(CatalogueImportRuntimeError::InvalidPublisherUrl);
    }
    let parsed = Url::parse(raw).map_err(|_| CatalogueImportRuntimeError::InvalidPublisherUrl)?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql")
        || parsed.host_str().is_none()
        || parsed.username().is_empty()
    {
        return Err(CatalogueImportRuntimeError::InvalidPublisherUrl);
    }
    raw.parse::<PgConnectOptions>()
        .map(|_| ())
        .map_err(|_| CatalogueImportRuntimeError::InvalidPublisherUrl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_publisher_connection_rejects_missing_username() {
        assert!(matches!(
            CataloguePublisherConnection::new("postgresql://db.invalid/lewo"),
            Err(CatalogueImportRuntimeError::InvalidPublisherUrl)
        ));
    }

    #[test]
    fn catalogue_publisher_connection_debug_is_redacted() {
        let connection = CataloguePublisherConnection::new(
            "postgresql://catalogue_user:super-secret@db-host.invalid:5432/lewo",
        )
        .expect("valid injected URL");
        let debug = format!("{connection:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("catalogue_user"));
        assert!(!debug.contains("super-secret"));
        assert!(!debug.contains("db-host.invalid"));
    }

    #[test]
    fn embedded_catalogue_is_version_2_with_five_options_and_its_digest() {
        use language_profile::domain::catalogue::ValidatedCatalogue;
        use language_profile::interface::catalogue_source::{
            approved_source_bytes, parse_source_bytes,
        };

        let input = parse_source_bytes(approved_source_bytes()).expect("embedded source");
        let catalogue = ValidatedCatalogue::try_from_input(input).expect("embedded catalogue");
        assert_eq!(catalogue.catalogue_version().get(), 2);
        assert_eq!(catalogue.options().len(), 5);
        assert_eq!(
            catalogue.digest().to_hex(),
            "247776e6fa7d11466b9657c7a2db66b0b9c57e394233ae6f12400b4dfbb92757"
        );
    }
}
