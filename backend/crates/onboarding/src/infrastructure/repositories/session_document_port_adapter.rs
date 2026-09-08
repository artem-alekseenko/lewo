//! Application-port adapter for screen-document resolution persistence.
//!
//! Connects [`SqlxSessionDocumentRepository`] to
//! [`ScreenResolutionRepository`],
//! [`FinalizeScreenResolutionRepository`], and
//! [`RecordCompatibilityFailureRepository`] without exposing SQLx types through the
//! application boundary (ADR-0001). Draft creation never writes a binding.
//! Issued finalization writes the caller-supplied binding in the same UPDATE.
//! Compatibility failure never receives a binding and persists its audit fact in
//! the same owning PostgreSQL transaction as the state transition.

use async_trait::async_trait;

use crate::application::create_or_resume_screen_resolution::{
    CapabilityRuleVersion, NewDraftScreenResolution, OnboardingSessionId, ScreenCorrelationId,
    ScreenDocumentId, ScreenOperationId, ScreenResolutionRepository,
    ScreenResolutionRepositoryError, ScreenResolutionState, StoredIssuedDocument,
    StoredScreenResolution,
};
use crate::application::finalize_screen_resolution::{
    FinalizeScreenResolutionRepository, IssuedScreenResolutionFinalization,
};
use crate::application::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAuditError,
};
use crate::application::record_compatibility_failure::{
    CompatibilityUnavailableFinalization, RecordCompatibilityFailureRepository,
};

use super::onboarding_audit_repository::append_audit_in_connection;
use super::session_document_repository::{
    CompatibilityFailure, IssuedFinalization, ResolutionState, SessionDocumentRepositoryError,
    SqlxSessionDocumentRepository, StoredResolution,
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

#[async_trait]
impl FinalizeScreenResolutionRepository for SqlxSessionDocumentRepository {
    async fn finalize_issued(
        &self,
        issued: &IssuedScreenResolutionFinalization,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
        let mut sqlx_issued = IssuedFinalization::new(
            issued.document_id().as_bytes(),
            issued.account_binding_id(),
            issued.schema_version(),
            issued.document_version(),
            issued.catalogue_version(),
            issued.presentation_locale(),
            issued.direction(),
            issued.required_component_manifest(),
            *issued.document_digest(),
        )
        .map_err(map_repository_error)?;
        if let Some(binding) = issued.assignment_binding() {
            sqlx_issued = sqlx_issued
                .with_assignment_binding(
                    binding.assignment_id(),
                    binding.experiment_version(),
                    binding.variant(),
                    binding.timing_anchor_id(),
                    binding.timing_anchor_key_id(),
                    binding.timing_anchor_at(),
                )
                .map_err(map_repository_error)?;
        }
        let stored = SqlxSessionDocumentRepository::finalize_issued(self, sqlx_issued)
            .await
            .map_err(map_repository_error)?;
        to_stored_screen_resolution(stored)
    }
}

#[async_trait]
impl RecordCompatibilityFailureRepository for SqlxSessionDocumentRepository {
    async fn record_compatibility_unavailable(
        &self,
        failure: &CompatibilityUnavailableFinalization,
        audit: AppendOnboardingAuditRecord,
    ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
        let sqlx_failure =
            CompatibilityFailure::new(failure.document_id().as_bytes(), failure.failure_reason())
                .map_err(map_repository_error)?;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ScreenResolutionRepositoryError::Unavailable)?;
        let stored =
            match SqlxSessionDocumentRepository::record_compatibility_unavailable_in_connection(
                &mut transaction,
                sqlx_failure,
            )
            .await
            {
                Ok(stored) => stored,
                Err(error) => return Err(map_repository_error(error)),
            };
        if let Err(error) = append_audit_in_connection(&mut transaction, audit).await {
            return Err(map_audit_error(error));
        }
        transaction
            .commit()
            .await
            .map_err(|_| ScreenResolutionRepositoryError::Unavailable)?;
        to_stored_screen_resolution(stored)
    }
}

fn to_stored_screen_resolution(
    stored: StoredResolution,
) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
    let capability_rule_version = CapabilityRuleVersion::try_new(stored.capability_rule_version())
        .map_err(|_| ScreenResolutionRepositoryError::CorruptStoredState)?;
    let mapped = StoredScreenResolution::new(
        ScreenDocumentId::from_bytes(*stored.document_id()),
        OnboardingSessionId::from_bytes(*stored.onboarding_session_id()),
        stored.product_user_id(),
        ScreenOperationId::from_bytes(*stored.operation_id()),
        ScreenCorrelationId::from_bytes(*stored.correlation_id()),
        *stored.capabilities_digest(),
        capability_rule_version,
        map_state(stored.resolution_state()),
        stored.account_binding_id(),
    );
    match (
        stored.schema_version(),
        stored.document_version(),
        stored.catalogue_version(),
        stored.presentation_locale(),
        stored.direction(),
        stored.required_component_manifest(),
        stored.document_digest(),
    ) {
        (None, None, None, None, None, None, None) => Ok(mapped),
        (
            Some(schema_version),
            Some(document_version),
            Some(catalogue_version),
            Some(presentation_locale),
            Some(direction),
            Some(required_component_manifest),
            Some(document_digest),
        ) => mapped.with_issued_document(StoredIssuedDocument::try_new(
            schema_version,
            document_version,
            catalogue_version,
            presentation_locale,
            direction,
            required_component_manifest,
            *document_digest,
        )?),
        _ => Err(ScreenResolutionRepositoryError::CorruptStoredState),
    }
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

const fn map_audit_error(error: OnboardingAuditError) -> ScreenResolutionRepositoryError {
    match error {
        OnboardingAuditError::InvalidRecord => ScreenResolutionRepositoryError::InvalidInput,
        OnboardingAuditError::Unavailable => ScreenResolutionRepositoryError::Unavailable,
    }
}
