//! Persistence boundary for versioned language catalogues.

use async_trait::async_trait;
use thiserror::Error;

use crate::domain::catalogue::{
    CatalogueVersion, LanguageOptionId, RoleSupport, ValidatedCatalogue,
};

/// Outcome of an atomic catalogue publication attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CataloguePublicationResult {
    /// A new catalogue snapshot became active.
    Published,
    /// The exact validated catalogue was already the active snapshot.
    AlreadyCurrent,
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CatalogueRepositoryError {
    /// PostgreSQL was unavailable or the bounded operation could not be completed.
    #[error("catalogue repository unavailable")]
    Unavailable,
    /// The candidate version is not a permitted monotonic successor.
    #[error("catalogue version conflict")]
    VersionConflict,
    /// A version/digest pair conflicts with already stored catalogue state.
    #[error("catalogue digest conflict")]
    DigestConflict,
    /// A stable ID or semantic identity conflicts with published history.
    #[error("catalogue stable identity conflict")]
    StableIdentityConflict,
    /// The atomic draft-to-active publication could not satisfy its invariants.
    #[error("catalogue publication conflict")]
    PublicationConflict,
    /// Stored rows do not reconstruct one complete valid catalogue snapshot.
    #[error("stored catalogue is corrupt")]
    CorruptStoredCatalogue,
}

/// Catalogue persistence owned by `language_profile`.
///
/// Implementations of [`Self::publish`] must:
///
/// 1. serialize publication attempts;
/// 2. inspect existing version and digest state;
/// 3. make an exact same-version, same-content reload idempotent;
/// 4. reject a same version with changed content;
/// 5. reject one digest reused under another version;
/// 6. require a new version above every published version;
/// 7. preserve stable option IDs across evolution;
/// 8. reject an existing ID reused for another semantic identity;
/// 9. reject an existing semantic identity introduced with another ID;
/// 10. permit support flags and display metadata to evolve;
/// 11. insert the candidate version as `draft`;
/// 12. insert every candidate option revision;
/// 13. retire the prior active version;
/// 14. activate the complete candidate version;
/// 15. commit all publication steps atomically; and
/// 16. leave no candidate draft or partial option rows after failure.
///
/// The port contains domain types only. SQLx, pools, transactions, SQL text,
/// credentials, raw JSON, and source paths remain adapter concerns.
#[async_trait]
pub trait CatalogueRepository: Send + Sync {
    /// Load the one active, complete, digest-verified catalogue.
    ///
    /// `Ok(None)` means no catalogue has been published yet. More than one active
    /// version or any malformed active snapshot is stored corruption.
    async fn load_active_published_catalogue(
        &self,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>;

    /// Load an immutable active or retired catalogue snapshot by version.
    async fn load_published_version(
        &self,
        catalogue_version: CatalogueVersion,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>;

    /// Load role-support flags from the current snapshot by stable option ID.
    async fn load_current_option_support(
        &self,
        language_option_id: LanguageOptionId,
    ) -> Result<Option<RoleSupport>, CatalogueRepositoryError>;

    /// Publish one already validated catalogue according to the atomic contract above.
    async fn publish(
        &self,
        catalogue: &ValidatedCatalogue,
    ) -> Result<CataloguePublicationResult, CatalogueRepositoryError>;
}
