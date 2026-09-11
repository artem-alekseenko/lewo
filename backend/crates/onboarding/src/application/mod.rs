//! Application layer for `onboarding`.
//!
//! Use cases coordinate domain rules through application-owned ports.
//! May depend on `domain`, `shared_kernel`, and ports declared in this crate.
//!
//! Must not depend on SQLx, PostgreSQL clients, Axum, Firebase SDK types,
//! OpenTelemetry SDK types, or this module's infrastructure adapters.

pub mod assign_experiment;
pub mod audit_policy;
pub mod classify_exposure;
pub mod cleanup_retention;
pub mod create_or_resume_screen_resolution;
pub mod decide_experiment;
pub mod deletion_contribution;
pub mod deliver_profile_event;
pub mod derive_experiment_outcomes;
pub mod export_contribution;
pub mod finalize_screen_resolution;
pub mod ingest_onboarding_event;
pub mod negotiate_screen_document;
pub mod ports;
pub mod read_experiment_report;
pub mod record_compatibility_failure;
pub mod stop_experiment_delivery;

pub use assign_experiment::{
    ADULT_ELIGIBILITY_POLICY_VERSION, AdultExperimentEligibility, AssignExperiment,
    AssignExperimentCommand, AssignExperimentError, AssignExperimentOutcome,
};
pub use audit_policy::{
    OnboardingAssignedVariant, OnboardingAuditPolicy, OnboardingCompatibilityFailure,
    OnboardingDataActionOutcome, OnboardingEventResultKind, OnboardingExperimentStopReason,
    OnboardingGuidedFallbackReason, OnboardingTimingRejection,
};
pub use classify_exposure::{
    ClassifiedExposure, ExposureTimingEvidence, VerifiedExposureAnchor, classify_exposure,
    classify_exposure_from_verification,
};
pub use cleanup_retention::{
    CleanupRetention, CleanupRetentionCommand, CleanupRetentionError,
    DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS, DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
    OnboardingCleanupOutcome,
};
pub use create_or_resume_screen_resolution::{
    CapabilityRuleVersion, CreateOrResumeScreenResolution, CreateOrResumeScreenResolutionCommand,
    CreateOrResumeScreenResolutionError, NewDraftScreenResolution, OnboardingSessionId,
    ScreenCorrelationId, ScreenDocumentId, ScreenOperationId, ScreenResolution,
    ScreenResolutionOutcome, ScreenResolutionRepository, ScreenResolutionRepositoryError,
    ScreenResolutionState, StoredIssuedDocument, StoredScreenResolution,
};
pub use decide_experiment::{
    DecideExperimentError, ExperimentAnalysisInput, ExperimentAnalysisSnapshot, ExperimentDecision,
    ExperimentDecisionReason, ExperimentGuardrailCounts, ExperimentOutboxWatermark,
    INTERVAL_ALGORITHM_VERSION, MINIMUM_EXPOSURES_PER_VARIANT, VariantPrimaryCounts,
    decide_experiment,
};
pub use deletion_contribution::{
    DeletionCleanupOutcome, DeletionContribution, DeletionContributionCommand,
    DeletionContributionError, OnboardingDeletionContribution, OnboardingDeletionRepository,
    OnboardingDeletionRepositoryError,
};
pub use deliver_profile_event::{
    CompletionProjectionRepository, CompletionProjectionRepositoryError, DeliverProfileEvent,
    DeliverProfileEventError, DeliverProfileEventOutcome, FIRST_LANGUAGE_SET_ACCEPTED_V1,
    FirstLanguageSetAcceptedV1, LanguageSetId, PersistCompletionProjectionOutcome,
    ProfileCompletionSourceEventId,
};
pub use derive_experiment_outcomes::{
    CompletionProjectionFacts, CountedExposureFacts, CountedExposureOutcomeKind,
    DeriveExperimentOutcomesError, DerivedCountedExposureOutcome, DerivedExperimentOutcomes,
    ExitFact, OUTCOME_RULE_VERSION, derive_counted_exposure_outcome, derive_experiment_outcomes,
};
pub use export_contribution::{
    ExportContribution, ExportContributionCommand, ExportContributionError,
    ExportedCompletionProjection, ExportedCountedExposure, ExportedCountedExposureId,
    ExportedOnboardingAuditRecord, ExportedOnboardingEvent, ExportedOnboardingSession,
    ExportedOnboardingSessionStatus, ExportedProductFact, ExportedProductFactId,
    ExportedProductFactKind, ExportedScreenResolution, OnboardingExportContribution,
    OnboardingExportRepository, OnboardingExportRepositoryError,
};
pub use finalize_screen_resolution::{
    FinalizeScreenResolution, FinalizeScreenResolutionCommand, FinalizeScreenResolutionError,
    FinalizeScreenResolutionRepository, IssuedDocumentAssignmentBinding, IssuedScreenResolution,
    IssuedScreenResolutionFinalization,
};
pub use ingest_onboarding_event::{
    ClassifiedOnboardingEventPersist, CountedExposureTimingMode, IngestOnboardingEvent,
    IngestOnboardingEventCommand, IngestOnboardingEventError, IngestOnboardingEventOutcome,
    IngestOnboardingEventPersistOutcome, IngestedEventEnvelope, IngestedExperimentContext,
    IngestedLanguageSetId, IngestedOnboardingEventBody, IngestedOnboardingEventId,
    IngestedOnboardingExitReason, IngestedSafeFallbackReason, IngestedSynchronizationFailureCode,
    IngestedTimingEvidence, IngestedValidationIssueCode, IngestedValidationPreventedAction,
    IssuedDocumentTimingContext, OnboardingEventIngestionRepository,
    OnboardingEventIngestionRepositoryError, PersistedOnboardingEvent,
    PersistedOnboardingEventResult,
};
pub use negotiate_screen_document::{
    ClientCapabilities, ClientCapabilitiesError, ClientCapabilitiesInput, ClientPlatform,
    ComponentTuple, ExtensionCapabilityInput, GUIDED_BASELINE_REQUIRED_SECTIONS,
    NegotiateScreenDocumentError, NegotiatedRequiredSection, NegotiatedScreenDocument,
    OfferedOptionalSection, RequiredSectionKind, SERVER_DOCUMENT_SCHEMA_VERSIONS,
    SelectedComponentPath, negotiate_screen_document,
};
pub use ports::{
    ExperimentAnalysisFacts, ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepository,
    ExperimentAnalysisFactsRepositoryError, IssueTimingAnchorCommand, IssueTimingAnchorError,
    IssuedScreenTimingAnchor, RejectingTimingAnchorIssuer, TimingAnchorDiagnostic,
    TimingAnchorIssuer, TimingAnchorVerifier, TimingAnchorVerifyOutcome, VerifyTimingAnchorCommand,
    VerifyTimingAnchorError,
};
pub use read_experiment_report::{
    AnalysisSnapshotId, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport, PersistExperimentAnalysisOutcome,
    ReadExperimentReport, ReadExperimentReportError,
};
pub use record_compatibility_failure::{
    CompatibilityUnavailableFinalization, CompatibilityUnavailableResolution,
    RecordCompatibilityFailure, RecordCompatibilityFailureCommand, RecordCompatibilityFailureError,
    RecordCompatibilityFailureRepository,
};
pub use stop_experiment_delivery::{
    StopExperimentDelivery, StopExperimentDeliveryCommand, StopExperimentDeliveryError,
    StopExperimentDeliveryOutcome, StopExperimentDeliveryRepository,
};
