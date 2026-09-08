//! Application-port adapter for profile completion-projection delivery (DM-012, ADR-0001).
//!
//! Connects [`SqlxCompletionProjectionRepository`] to
//! [`CompletionProjectionRepository`] without exposing SQLx types through the
//! application boundary. Identifiers are copied from the versioned event. Duplicate
//! `language_set_id` delivery is [`PersistCompletionProjectionOutcome::AlreadyPresent`].

use async_trait::async_trait;

use crate::application::deliver_profile_event::{
    CompletionProjectionRepository, CompletionProjectionRepositoryError,
    FirstLanguageSetAcceptedV1, PersistCompletionProjectionOutcome,
};
use crate::infrastructure::repositories::completion_repository::{
    CompletionProjectionRepositoryError as StoredError, LanguageSetId, PersistCompletionProjection,
    PersistCompletionProjectionOutcome as StoredOutcome, ProfileCompletionSourceEventId,
    SqlxCompletionProjectionRepository,
};

#[async_trait]
impl CompletionProjectionRepository for SqlxCompletionProjectionRepository {
    async fn persist_accepted_first_language_set(
        &self,
        event: &FirstLanguageSetAcceptedV1,
    ) -> Result<PersistCompletionProjectionOutcome, CompletionProjectionRepositoryError> {
        let command = PersistCompletionProjection::new(
            LanguageSetId::from_bytes(event.language_set_id().as_bytes()),
            ProfileCompletionSourceEventId::from_bytes(event.event_id().as_bytes()),
            event.product_user_id(),
            event.operation_id(),
            event.onboarding_session_id(),
            event.document_id(),
            event.occurred_at(),
        );
        match self.persist(command).await {
            Ok(StoredOutcome::Inserted(_)) => Ok(PersistCompletionProjectionOutcome::Inserted),
            Ok(StoredOutcome::AlreadyPresent(_)) => {
                Ok(PersistCompletionProjectionOutcome::AlreadyPresent)
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

fn map_repository_error(error: StoredError) -> CompletionProjectionRepositoryError {
    match error {
        StoredError::Unavailable => CompletionProjectionRepositoryError::Unavailable,
        StoredError::CorruptStoredState => CompletionProjectionRepositoryError::CorruptStoredState,
        StoredError::Conflict => CompletionProjectionRepositoryError::Conflict,
        StoredError::InvalidInput => CompletionProjectionRepositoryError::InvalidInput,
    }
}
