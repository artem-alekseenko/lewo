//! Application layer for `language_profile`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod audit_policy;
pub mod authorize_profile_operation;
pub mod cleanup_retention;
pub mod compact_operations;
pub mod deletion_contribution;
pub mod export_contribution;
pub mod import_catalogue;
pub mod mutate_language_profile;
pub mod ports;
pub mod profile_outbox;
pub mod read_catalogue;
pub mod read_language_profile;
pub mod read_language_set_version;

pub use audit_policy::{
    ProfileAuditPolicy, ProfileCompactionOutcome, ProfileDataActionOutcome,
    ProfileMutationRejection, ProfileOperationAuthorization,
};
pub use authorize_profile_operation::{
    AuthorizeProfileOperation, AuthorizeProfileOperationCommand, AuthorizeProfileOperationError,
    AuthorizedProfileOperation, OnboardingSessionId, PersistedProfileOperationAuthorization,
    ProfileCorrelationId, ProfileHeadBinding, ProfileHeadRepository, ProfileHeadRepositoryError,
    ProfileOperationAuthorizationRepository, ProfileOperationAuthorizationRepositoryError,
    ProfileOperationAuthorizationStatus, ProfileOperationId, ScreenDocumentId,
};
pub use cleanup_retention::{
    CleanupRetention, CleanupRetentionCommand, CleanupRetentionError,
    DEFAULT_SECURITY_AUDIT_RETENTION_MICROS, LanguageProfileCleanupOutcome,
};
pub use compact_operations::{
    CompactOperationCommand, CompactOperationResult, CompactOperations, CompactOperationsError,
    DEFAULT_FULL_OPERATION_RETENTION_MICROS, OperationCompactionRepository,
    OperationCompactionRepositoryError, OperationTombstoneContribution,
    PersistedOperationCompaction,
};
pub use deletion_contribution::{
    DeletionCleanupOutcome, DeletionContribution, DeletionContributionCommand,
    DeletionContributionError, LanguageProfileDeletionCleanup, LanguageProfileDeletionContribution,
    LanguageProfileDeletionRepository, LanguageProfileDeletionRepositoryError,
};
pub use export_contribution::{
    ExportContribution, ExportContributionCommand, ExportContributionError,
    ExportedFullProfileOperation, ExportedLanguageSet, ExportedProfileAuditRecord,
    ExportedProfileHead, LanguageProfileExportContribution, LanguageProfileExportRepository,
    LanguageProfileExportRepositoryError,
};
pub use mutate_language_profile::{
    MutateLanguageProfile, MutateLanguageProfileCommand, MutateLanguageProfileError,
    MutateLanguageProfileResult,
};
pub use profile_outbox::{
    ClaimedFirstLanguageSetAcceptedV1, DEFAULT_CLAIM_LEASE_MICROS, DEFAULT_MAX_DELIVERY_ATTEMPTS,
    FIRST_LANGUAGE_SET_ACCEPTED_V1, FirstLanguageSetAcceptedV1Envelope, OutboxAcknowledgement,
    OutboxFailure, OutboxRelease, ProfileOutbox, ProfileOutboxClaim, ProfileOutboxError,
    ProfileOutboxErrorCode, ProfileOutboxEventId, ProfileOutboxWatermark,
};
pub use read_catalogue::{ReadCatalogue, ReadCatalogueError};
pub use read_language_profile::{
    ActiveLanguageProfile, CurrentSupportStatus, LanguageProfileReadRepository,
    LanguageProfileReadRepositoryError, LanguageSetId, ReadLanguageProfile,
    ReadLanguageProfileError, SelectedLanguageOption, StoredActiveLanguageProfile,
    StoredImmutableLanguageSet,
};
pub use read_language_set_version::{
    AcceptedLanguageSet, LanguageSetVersionRepository, ReadLanguageSetVersion,
};
