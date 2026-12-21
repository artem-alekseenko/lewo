//! Owner-scoped read of one accepted, immutable `LanguageSet` (LEWO-018-T048, DM-004).
//!
//! `learning` units keep the set they were created under, which may no longer be the
//! active one. Tags come from the accepted catalogue version; they are part of the
//! stable option identity, so later catalogue versions do not change them.

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;

use super::ports::catalogue_repository::CatalogueRepository;
use super::read_language_profile::{
    LanguageProfileReadRepositoryError, LanguageSetId, ReadLanguageProfileError,
    StoredImmutableLanguageSet, find_option, map_catalogue_error, map_profile_repository_error,
};
use crate::domain::language_set::LanguageSetVersion;

/// Owner-scoped persistence boundary for accepted immutable sets.
#[async_trait]
pub trait LanguageSetVersionRepository: Send + Sync {
    /// `None` when the owner has no such set, also for another owner's set.
    async fn load_language_set(
        &self,
        product_user_id: ProductUserId,
        language_set_id: LanguageSetId,
    ) -> Result<Option<StoredImmutableLanguageSet>, LanguageProfileReadRepositoryError>;
}

/// Languages of one accepted set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedLanguageSet {
    pub language_set_id: LanguageSetId,
    pub version: LanguageSetVersion,
    /// Tags of the native, learning and target options. An option may have two roles.
    pub bcp47_tags: Vec<String>,
}

/// Reads an accepted set of the authenticated owner, active or not.
#[derive(Clone)]
pub struct ReadLanguageSetVersion {
    sets: Arc<dyn LanguageSetVersionRepository>,
    catalogues: Arc<dyn CatalogueRepository>,
}

impl ReadLanguageSetVersion {
    #[must_use]
    pub fn new(
        sets: Arc<dyn LanguageSetVersionRepository>,
        catalogues: Arc<dyn CatalogueRepository>,
    ) -> Self {
        Self { sets, catalogues }
    }

    /// Fails with [`ReadLanguageProfileError::ResourceNotFound`] for an unknown set.
    pub async fn read(
        &self,
        product_user_id: ProductUserId,
        language_set_id: LanguageSetId,
    ) -> Result<AcceptedLanguageSet, ReadLanguageProfileError> {
        let stored = self
            .sets
            .load_language_set(product_user_id, language_set_id)
            .await
            .map_err(map_profile_repository_error)?
            .ok_or(ReadLanguageProfileError::ResourceNotFound)?;
        let catalogue = self
            .catalogues
            .load_published_version(stored.accepted_catalogue_version())
            .await
            .map_err(map_catalogue_error)?
            .ok_or(ReadLanguageProfileError::CorruptStoredState)?;
        let bcp47_tags = [stored.native_option_id(), stored.learning_option_id()]
            .iter()
            .chain(stored.target_option_ids())
            .map(|option_id| {
                find_option(&catalogue, *option_id)
                    .map(|option| option.bcp47_tag().as_str().to_owned())
                    .ok_or(ReadLanguageProfileError::CorruptStoredState)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(AcceptedLanguageSet {
            language_set_id: stored.language_set_id(),
            version: stored.version(),
            bcp47_tags,
        })
    }
}
