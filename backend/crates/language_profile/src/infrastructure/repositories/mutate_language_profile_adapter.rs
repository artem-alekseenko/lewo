//! Application-port adapter for `MutateLanguageProfile`.
//!
//! The session owns one PostgreSQL transaction so the operation row is locked before the
//! profile head. Digest verification uses the stored operation binding; no mutation input
//! type in this module carries `AccountBindingId`.

use async_trait::async_trait;
use serde_json::json;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::pool::PoolConnection;
use sqlx::{PgPool, Postgres};

use crate::application::mutate_language_profile::{
    ClassifiedMutation, FirstUseCommit, FirstUsePersistence, LoadedMutationProfile,
    LockedProfileHead, MutateLanguageProfileCommand, PersistedMutationKind,
    PersistedProfileMutation, ProfileMutationPersistenceError, ProfileMutationSession,
    ProfileMutationSessionFactory, ReplayedMutation,
};
use crate::application::ports::profile_audit::AppendProfileAuditRecord;
use crate::application::read_language_profile::{LanguageSetId, StoredImmutableLanguageSet};
use crate::domain::catalogue::{CatalogueVersion, LanguageOptionId};
use crate::domain::language_set::{LanguageSet, LanguageSetVersion};
use crate::infrastructure::repositories::operation_repository::{
    FreshOperationSubmission, OperationAuthorizationRequest, OperationRepositoryError,
    OperationSubmissionDecision, OperationSubmissionRequest, SqlxOperationRepository,
    TerminalOperationResult, TerminalOperationResultKind,
};
use crate::infrastructure::repositories::profile_audit_repository::append_audit_in_connection;
use crate::infrastructure::repositories::profile_repository::{
    NewLanguageSetIds, PersistedImmutableLanguageSet, ProfileHead, ProfileRepositoryError,
    SqlxProfileRepository, StoreLanguageSetOutcome,
};

const CONTRACT_MAJOR: u16 = 1;

/// Factory that opens one owner-scoped mutation transaction.
#[derive(Clone)]
#[allow(
    dead_code,
    reason = "constructed by later HTTP composition; trait impl is live"
)]
pub(crate) struct SqlxProfileMutationSessionFactory {
    pool: PgPool,
    operations: SqlxOperationRepository,
    profiles: SqlxProfileRepository,
}

impl SqlxProfileMutationSessionFactory {
    #[allow(
        dead_code,
        reason = "constructed by later HTTP composition; trait impl is live"
    )]
    #[must_use]
    pub(crate) fn new(
        pool: PgPool,
        operations: SqlxOperationRepository,
        profiles: SqlxProfileRepository,
    ) -> Self {
        Self {
            pool,
            operations,
            profiles,
        }
    }
}

#[async_trait]
impl ProfileMutationSessionFactory for SqlxProfileMutationSessionFactory {
    async fn open(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Box<dyn ProfileMutationSession>, ProfileMutationPersistenceError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
        sqlx::query("BEGIN")
            .execute(connection.as_mut())
            .await
            .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
        Ok(Box::new(SqlxProfileMutationSession {
            operations: self.operations.clone(),
            profiles: self.profiles.clone(),
            connection,
            product_user_id,
            fresh: None,
            locked_head: None,
        }))
    }
}

struct SqlxProfileMutationSession {
    operations: SqlxOperationRepository,
    profiles: SqlxProfileRepository,
    connection: PoolConnection<Postgres>,
    product_user_id: ProductUserId,
    fresh: Option<FreshOperationSubmission>,
    locked_head: Option<ProfileHead>,
}

#[async_trait]
impl ProfileMutationSession for SqlxProfileMutationSession {
    async fn classify_operation(
        &mut self,
        command: &MutateLanguageProfileCommand,
    ) -> Result<ClassifiedMutation, ProfileMutationPersistenceError> {
        let authorization = OperationAuthorizationRequest::new(
            command.operation_id().as_bytes(),
            command.onboarding_session_id().as_bytes(),
            command.document_id().as_bytes(),
            command.correlation_id().as_bytes(),
        );
        let request = OperationSubmissionRequest::new(
            authorization,
            command.observed_version(),
            command.native_option_id(),
            command.learning_option_id(),
            command.target_option_ids().iter().copied(),
        );
        let decision = self
            .operations
            .classify_submission(&mut self.connection, self.product_user_id, &request)
            .await
            .map_err(map_operation_error)?;
        match decision {
            OperationSubmissionDecision::Fresh(fresh) => {
                let operation_binding = fresh.operation().account_binding_id();
                self.fresh = Some(fresh);
                Ok(ClassifiedMutation::Fresh { operation_binding })
            }
            OperationSubmissionDecision::Replay {
                operation_binding,
                result,
            } => Ok(ClassifiedMutation::Replay {
                operation_binding,
                replay: map_replay(result)?,
            }),
            OperationSubmissionDecision::IdentifierReused => {
                Ok(ClassifiedMutation::IdentifierReused)
            }
            OperationSubmissionDecision::Expired => Ok(ClassifiedMutation::Expired),
            OperationSubmissionDecision::IntegrityUnavailable => {
                Ok(ClassifiedMutation::IntegrityUnavailable)
            }
        }
    }

    async fn lock_head(&mut self) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
        let head = self
            .profiles
            .lock_head_for_update(&mut self.connection, self.product_user_id)
            .await
            .map_err(map_profile_error)?;
        let locked = LockedProfileHead::new(
            head.account_binding_id(),
            head.active_language_set_id().map(LanguageSetId::from_bytes),
            head.active_version(),
        );
        self.locked_head = Some(head);
        Ok(locked)
    }

    async fn load_head(&mut self) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
        let head = self
            .profiles
            .load_head_on_connection(&mut self.connection, self.product_user_id)
            .await
            .map_err(map_profile_error)?
            .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
        Ok(LockedProfileHead::new(
            head.account_binding_id(),
            head.active_language_set_id().map(LanguageSetId::from_bytes),
            head.active_version(),
        ))
    }

    async fn load_language_set(
        &mut self,
        language_set_id: LanguageSetId,
    ) -> Result<LoadedMutationProfile, ProfileMutationPersistenceError> {
        let head = match self.locked_head {
            Some(head) => head,
            None => self
                .profiles
                .load_head_on_connection(&mut self.connection, self.product_user_id)
                .await
                .map_err(map_profile_error)?
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?,
        };
        let stored = self
            .profiles
            .load_immutable_language_set(
                &mut self.connection,
                self.product_user_id,
                language_set_id.as_bytes(),
            )
            .await
            .map_err(map_profile_error)?
            .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
        Ok(LoadedMutationProfile::new(
            head.account_binding_id(),
            stored_set_from_persisted(stored)?,
            ServerInstant::from_unix_micros(0),
        ))
    }

    async fn persist_first_use(
        &mut self,
        persistence: FirstUsePersistence,
    ) -> Result<FirstUseCommit, ProfileMutationPersistenceError> {
        let fresh = self
            .fresh
            .as_ref()
            .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
        let head = self
            .locked_head
            .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
        match persistence {
            FirstUsePersistence::Accepted {
                language_set,
                audit,
            } => {
                persist_accepted(
                    &self.operations,
                    &self.profiles,
                    &mut self.connection,
                    self.product_user_id,
                    fresh,
                    &language_set,
                    audit,
                )
                .await
            }
            FirstUsePersistence::Unchanged {
                current_set,
                language_set_id,
                audit,
            } => {
                persist_unchanged_result(
                    &self.operations,
                    &mut self.connection,
                    fresh,
                    head,
                    language_set_id,
                    &current_set,
                    audit,
                )
                .await
            }
            FirstUsePersistence::Rejected { rejection, audit } => {
                persist_terminal_if_canonical(
                    &self.operations,
                    &mut self.connection,
                    fresh,
                    TerminalOperationResult::validation_failed(
                        rejection.as_str(),
                        json!({ "code": rejection.as_str() }),
                        CONTRACT_MAJOR,
                    )
                    .map_err(map_operation_error)?,
                    audit,
                )
                .await?;
                Ok(FirstUseCommit::Rejected(rejection))
            }
            FirstUsePersistence::VersionConflict {
                current_version,
                audit,
            } => {
                persist_terminal_if_canonical(
                    &self.operations,
                    &mut self.connection,
                    fresh,
                    TerminalOperationResult::conflict(
                        "language_set_version_conflict",
                        current_version,
                        CONTRACT_MAJOR,
                    )
                    .map_err(map_operation_error)?,
                    audit,
                )
                .await?;
                Ok(FirstUseCommit::VersionConflict {
                    current_version: Some(current_version).filter(|value| *value > 0),
                })
            }
        }
    }

    async fn commit(mut self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
        sqlx::query("COMMIT")
            .execute(self.connection.as_mut())
            .await
            .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
        Ok(())
    }

    async fn abort(mut self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
        sqlx::query("ROLLBACK")
            .execute(self.connection.as_mut())
            .await
            .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
        Ok(())
    }
}

async fn persist_terminal_if_canonical(
    operations: &SqlxOperationRepository,
    connection: &mut sqlx::PgConnection,
    fresh: &FreshOperationSubmission,
    result: TerminalOperationResult,
    audit: AppendProfileAuditRecord,
) -> Result<(), ProfileMutationPersistenceError> {
    if fresh.digest().is_some() {
        operations
            .store_result(connection, fresh, &result)
            .await
            .map_err(map_operation_error)?;
    }
    append_audit_in_connection(connection, audit)
        .await
        .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
    Ok(())
}

async fn persist_accepted(
    operations: &SqlxOperationRepository,
    profiles: &SqlxProfileRepository,
    connection: &mut sqlx::PgConnection,
    product_user_id: ProductUserId,
    fresh: &FreshOperationSubmission,
    language_set: &LanguageSet,
    audit: AppendProfileAuditRecord,
) -> Result<FirstUseCommit, ProfileMutationPersistenceError> {
    let language_set_id = generate_uuid_v4_bytes();
    let outcome = profiles
        .store_immutable_language_set(
            connection,
            product_user_id,
            NewLanguageSetIds::new(language_set_id, *fresh.operation().operation_id()),
            language_set,
        )
        .await
        .map_err(map_profile_error)?;
    match outcome {
        StoreLanguageSetOutcome::Inserted(inserted) => {
            let version = version_as_u32(language_set.version())?;
            let result =
                TerminalOperationResult::accepted(language_set_id, version, CONTRACT_MAJOR)
                    .map_err(map_operation_error)?;
            let stored = operations
                .store_result(connection, fresh, &result)
                .await
                .map_err(map_operation_error)?;
            append_audit_in_connection(connection, audit)
                .await
                .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
            let completed_at = stored
                .completed_at()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
            Ok(FirstUseCommit::Success(PersistedProfileMutation::new(
                PersistedMutationKind::Accepted {
                    created_first_language_set: language_set.version() == LanguageSetVersion::FIRST,
                },
                inserted.account_binding_id(),
                stored_set_from_language_set(
                    LanguageSetId::from_bytes(language_set_id),
                    language_set,
                ),
                completed_at,
                completed_at,
            )))
        }
        StoreLanguageSetOutcome::Unchanged(current) => {
            persist_unchanged_result(
                operations,
                connection,
                fresh,
                current,
                current
                    .active_language_set_id()
                    .map(LanguageSetId::from_bytes)
                    .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?,
                language_set,
                audit,
            )
            .await
        }
    }
}

async fn persist_unchanged_result(
    operations: &SqlxOperationRepository,
    connection: &mut sqlx::PgConnection,
    fresh: &FreshOperationSubmission,
    head: ProfileHead,
    language_set_id: LanguageSetId,
    current_set: &LanguageSet,
    audit: AppendProfileAuditRecord,
) -> Result<FirstUseCommit, ProfileMutationPersistenceError> {
    let version = version_as_u32(current_set.version())?;
    let result =
        TerminalOperationResult::unchanged(language_set_id.as_bytes(), version, CONTRACT_MAJOR)
            .map_err(map_operation_error)?;
    let stored = operations
        .store_result(connection, fresh, &result)
        .await
        .map_err(map_operation_error)?;
    append_audit_in_connection(connection, audit)
        .await
        .map_err(|_| ProfileMutationPersistenceError::Unavailable)?;
    let completed_at = stored
        .completed_at()
        .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
    Ok(FirstUseCommit::Success(PersistedProfileMutation::new(
        PersistedMutationKind::Unchanged,
        head.account_binding_id(),
        stored_set_from_language_set(language_set_id, current_set),
        completed_at,
        completed_at,
    )))
}

fn map_replay(
    result: TerminalOperationResult,
) -> Result<ReplayedMutation, ProfileMutationPersistenceError> {
    let completed_at = result
        .completed_at()
        .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
    match result.kind() {
        TerminalOperationResultKind::Accepted => {
            let language_set_id = result
                .resulting_language_set_id()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
            let version = result
                .resulting_version()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
            Ok(ReplayedMutation::Accepted {
                language_set_id: LanguageSetId::from_bytes(language_set_id),
                version: LanguageSetVersion::new(u64::from(version))
                    .map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)?,
                completed_at,
                created_first_language_set: version == 1,
            })
        }
        TerminalOperationResultKind::Unchanged => {
            let language_set_id = result
                .resulting_language_set_id()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
            let version = result
                .resulting_version()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?;
            Ok(ReplayedMutation::Unchanged {
                language_set_id: LanguageSetId::from_bytes(language_set_id),
                version: LanguageSetVersion::new(u64::from(version))
                    .map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)?,
                completed_at,
            })
        }
        TerminalOperationResultKind::Conflict => Ok(ReplayedMutation::VersionConflict {
            current_version: result.current_version().filter(|value| *value > 0),
            completed_at,
        }),
        TerminalOperationResultKind::ValidationFailed => Ok(ReplayedMutation::ValidationFailed {
            error_code: result
                .error_code()
                .ok_or(ProfileMutationPersistenceError::CorruptStoredState)?
                .into(),
            completed_at,
        }),
    }
}

fn stored_set_from_language_set(
    language_set_id: LanguageSetId,
    language_set: &LanguageSet,
) -> StoredImmutableLanguageSet {
    StoredImmutableLanguageSet::new(
        language_set_id,
        language_set.version(),
        language_set.catalogue_version(),
        language_set.native_option_id(),
        language_set.learning_option_id(),
        language_set.target_option_ids().to_vec(),
    )
}

fn stored_set_from_persisted(
    stored: PersistedImmutableLanguageSet,
) -> Result<StoredImmutableLanguageSet, ProfileMutationPersistenceError> {
    Ok(StoredImmutableLanguageSet::new(
        LanguageSetId::from_bytes(stored.language_set_id()),
        LanguageSetVersion::new(stored.version())
            .map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)?,
        CatalogueVersion::new(stored.catalogue_version())
            .map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)?,
        parse_option_id(stored.native_option_id())?,
        parse_option_id(stored.learning_option_id())?,
        stored
            .target_option_ids()
            .iter()
            .map(|value| parse_option_id(value))
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

fn parse_option_id(value: &str) -> Result<LanguageOptionId, ProfileMutationPersistenceError> {
    LanguageOptionId::parse(value).map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)
}

fn version_as_u32(version: LanguageSetVersion) -> Result<u32, ProfileMutationPersistenceError> {
    u32::try_from(version.get()).map_err(|_| ProfileMutationPersistenceError::CorruptStoredState)
}

fn generate_uuid_v4_bytes() -> [u8; 16] {
    *AccountBindingId::generate().as_uuid_bytes()
}

fn map_operation_error(error: OperationRepositoryError) -> ProfileMutationPersistenceError {
    match error {
        OperationRepositoryError::Unavailable | OperationRepositoryError::DigestUnavailable => {
            ProfileMutationPersistenceError::Unavailable
        }
        OperationRepositoryError::NotFound => ProfileMutationPersistenceError::NotFound,
        OperationRepositoryError::Conflict => ProfileMutationPersistenceError::Conflict,
        OperationRepositoryError::InvalidInput => ProfileMutationPersistenceError::InvalidInput,
        OperationRepositoryError::CorruptStoredState => {
            ProfileMutationPersistenceError::CorruptStoredState
        }
    }
}

fn map_profile_error(error: ProfileRepositoryError) -> ProfileMutationPersistenceError {
    match error {
        ProfileRepositoryError::Unavailable => ProfileMutationPersistenceError::Unavailable,
        ProfileRepositoryError::CorruptStoredState => {
            ProfileMutationPersistenceError::CorruptStoredState
        }
        ProfileRepositoryError::VersionConflict | ProfileRepositoryError::Conflict => {
            ProfileMutationPersistenceError::Conflict
        }
    }
}
