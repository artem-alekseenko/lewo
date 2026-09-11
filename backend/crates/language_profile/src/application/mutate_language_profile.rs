//! Profile mutation use case (FR-LS-002..006, FR-OFF-003/004/005/008/011, ADR-0007).
//!
//! Public outcome precedence is enforced before catalogue validation: ownership, then
//! operation expiry, then exact replay or changed-payload reuse, then first-use handling.
//! First-use locks the operation row before the profile head, verifies the digest against
//! the stored operation `AccountBindingId` (never a request-body binding), and fails closed
//! with an integrity audit when head and operation bindings diverge. Exact replay carries
//! the stored operation binding and compares it with the current profile-head binding
//! before returning a stored result. Selection-shape validation runs only after owner,
//! expiry, and replay/reuse classification.
//!
//! The first accepted `LanguageSet` (version 1) requests a same-transaction
//! `FirstLanguageSetAcceptedV1` outbox append (ADR-0001, ADR-0002, RISK-017). Later
//! versions, unchanged saves, rejections, and exact replays do not emit that event.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::audit_policy::{ProfileAuditPolicy, ProfileMutationRejection};
use super::authorize_profile_operation::{
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use super::ports::catalogue_repository::{CatalogueRepository, CatalogueRepositoryError};
use super::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAuditCorrelationId, ProfileAuditError, ProfileAuditOperationId,
};
use super::read_language_profile::{
    ActiveLanguageProfile, LanguageSetId, ReadLanguageProfileError, StoredImmutableLanguageSet,
    project_stored_language_set,
};
use crate::domain::catalogue::{LanguageOptionId, ValidatedCatalogue};
use crate::domain::language_set::{
    LanguageSet, LanguageSetError, LanguageSetRole, LanguageSetVersion, MAX_TARGET_LANGUAGES,
};

/// Owner-authenticated mutation request. `AccountBindingId` is deliberately absent.
#[derive(Clone, PartialEq, Eq)]
pub struct MutateLanguageProfileCommand {
    product_user_id: ProductUserId,
    operation_id: ProfileOperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    correlation_id: ProfileCorrelationId,
    observed_version: Option<u32>,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl MutateLanguageProfileCommand {
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "command mirrors the TypeSpec mutation body plus authenticated owner"
    )]
    pub fn new(
        product_user_id: ProductUserId,
        operation_id: ProfileOperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        correlation_id: ProfileCorrelationId,
        observed_version: Option<u32>,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: Vec<LanguageOptionId>,
    ) -> Self {
        Self {
            product_user_id,
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
            observed_version,
            native_option_id,
            learning_option_id,
            target_option_ids,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> ProfileOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> ProfileCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn observed_version(&self) -> Option<u32> {
        self.observed_version
    }

    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }

    fn observed_language_set_version(
        &self,
    ) -> Result<Option<LanguageSetVersion>, MutateLanguageProfileError> {
        self.observed_version
            .map(|value| {
                LanguageSetVersion::new(u64::from(value)).map_err(|_| {
                    MutateLanguageProfileError::LanguageSetVersionConflict {
                        current_version: None,
                    }
                })
            })
            .transpose()
    }

    fn audit_operation_id(&self) -> ProfileAuditOperationId {
        ProfileAuditOperationId::from_bytes(self.operation_id.as_bytes())
    }

    fn audit_correlation_id(&self) -> ProfileAuditCorrelationId {
        ProfileAuditCorrelationId::from_bytes(self.correlation_id.as_bytes())
    }
}

impl fmt::Debug for MutateLanguageProfileCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MutateLanguageProfileCommand")
            .field("authorization_context", &"REDACTED")
            .field("observed_version", &self.observed_version)
            .field("target_count", &self.target_option_ids.len())
            .finish()
    }
}

/// Locked profile head observed after the operation row lock.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LockedProfileHead {
    account_binding_id: AccountBindingId,
    active_language_set_id: Option<LanguageSetId>,
    active_version: u64,
}

impl LockedProfileHead {
    #[must_use]
    pub const fn new(
        account_binding_id: AccountBindingId,
        active_language_set_id: Option<LanguageSetId>,
        active_version: u64,
    ) -> Self {
        Self {
            account_binding_id,
            active_language_set_id,
            active_version,
        }
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn active_language_set_id(self) -> Option<LanguageSetId> {
        self.active_language_set_id
    }

    #[must_use]
    pub const fn active_version(self) -> u64 {
        self.active_version
    }
}

impl fmt::Debug for LockedProfileHead {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LockedProfileHead")
            .field("account_binding_id", &"REDACTED")
            .field("active_language_set_id", &self.active_language_set_id)
            .field("active_version", &self.active_version)
            .finish()
    }
}

/// Operation classification after the operation row lock, expiry check, and
/// operation/head binding comparison. Replay-or-reuse is not exposed when those
/// bindings diverge.
#[derive(Clone, PartialEq, Eq)]
pub enum ClassifiedMutation {
    Fresh {
        operation_binding: AccountBindingId,
    },
    Replay {
        operation_binding: AccountBindingId,
        replay: ReplayedMutation,
    },
    IdentifierReused,
    Expired,
    IntegrityUnavailable,
}

impl fmt::Debug for ClassifiedMutation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fresh { .. } => formatter
                .debug_struct("Fresh")
                .field("operation_binding", &"REDACTED")
                .finish(),
            Self::Replay { replay, .. } => formatter
                .debug_struct("Replay")
                .field("operation_binding", &"REDACTED")
                .field("replay", replay)
                .finish(),
            Self::IdentifierReused => formatter.write_str("IdentifierReused"),
            Self::Expired => formatter.write_str("Expired"),
            Self::IntegrityUnavailable => formatter.write_str("IntegrityUnavailable"),
        }
    }
}

/// Stored logical result returned for an exact payload retry before expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayedMutation {
    Accepted {
        language_set_id: LanguageSetId,
        version: LanguageSetVersion,
        completed_at: ServerInstant,
        created_first_language_set: bool,
    },
    Unchanged {
        language_set_id: LanguageSetId,
        version: LanguageSetVersion,
        completed_at: ServerInstant,
    },
    VersionConflict {
        current_version: Option<u32>,
        completed_at: ServerInstant,
    },
    ValidationFailed {
        error_code: Box<str>,
        completed_at: ServerInstant,
    },
}

/// Identifiers for a same-transaction `FirstLanguageSetAcceptedV1` append.
///
/// Persistence assigns the immutable `language_set_id` after insert. This value carries
/// only already-known operation identifiers. Selected language values and
/// `AccountBindingId` cannot be supplied.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FirstLanguageSetAcceptedAppend {
    operation_id: [u8; 16],
    onboarding_session_id: [u8; 16],
    document_id: [u8; 16],
    correlation_id: [u8; 16],
}

impl FirstLanguageSetAcceptedAppend {
    #[must_use]
    fn from_command(command: &MutateLanguageProfileCommand) -> Self {
        Self {
            operation_id: command.operation_id().as_bytes(),
            onboarding_session_id: command.onboarding_session_id().as_bytes(),
            document_id: command.document_id().as_bytes(),
            correlation_id: command.correlation_id().as_bytes(),
        }
    }

    #[must_use]
    pub const fn operation_id(self) -> [u8; 16] {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> [u8; 16] {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> [u8; 16] {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> [u8; 16] {
        self.correlation_id
    }
}

impl fmt::Debug for FirstLanguageSetAcceptedAppend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirstLanguageSetAcceptedAppend")
            .field("identifiers", &"REDACTED")
            .field("event_type", &"FirstLanguageSetAcceptedV1")
            .finish()
    }
}

/// First-use terminal persistence after the operation and head are locked.
pub enum FirstUsePersistence {
    Accepted {
        language_set: LanguageSet,
        audit: AppendProfileAuditRecord,
        first_language_set_accepted: Option<FirstLanguageSetAcceptedAppend>,
    },
    Unchanged {
        current_set: LanguageSet,
        language_set_id: LanguageSetId,
        audit: AppendProfileAuditRecord,
    },
    Rejected {
        rejection: ProfileMutationRejection,
        audit: AppendProfileAuditRecord,
    },
    VersionConflict {
        current_version: u32,
        audit: AppendProfileAuditRecord,
    },
}

/// How a first-use terminal write should be projected after commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistedMutationKind {
    Accepted { created_first_language_set: bool },
    Unchanged,
}

/// Snapshot required to project an accepted or unchanged public result.
#[derive(Clone, PartialEq, Eq)]
pub struct PersistedProfileMutation {
    kind: PersistedMutationKind,
    account_binding_id: AccountBindingId,
    language_set: StoredImmutableLanguageSet,
    updated_at: ServerInstant,
    completed_at: ServerInstant,
}

impl PersistedProfileMutation {
    #[must_use]
    pub const fn new(
        kind: PersistedMutationKind,
        account_binding_id: AccountBindingId,
        language_set: StoredImmutableLanguageSet,
        updated_at: ServerInstant,
        completed_at: ServerInstant,
    ) -> Self {
        Self {
            kind,
            account_binding_id,
            language_set,
            updated_at,
            completed_at,
        }
    }
}

impl fmt::Debug for PersistedProfileMutation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistedProfileMutation")
            .field("kind", &self.kind)
            .field("account_binding_id", &"REDACTED")
            .field("language_set", &self.language_set)
            .field("updated_at", &self.updated_at)
            .field("completed_at", &self.completed_at)
            .finish()
    }
}

/// Result of persisting a first-use terminal operation.
#[derive(Clone, PartialEq, Eq)]
pub enum FirstUseCommit {
    Success(PersistedProfileMutation),
    Rejected(ProfileMutationRejection),
    VersionConflict { current_version: Option<u32> },
}

/// Owner-scoped language set plus the public head binding used for replay projection.
#[derive(Clone, PartialEq, Eq)]
pub struct LoadedMutationProfile {
    account_binding_id: AccountBindingId,
    language_set: StoredImmutableLanguageSet,
    updated_at: ServerInstant,
}

impl LoadedMutationProfile {
    #[must_use]
    pub const fn new(
        account_binding_id: AccountBindingId,
        language_set: StoredImmutableLanguageSet,
        updated_at: ServerInstant,
    ) -> Self {
        Self {
            account_binding_id,
            language_set,
            updated_at,
        }
    }
}

impl fmt::Debug for LoadedMutationProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoadedMutationProfile")
            .field("account_binding_id", &"REDACTED")
            .field("language_set", &self.language_set)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Bounded persistence failures without owner, binding, or payload values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileMutationPersistenceError {
    #[error("profile mutation persistence is unavailable")]
    Unavailable,
    #[error("profile operation was not found")]
    NotFound,
    #[error("profile mutation persistence conflicted")]
    Conflict,
    #[error("profile mutation input is invalid")]
    InvalidInput,
    #[error("stored profile mutation state is invalid")]
    CorruptStoredState,
}

/// Caller-owned mutation session that preserves operation-then-head lock order.
#[async_trait]
pub trait ProfileMutationSession: Send {
    async fn classify_operation(
        &mut self,
        command: &MutateLanguageProfileCommand,
    ) -> Result<ClassifiedMutation, ProfileMutationPersistenceError>;

    async fn lock_head(&mut self) -> Result<LockedProfileHead, ProfileMutationPersistenceError>;

    async fn load_head(&mut self) -> Result<LockedProfileHead, ProfileMutationPersistenceError>;

    async fn load_language_set(
        &mut self,
        language_set_id: LanguageSetId,
    ) -> Result<LoadedMutationProfile, ProfileMutationPersistenceError>;

    async fn persist_first_use(
        &mut self,
        persistence: FirstUsePersistence,
    ) -> Result<FirstUseCommit, ProfileMutationPersistenceError>;

    async fn commit(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError>;

    async fn abort(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError>;
}

/// Opens one mutation session bound to the authenticated owner.
#[async_trait]
pub trait ProfileMutationSessionFactory: Send + Sync {
    async fn open(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Box<dyn ProfileMutationSession>, ProfileMutationPersistenceError>;
}

/// Public success outcomes. Replay of a prior logical success stays in this enum.
///
/// `exact_replay` is a bounded classification for FR-OBS-002 mutation-retry
/// instrumentation. HTTP TypeSpec envelopes ignore it and keep first-use and
/// replay responses identical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutateLanguageProfileResult {
    Accepted {
        profile: ActiveLanguageProfile,
        terminal_at: ServerInstant,
        created_first_language_set: bool,
        exact_replay: bool,
    },
    Unchanged {
        profile: ActiveLanguageProfile,
        terminal_at: ServerInstant,
        exact_replay: bool,
    },
}

impl MutateLanguageProfileResult {
    #[must_use]
    pub const fn profile(&self) -> &ActiveLanguageProfile {
        match self {
            Self::Accepted { profile, .. } | Self::Unchanged { profile, .. } => profile,
        }
    }

    #[must_use]
    pub const fn terminal_at(&self) -> ServerInstant {
        match self {
            Self::Accepted { terminal_at, .. } | Self::Unchanged { terminal_at, .. } => {
                *terminal_at
            }
        }
    }

    /// True when this success is an exact replay of a stored terminal result.
    #[must_use]
    pub const fn exact_replay(&self) -> bool {
        match self {
            Self::Accepted { exact_replay, .. } | Self::Unchanged { exact_replay, .. } => {
                *exact_replay
            }
        }
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MutateLanguageProfileError {
    #[error("language profile operation was not found")]
    ResourceNotFound,
    #[error("profile operation has expired")]
    OperationExpired,
    #[error("profile operation identifier was reused")]
    OperationIdentifierReused,
    #[error("language set version conflicted")]
    LanguageSetVersionConflict { current_version: Option<u32> },
    #[error("language profile mutation was rejected")]
    ValidationFailed(ProfileMutationRejection),
    #[error("account access is unavailable")]
    AccountAccessUnavailable,
    #[error("language profile mutation is unavailable")]
    Unavailable,
    #[error("language catalogue is unavailable")]
    CatalogueUnavailable,
    #[error("profile mutation audit is unavailable")]
    AuditPersistenceUnavailable,
    #[error("stored language profile is invalid")]
    CorruptStoredState,
}

/// Mutates the authenticated owner's language profile through one locked operation.
#[derive(Clone)]
pub struct MutateLanguageProfile {
    sessions: Arc<dyn ProfileMutationSessionFactory>,
    catalogues: Arc<dyn CatalogueRepository>,
    audit_policy: ProfileAuditPolicy,
}

impl MutateLanguageProfile {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn ProfileMutationSessionFactory>,
        catalogues: Arc<dyn CatalogueRepository>,
        audit_policy: ProfileAuditPolicy,
    ) -> Self {
        Self {
            sessions,
            catalogues,
            audit_policy,
        }
    }

    /// Apply one owner-authenticated mutation. The request body cannot supply binding.
    pub async fn mutate(
        &self,
        command: MutateLanguageProfileCommand,
    ) -> Result<MutateLanguageProfileResult, MutateLanguageProfileError> {
        let mut session = self
            .sessions
            .open(command.product_user_id())
            .await
            .map_err(map_persistence_error)?;
        let classified = match session.classify_operation(&command).await {
            Ok(classified) => classified,
            Err(ProfileMutationPersistenceError::NotFound) => {
                // Release the operation-row FOR UPDATE taken during classification so a
                // subsequent wrong-owner retry stays non-enumerating (FM-OWN-001).
                session.abort().await.map_err(map_persistence_error)?;
                return Err(MutateLanguageProfileError::ResourceNotFound);
            }
            Err(error) => return Err(map_persistence_error(error)),
        };

        match classified {
            ClassifiedMutation::Expired => {
                session.abort().await.map_err(map_persistence_error)?;
                self.record_independent_expired(&command).await?;
                Err(MutateLanguageProfileError::OperationExpired)
            }
            ClassifiedMutation::IntegrityUnavailable => {
                session.abort().await.map_err(map_persistence_error)?;
                self.record_independent_integrity(&command).await?;
                Err(MutateLanguageProfileError::AccountAccessUnavailable)
            }
            ClassifiedMutation::IdentifierReused => {
                session.abort().await.map_err(map_persistence_error)?;
                self.record_independent_reused(&command).await?;
                Err(MutateLanguageProfileError::OperationIdentifierReused)
            }
            ClassifiedMutation::Replay {
                operation_binding,
                replay,
            } => {
                self.finish_replay(session, &command, operation_binding, replay)
                    .await
            }
            ClassifiedMutation::Fresh { operation_binding } => {
                self.finish_first_use(session, &command, operation_binding)
                    .await
            }
        }
    }

    async fn finish_replay(
        &self,
        mut session: Box<dyn ProfileMutationSession>,
        command: &MutateLanguageProfileCommand,
        operation_binding: AccountBindingId,
        replay: ReplayedMutation,
    ) -> Result<MutateLanguageProfileResult, MutateLanguageProfileError> {
        let head = session.load_head().await.map_err(map_persistence_error)?;
        if head.account_binding_id() != operation_binding {
            session.abort().await.map_err(map_persistence_error)?;
            self.record_independent_integrity(command).await?;
            return Err(MutateLanguageProfileError::AccountAccessUnavailable);
        }
        let outcome = match replay {
            ReplayedMutation::Accepted {
                language_set_id,
                completed_at,
                created_first_language_set,
                ..
            } => {
                let loaded = session
                    .load_language_set(language_set_id)
                    .await
                    .map_err(map_persistence_error)?;
                ReplayFinish::Accepted {
                    loaded,
                    completed_at,
                    created_first_language_set,
                }
            }
            ReplayedMutation::Unchanged {
                language_set_id,
                completed_at,
                ..
            } => {
                let loaded = session
                    .load_language_set(language_set_id)
                    .await
                    .map_err(map_persistence_error)?;
                ReplayFinish::Unchanged {
                    loaded,
                    completed_at,
                }
            }
            ReplayedMutation::VersionConflict {
                current_version, ..
            } => ReplayFinish::VersionConflict { current_version },
            ReplayedMutation::ValidationFailed { error_code, .. } => {
                ReplayFinish::ValidationFailed { error_code }
            }
        };
        session.commit().await.map_err(map_persistence_error)?;
        match outcome {
            ReplayFinish::Accepted {
                loaded,
                completed_at,
                created_first_language_set,
            } => {
                let profile = self
                    .project_profile(
                        loaded.account_binding_id,
                        &loaded.language_set,
                        completed_at,
                    )
                    .await?;
                Ok(MutateLanguageProfileResult::Accepted {
                    profile,
                    terminal_at: completed_at,
                    created_first_language_set,
                    exact_replay: true,
                })
            }
            ReplayFinish::Unchanged {
                loaded,
                completed_at,
            } => {
                let profile = self
                    .project_profile(
                        loaded.account_binding_id,
                        &loaded.language_set,
                        completed_at,
                    )
                    .await?;
                Ok(MutateLanguageProfileResult::Unchanged {
                    profile,
                    terminal_at: completed_at,
                    exact_replay: true,
                })
            }
            ReplayFinish::VersionConflict { current_version } => {
                Err(MutateLanguageProfileError::LanguageSetVersionConflict { current_version })
            }
            ReplayFinish::ValidationFailed { error_code } => {
                Err(MutateLanguageProfileError::ValidationFailed(
                    rejection_from_code(error_code.as_ref())?,
                ))
            }
        }
    }

    async fn finish_first_use(
        &self,
        mut session: Box<dyn ProfileMutationSession>,
        command: &MutateLanguageProfileCommand,
        operation_binding: AccountBindingId,
    ) -> Result<MutateLanguageProfileResult, MutateLanguageProfileError> {
        let head = session.lock_head().await.map_err(map_persistence_error)?;
        if head.account_binding_id() != operation_binding {
            session.abort().await.map_err(map_persistence_error)?;
            self.record_independent_integrity(command).await?;
            return Err(MutateLanguageProfileError::AccountAccessUnavailable);
        }

        let current_set = match head.active_language_set_id() {
            Some(language_set_id) => Some(
                session
                    .load_language_set(language_set_id)
                    .await
                    .map_err(map_persistence_error)?,
            ),
            None => None,
        };

        let persistence = match self
            .decide_first_use(
                command,
                &head,
                current_set.as_ref().map(|loaded| &loaded.language_set),
            )
            .await
        {
            Ok(persistence) => persistence,
            Err(error) => {
                session.abort().await.map_err(map_persistence_error)?;
                return Err(error);
            }
        };

        let commit = match session.persist_first_use(persistence).await {
            Ok(commit) => commit,
            Err(error) => {
                session.abort().await.map_err(map_persistence_error)?;
                return Err(map_persistence_error(error));
            }
        };
        session.commit().await.map_err(map_persistence_error)?;
        match commit {
            FirstUseCommit::Success(snapshot) => self.project_success(snapshot).await,
            FirstUseCommit::Rejected(rejection) => {
                Err(MutateLanguageProfileError::ValidationFailed(rejection))
            }
            FirstUseCommit::VersionConflict { current_version } => {
                Err(MutateLanguageProfileError::LanguageSetVersionConflict { current_version })
            }
        }
    }

    async fn decide_first_use(
        &self,
        command: &MutateLanguageProfileCommand,
        head: &LockedProfileHead,
        current_set: Option<&StoredImmutableLanguageSet>,
    ) -> Result<FirstUsePersistence, MutateLanguageProfileError> {
        let observed = command.observed_language_set_version()?;
        if let Some(stored) = current_set {
            if same_normalized_selection(stored, command) {
                let (accepted_catalogue, _) = self.published_catalogues_for(stored).await?;
                let current_language_set = LanguageSet::try_accept(
                    stored.version(),
                    &accepted_catalogue,
                    stored.native_option_id(),
                    stored.learning_option_id(),
                    stored.target_option_ids().iter().copied(),
                )
                .map_err(|_| MutateLanguageProfileError::CorruptStoredState)?;
                let audit = self
                    .audit_policy
                    .build_mutation_unchanged_record(
                        command.product_user_id(),
                        command.audit_operation_id(),
                        Some(command.audit_correlation_id()),
                        observed,
                        &current_language_set,
                    )
                    .map_err(map_audit_build_error)?;
                return Ok(FirstUsePersistence::Unchanged {
                    current_set: current_language_set,
                    language_set_id: stored.language_set_id(),
                    audit,
                });
            }
            if observed != Some(stored.version()) {
                return self.version_conflict_persistence(
                    command,
                    observed,
                    u32::try_from(stored.version().get())
                        .map_err(|_| MutateLanguageProfileError::CorruptStoredState)?,
                );
            }
            let next = stored
                .version()
                .next()
                .map_err(|_| MutateLanguageProfileError::CorruptStoredState)?;
            return self.accept_or_reject_persistence(command, next).await;
        }

        if head.active_version() != 0 || head.active_language_set_id().is_some() {
            return Err(MutateLanguageProfileError::CorruptStoredState);
        }
        if observed.is_some() {
            return self.version_conflict_persistence(command, observed, 0);
        }
        self.accept_or_reject_persistence(command, LanguageSetVersion::FIRST)
            .await
    }

    async fn accept_or_reject_persistence(
        &self,
        command: &MutateLanguageProfileCommand,
        version: LanguageSetVersion,
    ) -> Result<FirstUsePersistence, MutateLanguageProfileError> {
        let catalogue = self.load_current_catalogue().await?;
        if let Some(rejection) = selection_shape_rejection(command) {
            let audit = self
                .audit_policy
                .build_mutation_rejected_record(
                    command.product_user_id(),
                    command.audit_operation_id(),
                    Some(command.audit_correlation_id()),
                    rejection,
                )
                .map_err(map_audit_build_error)?;
            return Ok(FirstUsePersistence::Rejected { rejection, audit });
        }
        match LanguageSet::try_accept(
            version,
            &catalogue,
            command.native_option_id(),
            command.learning_option_id(),
            command.target_option_ids().iter().copied(),
        ) {
            Ok(language_set) => {
                let audit = self
                    .audit_policy
                    .build_mutation_accepted_record(
                        command.product_user_id(),
                        command.audit_operation_id(),
                        Some(command.audit_correlation_id()),
                        command.observed_language_set_version()?,
                        &language_set,
                    )
                    .map_err(map_audit_build_error)?;
                Ok(FirstUsePersistence::Accepted {
                    language_set,
                    audit,
                    first_language_set_accepted: (version == LanguageSetVersion::FIRST)
                        .then(|| FirstLanguageSetAcceptedAppend::from_command(command)),
                })
            }
            Err(error) => {
                let rejection = map_language_set_error(error);
                let audit = self
                    .audit_policy
                    .build_mutation_rejected_record(
                        command.product_user_id(),
                        command.audit_operation_id(),
                        Some(command.audit_correlation_id()),
                        rejection,
                    )
                    .map_err(map_audit_build_error)?;
                Ok(FirstUsePersistence::Rejected { rejection, audit })
            }
        }
    }

    fn version_conflict_persistence(
        &self,
        command: &MutateLanguageProfileCommand,
        observed: Option<LanguageSetVersion>,
        current_version: u32,
    ) -> Result<FirstUsePersistence, MutateLanguageProfileError> {
        let audit_current = if current_version == 0 {
            None
        } else {
            Some(
                LanguageSetVersion::new(u64::from(current_version))
                    .map_err(|_| MutateLanguageProfileError::CorruptStoredState)?,
            )
        };
        let audit = self
            .audit_policy
            .build_mutation_version_conflict_record(
                command.product_user_id(),
                command.audit_operation_id(),
                Some(command.audit_correlation_id()),
                observed,
                audit_current,
            )
            .map_err(map_audit_build_error)?;
        Ok(FirstUsePersistence::VersionConflict {
            current_version,
            audit,
        })
    }

    async fn project_success(
        &self,
        snapshot: PersistedProfileMutation,
    ) -> Result<MutateLanguageProfileResult, MutateLanguageProfileError> {
        let profile = self
            .project_profile(
                snapshot.account_binding_id,
                &snapshot.language_set,
                snapshot.updated_at,
            )
            .await?;
        match snapshot.kind {
            PersistedMutationKind::Accepted {
                created_first_language_set,
            } => Ok(MutateLanguageProfileResult::Accepted {
                profile,
                terminal_at: snapshot.completed_at,
                created_first_language_set,
                exact_replay: false,
            }),
            PersistedMutationKind::Unchanged => Ok(MutateLanguageProfileResult::Unchanged {
                profile,
                terminal_at: snapshot.completed_at,
                exact_replay: false,
            }),
        }
    }

    async fn project_profile(
        &self,
        account_binding_id: AccountBindingId,
        stored: &StoredImmutableLanguageSet,
        updated_at: ServerInstant,
    ) -> Result<ActiveLanguageProfile, MutateLanguageProfileError> {
        let (accepted_catalogue, current_catalogue) = self.published_catalogues_for(stored).await?;
        project_stored_language_set(
            account_binding_id,
            stored,
            updated_at,
            &accepted_catalogue,
            &current_catalogue,
        )
        .map_err(map_projection_error)
    }

    /// Reconstruct stored selections against the accepted snapshot; annotate from current.
    async fn published_catalogues_for(
        &self,
        stored: &StoredImmutableLanguageSet,
    ) -> Result<(ValidatedCatalogue, ValidatedCatalogue), MutateLanguageProfileError> {
        let current_catalogue = self.load_current_catalogue().await?;
        let accepted_catalogue =
            if current_catalogue.catalogue_version() == stored.accepted_catalogue_version() {
                current_catalogue.clone()
            } else {
                self.catalogues
                    .load_published_version(stored.accepted_catalogue_version())
                    .await
                    .map_err(map_catalogue_error)?
                    .ok_or(MutateLanguageProfileError::CorruptStoredState)?
            };
        Ok((accepted_catalogue, current_catalogue))
    }

    async fn load_current_catalogue(
        &self,
    ) -> Result<ValidatedCatalogue, MutateLanguageProfileError> {
        self.catalogues
            .load_active_published_catalogue()
            .await
            .map_err(map_catalogue_error)?
            .ok_or(MutateLanguageProfileError::CatalogueUnavailable)
    }

    async fn record_independent_expired(
        &self,
        command: &MutateLanguageProfileCommand,
    ) -> Result<(), MutateLanguageProfileError> {
        self.audit_policy
            .record_mutation_expired(
                command.product_user_id(),
                command.audit_operation_id(),
                Some(command.audit_correlation_id()),
            )
            .await
            .map_err(map_audit_error)
    }

    async fn record_independent_reused(
        &self,
        command: &MutateLanguageProfileCommand,
    ) -> Result<(), MutateLanguageProfileError> {
        self.audit_policy
            .record_mutation_reused(
                command.product_user_id(),
                command.audit_operation_id(),
                Some(command.audit_correlation_id()),
            )
            .await
            .map_err(map_audit_error)
    }

    async fn record_independent_integrity(
        &self,
        command: &MutateLanguageProfileCommand,
    ) -> Result<(), MutateLanguageProfileError> {
        self.audit_policy
            .record_mutation_rejected(
                command.product_user_id(),
                command.audit_operation_id(),
                Some(command.audit_correlation_id()),
                ProfileMutationRejection::IntegrityUnavailable,
            )
            .await
            .map_err(map_audit_error)
    }
}

enum ReplayFinish {
    Accepted {
        loaded: LoadedMutationProfile,
        completed_at: ServerInstant,
        created_first_language_set: bool,
    },
    Unchanged {
        loaded: LoadedMutationProfile,
        completed_at: ServerInstant,
    },
    VersionConflict {
        current_version: Option<u32>,
    },
    ValidationFailed {
        error_code: Box<str>,
    },
}

fn selection_shape_rejection(
    command: &MutateLanguageProfileCommand,
) -> Option<ProfileMutationRejection> {
    let target_count = command.target_option_ids().len();
    if target_count == 0 {
        Some(ProfileMutationRejection::TargetLanguageRequired)
    } else if target_count > MAX_TARGET_LANGUAGES {
        Some(ProfileMutationRejection::TargetLanguageLimitExceeded)
    } else {
        None
    }
}

fn same_normalized_selection(
    stored: &StoredImmutableLanguageSet,
    command: &MutateLanguageProfileCommand,
) -> bool {
    let mut stored_targets = stored.target_option_ids().to_vec();
    let mut command_targets = command.target_option_ids().to_vec();
    stored_targets.sort_unstable();
    command_targets.sort_unstable();
    stored.native_option_id() == command.native_option_id()
        && stored.learning_option_id() == command.learning_option_id()
        && stored_targets == command_targets
}

fn map_language_set_error(error: LanguageSetError) -> ProfileMutationRejection {
    match error {
        LanguageSetError::TargetLanguageRequired => {
            ProfileMutationRejection::TargetLanguageRequired
        }
        LanguageSetError::TargetLanguageLimitExceeded => {
            ProfileMutationRejection::TargetLanguageLimitExceeded
        }
        LanguageSetError::DuplicateTargetLanguage => {
            ProfileMutationRejection::DuplicateTargetLanguage
        }
        LanguageSetError::NativeLanguageIsTarget => {
            ProfileMutationRejection::NativeLanguageIsTarget
        }
        LanguageSetError::UnsupportedLanguage { role } => match role {
            LanguageSetRole::Native => ProfileMutationRejection::UnsupportedLanguage,
            LanguageSetRole::Learning => ProfileMutationRejection::UnsupportedLanguage,
            LanguageSetRole::Target => ProfileMutationRejection::UnsupportedLanguage,
        },
        LanguageSetError::WritingSystemRequired { .. } => {
            ProfileMutationRejection::WritingSystemRequired
        }
        LanguageSetError::InvalidZeroVersion | LanguageSetError::VersionOverflow => {
            ProfileMutationRejection::IntegrityUnavailable
        }
    }
}

fn rejection_from_code(code: &str) -> Result<ProfileMutationRejection, MutateLanguageProfileError> {
    match code {
        "native_language_required" => Ok(ProfileMutationRejection::NativeLanguageRequired),
        "learning_language_required" => Ok(ProfileMutationRejection::LearningLanguageRequired),
        "native_language_is_target" => Ok(ProfileMutationRejection::NativeLanguageIsTarget),
        "target_language_required" => Ok(ProfileMutationRejection::TargetLanguageRequired),
        "target_language_limit_exceeded" => {
            Ok(ProfileMutationRejection::TargetLanguageLimitExceeded)
        }
        "duplicate_target_language" => Ok(ProfileMutationRejection::DuplicateTargetLanguage),
        "unsupported_language" => Ok(ProfileMutationRejection::UnsupportedLanguage),
        "writing_system_required" => Ok(ProfileMutationRejection::WritingSystemRequired),
        "input_limit_exceeded" => Ok(ProfileMutationRejection::InputLimitExceeded),
        _ => Err(MutateLanguageProfileError::CorruptStoredState),
    }
}

fn map_persistence_error(error: ProfileMutationPersistenceError) -> MutateLanguageProfileError {
    match error {
        ProfileMutationPersistenceError::Unavailable => MutateLanguageProfileError::Unavailable,
        ProfileMutationPersistenceError::NotFound => MutateLanguageProfileError::ResourceNotFound,
        ProfileMutationPersistenceError::Conflict => {
            MutateLanguageProfileError::AccountAccessUnavailable
        }
        ProfileMutationPersistenceError::InvalidInput => MutateLanguageProfileError::Unavailable,
        ProfileMutationPersistenceError::CorruptStoredState => {
            MutateLanguageProfileError::CorruptStoredState
        }
    }
}

fn map_catalogue_error(error: CatalogueRepositoryError) -> MutateLanguageProfileError {
    match error {
        CatalogueRepositoryError::Unavailable => MutateLanguageProfileError::CatalogueUnavailable,
        CatalogueRepositoryError::VersionConflict
        | CatalogueRepositoryError::DigestConflict
        | CatalogueRepositoryError::StableIdentityConflict
        | CatalogueRepositoryError::PublicationConflict
        | CatalogueRepositoryError::CorruptStoredCatalogue => {
            MutateLanguageProfileError::CorruptStoredState
        }
    }
}

fn map_projection_error(error: ReadLanguageProfileError) -> MutateLanguageProfileError {
    match error {
        ReadLanguageProfileError::ResourceNotFound => MutateLanguageProfileError::ResourceNotFound,
        ReadLanguageProfileError::Unavailable => MutateLanguageProfileError::Unavailable,
        ReadLanguageProfileError::CatalogueUnavailable => {
            MutateLanguageProfileError::CatalogueUnavailable
        }
        ReadLanguageProfileError::CorruptStoredState => {
            MutateLanguageProfileError::CorruptStoredState
        }
    }
}

fn map_audit_error(error: ProfileAuditError) -> MutateLanguageProfileError {
    match error {
        ProfileAuditError::Unavailable => MutateLanguageProfileError::AuditPersistenceUnavailable,
        ProfileAuditError::InvalidRecord => MutateLanguageProfileError::AccountAccessUnavailable,
    }
}

fn map_audit_build_error(error: ProfileAuditError) -> MutateLanguageProfileError {
    map_audit_error(error)
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::super::ports::catalogue_repository::CataloguePublicationResult;
    use super::super::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended,
    };
    use super::*;
    use crate::domain::catalogue::{CatalogueInput, LanguageOptionInput, RoleSupport};

    #[derive(Clone)]
    struct FakeCatalogues {
        current: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
    }

    #[async_trait]
    impl CatalogueRepository for FakeCatalogues {
        async fn load_active_published_catalogue(
            &self,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.current.clone()
        }

        async fn load_published_version(
            &self,
            _catalogue_version: crate::domain::catalogue::CatalogueVersion,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.current.clone()
        }

        async fn load_current_option_support(
            &self,
            language_option_id: LanguageOptionId,
        ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
            Ok(self.current.as_ref().ok().and_then(|catalogue| {
                catalogue.as_ref().and_then(|catalogue| {
                    catalogue
                        .options()
                        .iter()
                        .find(|option| option.language_option_id() == language_option_id)
                        .map(|option| option.role_support())
                })
            }))
        }

        async fn publish(
            &self,
            _catalogue: &ValidatedCatalogue,
        ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }
    }

    struct RecordingAudit {
        calls: Arc<Mutex<Vec<&'static str>>>,
        records: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        result: Result<ProfileAuditAppended, ProfileAuditError>,
    }

    #[async_trait]
    impl ProfileAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
            self.calls.lock().expect("calls lock").push("audit");
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    struct FakeSession {
        calls: Arc<Mutex<Vec<&'static str>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        outbox: Arc<Mutex<Vec<FirstLanguageSetAcceptedAppend>>>,
        classify: ClassifiedMutation,
        head: Result<LockedProfileHead, ProfileMutationPersistenceError>,
        loaded: Result<LoadedMutationProfile, ProfileMutationPersistenceError>,
        persist: Result<FirstUseCommit, ProfileMutationPersistenceError>,
        commit_result: Result<(), ProfileMutationPersistenceError>,
    }

    #[async_trait]
    impl ProfileMutationSession for FakeSession {
        async fn classify_operation(
            &mut self,
            _command: &MutateLanguageProfileCommand,
        ) -> Result<ClassifiedMutation, ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("operation");
            Ok(self.classify.clone())
        }

        async fn lock_head(
            &mut self,
        ) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("head");
            self.head
        }

        async fn load_head(
            &mut self,
        ) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("load_head");
            self.head
        }

        async fn load_language_set(
            &mut self,
            _language_set_id: LanguageSetId,
        ) -> Result<LoadedMutationProfile, ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("load_set");
            self.loaded.clone()
        }

        async fn persist_first_use(
            &mut self,
            persistence: FirstUsePersistence,
        ) -> Result<FirstUseCommit, ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("persist");
            match persistence {
                FirstUsePersistence::Rejected { rejection, audit } => {
                    self.audits.lock().expect("audits lock").push(audit);
                    Ok(FirstUseCommit::Rejected(rejection))
                }
                FirstUsePersistence::VersionConflict {
                    current_version,
                    audit,
                } => {
                    self.audits.lock().expect("audits lock").push(audit);
                    Ok(FirstUseCommit::VersionConflict {
                        current_version: Some(current_version).filter(|value| *value > 0),
                    })
                }
                FirstUsePersistence::Accepted {
                    first_language_set_accepted,
                    ..
                } => {
                    if let Some(append) = first_language_set_accepted {
                        self.outbox.lock().expect("outbox lock").push(append);
                        self.calls.lock().expect("calls lock").push("outbox");
                    }
                    self.persist.clone()
                }
                FirstUsePersistence::Unchanged { .. } => self.persist.clone(),
            }
        }

        async fn commit(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("commit");
            self.commit_result
        }

        async fn abort(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
            self.calls.lock().expect("calls lock").push("abort");
            Ok(())
        }
    }

    struct FakeFactory {
        session: Mutex<Option<FakeSession>>,
    }

    #[async_trait]
    impl ProfileMutationSessionFactory for FakeFactory {
        async fn open(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Box<dyn ProfileMutationSession>, ProfileMutationPersistenceError> {
            Ok(Box::new(
                self.session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("one session"),
            ))
        }
    }

    const NATIVE_ID: &str = "10000000-0000-4000-8000-000000000001";
    const LEARNING_ID: &str = "20000000-0000-4000-8000-000000000002";
    const TARGET_ID: &str = "30000000-0000-4000-8000-000000000003";
    const TARGET_ID_B: &str = "40000000-0000-4000-8000-000000000004";

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed))
            .expect("synthetic binding")
    }

    fn option(
        id: &str,
        tag: &str,
        native_supported: bool,
        learning_supported: bool,
        target_supported: bool,
    ) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: id.to_owned(),
            language_subtag: tag.to_owned(),
            script_subtag: None,
            region_subtag: None,
            bcp47_tag: tag.to_owned(),
            direction: "ltr".to_owned(),
            native_supported,
            learning_supported,
            target_supported,
            requires_script_selection: false,
            localized_name_key: format!("language.{tag}.name"),
            autonym_nfc: tag.to_uppercase(),
        }
    }

    fn catalogue() -> ValidatedCatalogue {
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 1,
            content_digest: String::new(),
            options: vec![
                option(NATIVE_ID, "en", true, false, false),
                option(LEARNING_ID, "es", false, true, false),
                option(TARGET_ID, "de", false, false, true),
                option(TARGET_ID_B, "fr", false, false, true),
            ],
        }
        .with_recomputed_digest()
        .expect("valid catalogue digest");
        ValidatedCatalogue::try_from_input(input).expect("valid catalogue")
    }

    fn command(observed_version: Option<u32>, target: &str) -> MutateLanguageProfileCommand {
        command_with_targets(
            observed_version,
            vec![LanguageOptionId::parse(target).expect("target")],
        )
    }

    fn command_with_targets(
        observed_version: Option<u32>,
        target_option_ids: Vec<LanguageOptionId>,
    ) -> MutateLanguageProfileCommand {
        MutateLanguageProfileCommand::new(
            ProductUserId::from_bytes(uuid_bytes(0x11)),
            ProfileOperationId::from_bytes(uuid_bytes(0x21)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x41)),
            ProfileCorrelationId::from_bytes(uuid_bytes(0x51)),
            observed_version,
            LanguageOptionId::parse(NATIVE_ID).expect("native"),
            LanguageOptionId::parse(LEARNING_ID).expect("learning"),
            target_option_ids,
        )
    }

    fn stored_set(version: u64, target: &str) -> StoredImmutableLanguageSet {
        StoredImmutableLanguageSet::new(
            LanguageSetId::from_bytes(uuid_bytes(0xbb)),
            LanguageSetVersion::new(version).expect("version"),
            crate::domain::catalogue::CatalogueVersion::new(1).expect("catalogue"),
            LanguageOptionId::parse(NATIVE_ID).expect("native"),
            LanguageOptionId::parse(LEARNING_ID).expect("learning"),
            vec![LanguageOptionId::parse(target).expect("target")],
        )
    }

    fn loaded_profile(account_binding_id: AccountBindingId) -> LoadedMutationProfile {
        LoadedMutationProfile::new(
            account_binding_id,
            stored_set(1, TARGET_ID),
            ServerInstant::from_unix_micros(9_000),
        )
    }

    fn success_snapshot(
        kind: PersistedMutationKind,
        account_binding_id: AccountBindingId,
        target: &str,
        version: u64,
    ) -> PersistedProfileMutation {
        PersistedProfileMutation::new(
            kind,
            account_binding_id,
            stored_set(version, target),
            ServerInstant::from_unix_micros(12_000),
            ServerInstant::from_unix_micros(11_000),
        )
    }

    struct Harness {
        service: MutateLanguageProfile,
        calls: Arc<Mutex<Vec<&'static str>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        outbox: Arc<Mutex<Vec<FirstLanguageSetAcceptedAppend>>>,
    }

    fn harness(
        classify: ClassifiedMutation,
        head: Result<LockedProfileHead, ProfileMutationPersistenceError>,
        loaded: Result<LoadedMutationProfile, ProfileMutationPersistenceError>,
        persist: Result<FirstUseCommit, ProfileMutationPersistenceError>,
        audit_result: Result<ProfileAuditAppended, ProfileAuditError>,
    ) -> Harness {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let session = FakeSession {
            calls: Arc::clone(&calls),
            audits: Arc::clone(&audits),
            outbox: Arc::clone(&outbox),
            classify,
            head,
            loaded,
            persist,
            commit_result: Ok(()),
        };
        let factory = Arc::new(FakeFactory {
            session: Mutex::new(Some(session)),
        });
        let catalogues = Arc::new(FakeCatalogues {
            current: Ok(Some(catalogue())),
        });
        let audit = Arc::new(RecordingAudit {
            calls: Arc::clone(&calls),
            records: Arc::clone(&audits),
            result: audit_result,
        });
        let policy = ProfileAuditPolicy::new(audit, "profile-audit-v1").expect("audit policy");
        Harness {
            service: MutateLanguageProfile::new(factory, catalogues, policy),
            calls,
            audits,
            outbox,
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory mutation future unexpectedly pending"),
        }
    }

    #[test]
    fn first_save_locks_operation_then_head_accepts_version_one_and_audits() {
        let account_binding_id = binding(0x61);
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(FirstUseCommit::Success(success_snapshot(
                PersistedMutationKind::Accepted {
                    created_first_language_set: true,
                },
                account_binding_id,
                TARGET_ID,
                1,
            ))),
            Ok(ProfileAuditAppended),
        );

        let result = ready(harness.service.mutate(command(None, TARGET_ID))).expect("first save");
        match result {
            MutateLanguageProfileResult::Accepted {
                created_first_language_set,
                exact_replay,
                profile,
                ..
            } => {
                assert!(created_first_language_set);
                assert!(!exact_replay);
                assert_eq!(profile.account_binding_id(), account_binding_id);
                assert_eq!(profile.version(), LanguageSetVersion::FIRST);
            }
            MutateLanguageProfileResult::Unchanged { .. } => panic!("first save must accept"),
        }
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "persist", "outbox", "commit"]
        );
        let outbox = harness.outbox.lock().expect("outbox lock");
        assert_eq!(outbox.len(), 1);
        let expected = command(None, TARGET_ID);
        assert_eq!(outbox[0].operation_id(), expected.operation_id().as_bytes());
        assert_eq!(
            outbox[0].onboarding_session_id(),
            expected.onboarding_session_id().as_bytes()
        );
        assert_eq!(outbox[0].document_id(), expected.document_id().as_bytes());
        assert_eq!(
            outbox[0].correlation_id(),
            expected.correlation_id().as_bytes()
        );
        let outbox_debug = format!("{:?}", outbox[0]);
        assert!(outbox_debug.contains("FirstLanguageSetAcceptedV1"));
        assert!(outbox_debug.contains("REDACTED"));
        assert!(!outbox_debug.contains("21212121"));
        assert!(!format!("{:?}", command(None, TARGET_ID)).contains("11111111"));
    }

    #[test]
    fn persist_first_use_failure_aborts_without_commit() {
        let account_binding_id = binding(0x61);
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Err(ProfileMutationPersistenceError::Unavailable),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.mutate(command(None, TARGET_ID))),
            Err(MutateLanguageProfileError::Unavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "persist", "outbox", "abort"]
        );
        assert_eq!(harness.outbox.lock().expect("outbox lock").len(), 1);
    }

    #[test]
    fn exact_replay_returns_stored_result_without_locking_the_head() {
        let account_binding_id = binding(0x62);
        let harness = harness(
            ClassifiedMutation::Replay {
                operation_binding: account_binding_id,
                replay: ReplayedMutation::Accepted {
                    language_set_id: LanguageSetId::from_bytes(uuid_bytes(0xbb)),
                    version: LanguageSetVersion::FIRST,
                    completed_at: ServerInstant::from_unix_micros(11_000),
                    created_first_language_set: true,
                },
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Ok(loaded_profile(account_binding_id)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );

        let result = ready(harness.service.mutate(command(None, TARGET_ID))).expect("replay");
        assert!(matches!(
            result,
            MutateLanguageProfileResult::Accepted {
                created_first_language_set: true,
                exact_replay: true,
                ..
            }
        ));
        assert!(result.exact_replay());
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "load_head", "load_set", "commit"]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
        assert!(harness.outbox.lock().expect("outbox lock").is_empty());
    }

    #[test]
    fn expired_and_reused_outcomes_win_before_head_lock_and_are_audited() {
        for (classify, expected, outcome) in [
            (
                ClassifiedMutation::Expired,
                MutateLanguageProfileError::OperationExpired,
                "expired",
            ),
            (
                ClassifiedMutation::IdentifierReused,
                MutateLanguageProfileError::OperationIdentifierReused,
                "reused",
            ),
        ] {
            let harness = harness(
                classify,
                Ok(LockedProfileHead::new(binding(0x63), None, 0)),
                Err(ProfileMutationPersistenceError::NotFound),
                Err(ProfileMutationPersistenceError::CorruptStoredState),
                Ok(ProfileAuditAppended),
            );
            assert_eq!(
                ready(harness.service.mutate(command(None, TARGET_ID))),
                Err(expected)
            );
            assert_eq!(
                harness.calls.lock().expect("calls lock").as_slice(),
                ["operation", "abort", "audit"]
            );
            assert_eq!(
                harness.audits.lock().expect("audits lock")[0]
                    .outcome
                    .as_str(),
                outcome
            );
        }
    }

    #[test]
    fn binding_mismatch_fails_closed_aborts_and_writes_integrity_audit() {
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: binding(0x71),
            },
            Ok(LockedProfileHead::new(binding(0x72), None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.mutate(command(None, TARGET_ID))),
            Err(MutateLanguageProfileError::AccountAccessUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "abort", "audit"]
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].category.as_str(), "profile_integrity");
        assert_eq!(audits[0].reason.as_str(), "account_access_unavailable");
        assert!(audits[0].details.iter().all(|detail| {
            detail.value().as_str() != binding(0x71).to_canonical_uuid_text()
                && detail.value().as_str() != binding(0x72).to_canonical_uuid_text()
        }));
    }

    #[test]
    fn unchanged_save_skips_new_version_and_stale_observed_version_conflicts() {
        let account_binding_id = binding(0x81);
        let language_set_id = LanguageSetId::from_bytes(uuid_bytes(0xbb));
        let unchanged = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(
                account_binding_id,
                Some(language_set_id),
                1,
            )),
            Ok(loaded_profile(account_binding_id)),
            Ok(FirstUseCommit::Success(success_snapshot(
                PersistedMutationKind::Unchanged,
                account_binding_id,
                TARGET_ID,
                1,
            ))),
            Ok(ProfileAuditAppended),
        );
        let result =
            ready(unchanged.service.mutate(command(Some(1), TARGET_ID))).expect("unchanged save");
        assert!(matches!(
            result,
            MutateLanguageProfileResult::Unchanged {
                exact_replay: false,
                ..
            }
        ));
        assert!(unchanged.outbox.lock().expect("outbox lock").is_empty());

        let conflict = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(
                account_binding_id,
                Some(language_set_id),
                1,
            )),
            Ok(loaded_profile(account_binding_id)),
            Ok(FirstUseCommit::VersionConflict {
                current_version: Some(1),
            }),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(conflict.service.mutate(command(None, TARGET_ID_B))),
            Err(MutateLanguageProfileError::LanguageSetVersionConflict {
                current_version: Some(1)
            })
        );
        assert_eq!(
            conflict.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "load_set", "persist", "commit"]
        );
    }

    #[test]
    fn later_accepted_version_does_not_emit_first_language_set_accepted() {
        let account_binding_id = binding(0x81);
        let language_set_id = LanguageSetId::from_bytes(uuid_bytes(0xbb));
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(
                account_binding_id,
                Some(language_set_id),
                1,
            )),
            Ok(loaded_profile(account_binding_id)),
            Ok(FirstUseCommit::Success(success_snapshot(
                PersistedMutationKind::Accepted {
                    created_first_language_set: false,
                },
                account_binding_id,
                TARGET_ID_B,
                2,
            ))),
            Ok(ProfileAuditAppended),
        );

        let result =
            ready(harness.service.mutate(command(Some(1), TARGET_ID_B))).expect("later save");
        assert!(matches!(
            result,
            MutateLanguageProfileResult::Accepted {
                created_first_language_set: false,
                exact_replay: false,
                ..
            }
        ));
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "load_set", "persist", "commit"]
        );
        assert!(harness.outbox.lock().expect("outbox lock").is_empty());
    }

    #[test]
    fn classified_binding_divergence_fails_closed_before_replay_or_reuse() {
        let harness = harness(
            ClassifiedMutation::IntegrityUnavailable,
            Ok(LockedProfileHead::new(binding(0x72), None, 0)),
            Ok(loaded_profile(binding(0x72))),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.mutate(command(None, TARGET_ID))),
            Err(MutateLanguageProfileError::AccountAccessUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "abort", "audit"]
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].category.as_str(), "profile_integrity");
        assert_eq!(audits[0].reason.as_str(), "account_access_unavailable");
        assert!(audits[0].details.iter().all(|detail| {
            detail.value().as_str() != binding(0x71).to_canonical_uuid_text()
                && detail.value().as_str() != binding(0x72).to_canonical_uuid_text()
        }));
    }

    #[test]
    fn replay_binding_mismatch_fails_closed_without_returning_stored_result() {
        let harness = harness(
            ClassifiedMutation::Replay {
                operation_binding: binding(0x71),
                replay: ReplayedMutation::Accepted {
                    language_set_id: LanguageSetId::from_bytes(uuid_bytes(0xbb)),
                    version: LanguageSetVersion::FIRST,
                    completed_at: ServerInstant::from_unix_micros(11_000),
                    created_first_language_set: true,
                },
            },
            Ok(LockedProfileHead::new(binding(0x72), None, 0)),
            Ok(loaded_profile(binding(0x72))),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.mutate(command(None, TARGET_ID))),
            Err(MutateLanguageProfileError::AccountAccessUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "load_head", "abort", "audit"]
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].category.as_str(), "profile_integrity");
        assert_eq!(audits[0].reason.as_str(), "account_access_unavailable");
    }

    #[test]
    fn expired_empty_targets_still_return_operation_expired() {
        let harness = harness(
            ClassifiedMutation::Expired,
            Ok(LockedProfileHead::new(binding(0x63), None, 0)),
            Err(ProfileMutationPersistenceError::NotFound),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(
                harness
                    .service
                    .mutate(command_with_targets(None, Vec::new()))
            ),
            Err(MutateLanguageProfileError::OperationExpired)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "abort", "audit"]
        );
    }

    #[test]
    fn reused_oversized_targets_still_return_identifier_reused() {
        let oversized = vec![LanguageOptionId::parse(TARGET_ID).expect("target"); 6];
        let harness = harness(
            ClassifiedMutation::IdentifierReused,
            Ok(LockedProfileHead::new(binding(0x63), None, 0)),
            Err(ProfileMutationPersistenceError::NotFound),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(
                harness
                    .service
                    .mutate(command_with_targets(None, oversized))
            ),
            Err(MutateLanguageProfileError::OperationIdentifierReused)
        );
    }

    #[test]
    fn fresh_empty_targets_return_target_language_required() {
        let account_binding_id = binding(0x61);
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(
                harness
                    .service
                    .mutate(command_with_targets(None, Vec::new()))
            ),
            Err(MutateLanguageProfileError::ValidationFailed(
                ProfileMutationRejection::TargetLanguageRequired
            ))
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["operation", "head", "persist", "commit"]
        );
    }

    #[test]
    fn fresh_oversized_targets_return_target_language_limit_exceeded() {
        let account_binding_id = binding(0x61);
        let oversized = vec![LanguageOptionId::parse(TARGET_ID).expect("target"); 6];
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(
                harness
                    .service
                    .mutate(command_with_targets(None, oversized))
            ),
            Err(MutateLanguageProfileError::ValidationFailed(
                ProfileMutationRejection::TargetLanguageLimitExceeded
            ))
        );
    }

    #[test]
    fn first_save_stale_observed_version_conflict_omits_current_version_from_audit() {
        let account_binding_id = binding(0x61);
        let harness = harness(
            ClassifiedMutation::Fresh {
                operation_binding: account_binding_id,
            },
            Ok(LockedProfileHead::new(account_binding_id, None, 0)),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Err(ProfileMutationPersistenceError::CorruptStoredState),
            Ok(ProfileAuditAppended),
        );
        assert_eq!(
            ready(harness.service.mutate(command(Some(1), TARGET_ID))),
            Err(MutateLanguageProfileError::LanguageSetVersionConflict {
                current_version: None
            })
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].outcome.as_str(), "version_conflict");
        assert!(
            audits[0]
                .details
                .iter()
                .all(|detail| detail.key() != "current_version")
        );
        assert!(
            audits[0]
                .details
                .iter()
                .any(|detail| detail.key() == "observed_version" && detail.value().as_str() == "1")
        );
    }

    struct NotFoundSession;

    #[async_trait]
    impl ProfileMutationSession for NotFoundSession {
        async fn classify_operation(
            &mut self,
            _command: &MutateLanguageProfileCommand,
        ) -> Result<ClassifiedMutation, ProfileMutationPersistenceError> {
            Err(ProfileMutationPersistenceError::NotFound)
        }

        async fn lock_head(
            &mut self,
        ) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
            Err(ProfileMutationPersistenceError::Unavailable)
        }

        async fn load_head(
            &mut self,
        ) -> Result<LockedProfileHead, ProfileMutationPersistenceError> {
            Err(ProfileMutationPersistenceError::Unavailable)
        }

        async fn load_language_set(
            &mut self,
            _language_set_id: LanguageSetId,
        ) -> Result<LoadedMutationProfile, ProfileMutationPersistenceError> {
            Err(ProfileMutationPersistenceError::NotFound)
        }

        async fn persist_first_use(
            &mut self,
            _persistence: FirstUsePersistence,
        ) -> Result<FirstUseCommit, ProfileMutationPersistenceError> {
            Err(ProfileMutationPersistenceError::Unavailable)
        }

        async fn commit(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
            Ok(())
        }

        async fn abort(self: Box<Self>) -> Result<(), ProfileMutationPersistenceError> {
            Ok(())
        }
    }

    struct NotFoundFactory;

    #[async_trait]
    impl ProfileMutationSessionFactory for NotFoundFactory {
        async fn open(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Box<dyn ProfileMutationSession>, ProfileMutationPersistenceError> {
            Ok(Box::new(NotFoundSession))
        }
    }

    #[test]
    fn classify_not_found_is_non_enumerating() {
        let service = MutateLanguageProfile::new(
            Arc::new(NotFoundFactory),
            Arc::new(FakeCatalogues {
                current: Ok(Some(catalogue())),
            }),
            ProfileAuditPolicy::new(
                Arc::new(RecordingAudit {
                    calls: Arc::new(Mutex::new(Vec::new())),
                    records: Arc::new(Mutex::new(Vec::new())),
                    result: Ok(ProfileAuditAppended),
                }),
                "profile-audit-v1",
            )
            .expect("policy"),
        );
        assert_eq!(
            ready(service.mutate(command(None, TARGET_ID))),
            Err(MutateLanguageProfileError::ResourceNotFound)
        );
    }
}
