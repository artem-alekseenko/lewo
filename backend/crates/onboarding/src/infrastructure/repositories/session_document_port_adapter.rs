//! Application-port adapter for screen-document resolution persistence.
//!
//! Connects [`SqlxSessionDocumentRepository`] to
//! [`ScreenResolutionRepository`] without exposing SQLx types through the
//! application boundary (ADR-0001). Draft creation never writes a binding.

use async_trait::async_trait;

use crate::application::create_or_resume_screen_resolution::{
    CapabilityRuleVersion, NewDraftScreenResolution, OnboardingSessionId, ScreenCorrelationId,
    ScreenDocumentId, ScreenOperationId, ScreenResolutionRepository,
    ScreenResolutionRepositoryError, ScreenResolutionState, StoredScreenResolution,
};

use super::session_document_repository::{
    ResolutionState, SessionDocumentRepositoryError, SqlxSessionDocumentRepository,
    StoredResolution,
};

#[async_trait]
impl ScreenResolutionRepository for SqlxSessionDocumentRepository {
    async fn load_by_operation_id(
        &self,
        operation_id: ScreenOperationId,
    ) -> Result<Option<StoredScreenResolution>, ScreenResolutionRepositoryError> {
        SqlxSessionDocumentRepository::load_by_operation_id(self, operation_id.as_bytes())
            .await
            .map_err(map_repository_error)?
            .map(to_stored_screen_resolution)
            .transpose()
    }

    async fn create_draft(
        &self,
        draft: &NewDraftScreenResolution,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
        let stored = self
            .create_draft_attempt(
                draft.product_user_id(),
                draft.operation_id().as_bytes(),
                *draft.capabilities_digest(),
                draft.capability_rule_version().as_str(),
            )
            .await
            .map_err(map_repository_error)?;
        to_stored_screen_resolution(stored)
    }
}

fn to_stored_screen_resolution(
    stored: StoredResolution,
) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
    let capability_rule_version = CapabilityRuleVersion::try_new(stored.capability_rule_version())
        .map_err(|_| ScreenResolutionRepositoryError::CorruptStoredState)?;
    Ok(StoredScreenResolution::new(
        ScreenDocumentId::from_bytes(*stored.document_id()),
        OnboardingSessionId::from_bytes(*stored.onboarding_session_id()),
        stored.product_user_id(),
        ScreenOperationId::from_bytes(*stored.operation_id()),
        ScreenCorrelationId::from_bytes(*stored.correlation_id()),
        *stored.capabilities_digest(),
        capability_rule_version,
        map_state(stored.resolution_state()),
    ))
}

const fn map_state(state: ResolutionState) -> ScreenResolutionState {
    match state {
        ResolutionState::Draft => ScreenResolutionState::Draft,
        ResolutionState::Issued => ScreenResolutionState::Issued,
        ResolutionState::CompatibilityUnavailable => {
            ScreenResolutionState::CompatibilityUnavailable
        }
    }
}

const fn map_repository_error(
    error: SessionDocumentRepositoryError,
) -> ScreenResolutionRepositoryError {
    match error {
        SessionDocumentRepositoryError::Unavailable => ScreenResolutionRepositoryError::Unavailable,
        SessionDocumentRepositoryError::CorruptStoredState => {
            ScreenResolutionRepositoryError::CorruptStoredState
        }
        SessionDocumentRepositoryError::Conflict => ScreenResolutionRepositoryError::Conflict,
        SessionDocumentRepositoryError::InvalidStateBinding => {
            ScreenResolutionRepositoryError::InvalidInput
        }
    }
}
