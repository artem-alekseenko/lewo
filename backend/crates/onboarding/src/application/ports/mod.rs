//! Application ports for `onboarding`.
//!
//! Feature-configuration persistence is the dependency-direction boundary for
//! enablement (FR-EXP-001, ADR-0001, ADR-0005). Experiment-configuration persistence
//! is a separate boundary for layout experiment version 1 (FR-EXP-002,
//! ADR-0005). The append-only onboarding audit writer is the
//! dependency-direction boundary for screen/experiment safety facts (FR-SEC-004,
//! ADR-0001). Screen capability negotiation lives in `negotiate_screen_document`.
//! Resolution-state create/resume lives in `create_or_resume_screen_resolution`.
//! Issued finalization lives in `finalize_screen_resolution`.
//! Compatibility-failure recording lives in `record_compatibility_failure`.
//! Sticky assignment persistence is the dependency-direction boundary for
//! version-1 layout-experiment stickiness (FR-EXP-004, DM-010). Event ingestion
//! persistence is the dependency-direction boundary for typed client events,
//! digest replay, product facts, and counted-exposure pairing (FR-EXP-009..011).
//! Profile-event delivery persistence is the dependency-direction boundary for
//! the idempotent `FirstLanguageSetAcceptedV1` completion projection (FR-EXP-017,
//! DM-012). Experiment-report persistence is the dependency-direction boundary
//! for reading and inserting immutable analysis snapshots (data-model Ownership
//! `ReadExperimentReport`). Mature analysis facts are the dependency-direction
//! boundary for the experiment-analysis worker (FR-EXP-013..015, CL-003).
//! Time-based retention persistence is the dependency-direction boundary for
//! onboarding cleanup SQL (CL-001, ADR-0002); account deletion remains a
//! separate owner-scoped port.

pub mod assignment_repository;
pub mod completion_projection;
pub mod event_ingestion;
pub mod experiment_analysis_facts;
pub mod experiment_configuration_repository;
pub mod feature_configuration_repository;
pub mod onboarding_audit;
pub mod read_experiment_report;
pub mod retention_repository;
pub mod timing_anchor;

pub use assignment_repository::{
    EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
    ExperimentAssignmentId, ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
    ExperimentAssignmentVariant, MAXIMUM_ASSIGNMENT_BUCKET, PersistExperimentAssignment,
    PersistExperimentAssignmentOutcome,
};
pub use completion_projection::{
    CompletionProjectionRepository, CompletionProjectionRepositoryError,
    FirstLanguageSetAcceptedV1, PersistCompletionProjectionOutcome,
};
pub use event_ingestion::{
    ClassifiedOnboardingEventPersist, CountedExposureTimingMode,
    IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepository,
    OnboardingEventIngestionRepositoryError, PersistedOnboardingEvent,
    PersistedOnboardingEventResult,
};
pub use experiment_analysis_facts::{
    ExperimentAnalysisFacts, ExperimentAnalysisFactsOutcome, ExperimentAnalysisFactsRepository,
    ExperimentAnalysisFactsRepositoryError,
};
pub use experiment_configuration_repository::{
    AssignmentRuleVersion, COMPACT_WEIGHT_BPS, ExperimentConfiguration,
    ExperimentConfigurationRepository, ExperimentConfigurationRepositoryError, ExperimentLifecycle,
    ExperimentOutcomeWindow, ExperimentReviewWindow, ExperimentStopReason,
    ExperimentVariantWeights, GUIDED_WEIGHT_BPS, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion, OUTCOME_WINDOW, PROTECTION_REGRESSION_STOP_REASON,
    REVIEW_WINDOW, TOTAL_WEIGHT_BPS,
};
pub use feature_configuration_repository::{
    FeatureConfiguration, FeatureConfigurationRepository, FeatureConfigurationRepositoryError,
    FeatureConfigurationVersion, FeatureDefaultBehavior, LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
    LanguageProfileOnboardingFeatureKey,
};
pub use onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
    OnboardingAuditAssignmentId, OnboardingAuditCorrelationId, OnboardingAuditDetail,
    OnboardingAuditDetailValue, OnboardingAuditDocumentId, OnboardingAuditError,
    OnboardingAuditLabel, OnboardingAuditVersion,
};
pub use read_experiment_report::{
    AnalysisSnapshotId, ExperimentAnalysisSnapshotRepository,
    ExperimentAnalysisSnapshotRepositoryError, ExperimentReport, PersistExperimentAnalysisOutcome,
};
pub use retention_repository::{
    OnboardingRetentionRepository, OnboardingRetentionRepositoryError, RetentionBatchOutcome,
};
pub use timing_anchor::{
    IssueTimingAnchorCommand, IssueTimingAnchorError, IssuedScreenTimingAnchor,
    RejectingTimingAnchorIssuer, TimingAnchorDiagnostic, TimingAnchorIssuer, TimingAnchorVerifier,
    TimingAnchorVerifyOutcome, VerifyTimingAnchorCommand, VerifyTimingAnchorError,
};
