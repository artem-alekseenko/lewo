//! Application-port adapters for profile-operation authorization.
//!
//! This keeps SQLx types below the application boundary while connecting the accepted
//! profile-head and operation repositories to `AuthorizeProfileOperation`.

use async_trait::async_trait;
use shared_kernel::ProductUserId;

use crate::application::authorize_profile_operation::{
    AuthorizeProfileOperationCommand, PersistedProfileOperationAuthorization, ProfileHeadBinding,
    ProfileHeadRepository, ProfileHeadRepositoryError, ProfileOperationAuthorizationRepository,
    ProfileOperationAuthorizationRepositoryError, ProfileOperationAuthorizationStatus,
};

use super::operation_repository::{
    OperationAuthorizationOutcome, OperationAuthorizationRequest, OperationRepositoryError,
    SqlxOperationRepository,
};
use super::profile_repository::{ProfileRepositoryError, SqlxProfileRepository};

#[async_trait]
impl ProfileHeadRepository for SqlxProfileRepository {
    async fn create_or_read_binding(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ProfileHeadBinding, ProfileHeadRepositoryError> {
        self.create_or_read_head(product_user_id)
            .await
            .map(|head| ProfileHeadBinding::new(head.account_binding_id()))
            .map_err(map_head_error)
    }
}

#[async_trait]
impl ProfileOperationAuthorizationRepository for SqlxOperationRepository {
    async fn authorize_operation(
        &self,
        command: &AuthorizeProfileOperationCommand,
    ) -> Result<PersistedProfileOperationAuthorization, ProfileOperationAuthorizationRepositoryError>
    {
        let request = OperationAuthorizationRequest::new(
            command.operation_id().as_bytes(),
            command.onboarding_session_id().as_bytes(),
            command.document_id().as_bytes(),
            command.correlation_id().as_bytes(),
        );
        self.authorize(command.product_user_id(), &request)
            .await
            .map(|outcome| {
                let status = match outcome {
                    OperationAuthorizationOutcome::Created(_) => {
                        ProfileOperationAuthorizationStatus::Created
                    }
                    OperationAuthorizationOutcome::Existing(_) => {
                        ProfileOperationAuthorizationStatus::Existing
                    }
                };
                let operation = outcome.operation();
                PersistedProfileOperationAuthorization::new(
                    status,
                    operation.account_binding_id(),
                    operation.expires_at(),
                )
            })
            .map_err(map_operation_error)
    }
}

fn map_head_error(error: ProfileRepositoryError) -> ProfileHeadRepositoryError {
    match error {
        ProfileRepositoryError::Unavailable => ProfileHeadRepositoryError::Unavailable,
        ProfileRepositoryError::CorruptStoredState => {
            ProfileHeadRepositoryError::CorruptStoredState
        }
        ProfileRepositoryError::VersionConflict | ProfileRepositoryError::Conflict => {
            ProfileHeadRepositoryError::Conflict
        }
    }
}

fn map_operation_error(
    error: OperationRepositoryError,
) -> ProfileOperationAuthorizationRepositoryError {
    match error {
        OperationRepositoryError::Unavailable | OperationRepositoryError::DigestUnavailable => {
            ProfileOperationAuthorizationRepositoryError::Unavailable
        }
        OperationRepositoryError::NotFound => {
            ProfileOperationAuthorizationRepositoryError::NotFound
        }
        OperationRepositoryError::Conflict | OperationRepositoryError::InvalidInput => {
            ProfileOperationAuthorizationRepositoryError::Conflict
        }
        OperationRepositoryError::CorruptStoredState => {
            ProfileOperationAuthorizationRepositoryError::CorruptStoredState
        }
    }
}
