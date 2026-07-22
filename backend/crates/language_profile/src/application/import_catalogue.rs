//! One-shot catalogue import use case.
//!
//! The service accepts adapter-independent source input, validates it into the pure domain
//! model, and calls only the catalogue repository port.

use std::sync::Arc;

use thiserror::Error;

use crate::application::ports::catalogue_repository::{
    CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
};
use crate::domain::catalogue::{
    CatalogueInput, CatalogueValidationCategory, CatalogueVersion, ValidatedCatalogue,
};

/// Successful bounded import result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportCatalogueResult {
    Published { catalogue_version: CatalogueVersion },
    AlreadyCurrent { catalogue_version: CatalogueVersion },
}

/// Bounded import failure. No source data or persistence details are retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ImportCatalogueError {
    #[error("invalid_source")]
    InvalidSource,
    #[error("digest_mismatch")]
    DigestMismatch,
    #[error("version_conflict")]
    VersionConflict,
    #[error("digest_conflict")]
    DigestConflict,
    #[error("stable_identity_conflict")]
    StableIdentityConflict,
    #[error("publication_unavailable")]
    PublicationUnavailable,
    #[error("stored_catalogue_corrupt")]
    StoredCatalogueCorrupt,
}

/// Application service for one validated catalogue publication attempt.
#[derive(Clone)]
pub struct CatalogueImporter {
    repository: Arc<dyn CatalogueRepository>,
}

impl CatalogueImporter {
    #[must_use]
    pub fn new(repository: Arc<dyn CatalogueRepository>) -> Self {
        Self { repository }
    }

    pub async fn import(
        &self,
        input: CatalogueInput,
    ) -> Result<ImportCatalogueResult, ImportCatalogueError> {
        let catalogue = ValidatedCatalogue::try_from_input(input).map_err(|error| {
            if error.category() == CatalogueValidationCategory::DigestMismatch {
                ImportCatalogueError::DigestMismatch
            } else {
                ImportCatalogueError::InvalidSource
            }
        })?;
        let catalogue_version = catalogue.catalogue_version();
        match self
            .repository
            .publish(&catalogue)
            .await
            .map_err(map_repository_error)?
        {
            CataloguePublicationResult::Published => {
                Ok(ImportCatalogueResult::Published { catalogue_version })
            }
            CataloguePublicationResult::AlreadyCurrent => {
                Ok(ImportCatalogueResult::AlreadyCurrent { catalogue_version })
            }
        }
    }
}

fn map_repository_error(error: CatalogueRepositoryError) -> ImportCatalogueError {
    match error {
        CatalogueRepositoryError::Unavailable | CatalogueRepositoryError::PublicationConflict => {
            ImportCatalogueError::PublicationUnavailable
        }
        CatalogueRepositoryError::VersionConflict => ImportCatalogueError::VersionConflict,
        CatalogueRepositoryError::DigestConflict => ImportCatalogueError::DigestConflict,
        CatalogueRepositoryError::StableIdentityConflict => {
            ImportCatalogueError::StableIdentityConflict
        }
        CatalogueRepositoryError::CorruptStoredCatalogue => {
            ImportCatalogueError::StoredCatalogueCorrupt
        }
    }
}
