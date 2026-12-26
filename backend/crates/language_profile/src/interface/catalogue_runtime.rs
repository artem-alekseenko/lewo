//! Module-owned construction boundary for catalogue import and health.
//!
//! Cross-crate composition can supply a prepared pool without importing this module's
//! private infrastructure namespace. Application services and ports remain SQLx-free.

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::import_catalogue::{
    CatalogueImporter, ImportCatalogueError, ImportCatalogueResult,
};
use crate::application::ports::catalogue_repository::CatalogueRepository;
use crate::infrastructure::repositories::catalogue_repository::SqlxCatalogueRepository;
use crate::interface::catalogue_source::{approved_source_bytes, parse_source_bytes};

/// Bounded module-owned health outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogueHealth {
    Ready,
    Unavailable,
}

/// Catalogue importer/read-probe facade with private adapter construction.
#[derive(Clone)]
pub struct CatalogueRuntime {
    repository: Arc<dyn CatalogueRepository>,
    importer: CatalogueImporter,
}

impl CatalogueRuntime {
    /// Construct the module facade from a prepared catalogue-capability pool.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        let repository = catalogue_repository(pool);
        let importer = CatalogueImporter::new(Arc::clone(&repository));
        Self {
            repository,
            importer,
        }
    }

    /// Publish or verify the compile-time embedded reviewed catalogue source.
    pub async fn import_approved(&self) -> Result<ImportCatalogueResult, ImportCatalogueError> {
        self.import_source_bytes(approved_source_bytes()).await
    }

    /// Import alternate bounded bytes for tests and controlled library callers.
    ///
    /// This API performs no filesystem access and applies the same 256 KiB and reviewed
    /// schema constraints as the production source.
    pub async fn import_source_bytes(
        &self,
        source: &[u8],
    ) -> Result<ImportCatalogueResult, ImportCatalogueError> {
        let input = parse_source_bytes(source).map_err(|_| ImportCatalogueError::InvalidSource)?;
        self.importer.import(input).await
    }

    /// Validate the complete active snapshot and required role coverage.
    pub async fn catalogue_health(&self) -> CatalogueHealth {
        match self.repository.load_active_published_catalogue().await {
            Ok(Some(catalogue)) if catalogue.has_required_role_coverage() => CatalogueHealth::Ready,
            Ok(Some(_)) | Ok(None) | Err(_) => CatalogueHealth::Unavailable,
        }
    }

    /// Domain-only repository port for module-safe tests and later application services.
    #[must_use]
    pub fn repository(&self) -> Arc<dyn CatalogueRepository> {
        Arc::clone(&self.repository)
    }
}

/// Construct the public domain-only repository port while hiding the adapter type.
#[must_use]
pub fn catalogue_repository(pool: PgPool) -> Arc<dyn CatalogueRepository> {
    Arc::new(SqlxCatalogueRepository::new(pool))
}
