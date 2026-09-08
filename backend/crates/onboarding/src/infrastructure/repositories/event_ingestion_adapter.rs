//! Application-port adapter for typed event ingestion (FR-EXP-009..011, ADR-0001).
//!
//! Connects SQLx event, product-fact, and counted-exposure repositories to
//! [`OnboardingEventIngestionRepository`] without exposing SQLx types through the
//! application boundary. Event-digest HMAC create/verify stay in the event adapter.
//! Counted first-use rows commit with the matching exposure in one transaction.

use async_trait::async_trait;
use sha2::{Digest as _, Sha256};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::PgPool;

use crate::application::audit_policy::OnboardingTimingRejection;
use crate::application::ingest_onboarding_event::{
    ClassifiedOnboardingEventPersist, CountedExposureTimingMode, IngestOnboardingEventCommand,
    IngestOnboardingEventPersistOutcome, IngestedOnboardingEventBody, IngestedOnboardingEventId,
    IngestedOnboardingExitReason, IngestedSafeFallbackReason, IngestedSynchronizationFailureCode,
    IngestedTimingEvidence, IngestedValidationIssueCode, IngestedValidationPreventedAction,
    OnboardingEventIngestionRepository, OnboardingEventIngestionRepositoryError,
    PersistedOnboardingEvent, PersistedOnboardingEventResult,
};
use crate::application::ports::onboarding_audit::OnboardingAuditAssignmentId;
use crate::infrastructure::crypto::event_digest::{
    CanonicalEventBody, CanonicalEventEnvelope, CanonicalEventPayload, CanonicalExperimentContext,
    CanonicalTimingEvidence, LanguageSetId, OnboardingExitReason, SafeFallbackReason,
    SynchronizationFailureCode, ValidationIssueCode, ValidationPreventedAction,
};
use crate::infrastructure::crypto::timing_anchor::TimingAnchorId;
use crate::infrastructure::repositories::event_repository::{
    EventIngestionResult, EventRepositoryError, IngestOnboardingEventOutcome, OnboardingEventId,
    PersistOnboardingEvent, SqlxEventRepository, StoredOnboardingEvent,
};
use crate::infrastructure::repositories::exposure_repository::{
    CountedExposureRepositoryError, ExposureTimingMode, PersistCountedExposure,
    SqlxCountedExposureRepository,
};
use crate::infrastructure::repositories::product_fact_repository::{
    PersistProductFact, ProductFactRepositoryError, SqlxProductFactRepository,
};

const TIMING_RULE_VERSION: &str = "timing-anchor-v1";

/// PostgreSQL unit of work for ingest + product fact or counted exposure.
#[derive(Clone)]
pub(crate) struct SqlxOnboardingEventIngestion {
    events: SqlxEventRepository,
    facts: SqlxProductFactRepository,
    exposures: SqlxCountedExposureRepository,
    pool: PgPool,
}

impl SqlxOnboardingEventIngestion {
    #[must_use]
    pub(crate) fn new(
        events: SqlxEventRepository,
        facts: SqlxProductFactRepository,
        exposures: SqlxCountedExposureRepository,
        pool: PgPool,
    ) -> Self {
        Self {
            events,
            facts,
            exposures,
            pool,
        }
    }
}

#[async_trait]
impl OnboardingEventIngestionRepository for SqlxOnboardingEventIngestion {
    async fn receipt_instant(
        &self,
    ) -> Result<ServerInstant, OnboardingEventIngestionRepositoryError> {
        self.events.receipt_instant().await.map_err(map_event_error)
    }

    async fn has_counted_exposure(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<bool, OnboardingEventIngestionRepositoryError> {
        self.exposures
            .load_language_profile_onboarding_exposure(product_user_id)
            .await
            .map(|row| row.is_some())
            .map_err(map_exposure_error)
    }

    async fn ingest(
        &self,
        command: ClassifiedOnboardingEventPersist,
    ) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError> {
        let persist = to_persist_event(&command)?;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| OnboardingEventIngestionRepositoryError::Unavailable)?;
        let outcome = self
            .events
            .ingest_on(&mut transaction, persist)
            .await
            .map_err(map_event_error)?;
        if let IngestOnboardingEventOutcome::Inserted(_) = &outcome {
            persist_side_effects(&self.facts, &self.exposures, &mut transaction, &command).await?;
        }
        let mapped = map_event_outcome(
            &self.exposures,
            &mut transaction,
            outcome,
            command.command(),
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| OnboardingEventIngestionRepositoryError::Unavailable)?;
        Ok(mapped)
    }
}

async fn persist_side_effects(
    facts: &SqlxProductFactRepository,
    exposures: &SqlxCountedExposureRepository,
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: &ClassifiedOnboardingEventPersist,
) -> Result<(), OnboardingEventIngestionRepositoryError> {
    match command.result() {
        PersistedOnboardingEventResult::Recorded => {
            if let Some(fact) = product_fact_command(command.command())? {
                facts
                    .persist_on(transaction, fact)
                    .await
                    .map_err(map_fact_error)?;
            }
            Ok(())
        }
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            timing_mode,
        } => {
            let IngestedOnboardingEventBody::ExperimentVariantRendered { experiment, .. } =
                command.command().body()
            else {
                return Err(OnboardingEventIngestionRepositoryError::InvalidInput);
            };
            let persist = PersistCountedExposure::new(
                command.command().product_user_id(),
                experiment.assignment_id(),
                command.command().event_id().as_bytes(),
                command.command().envelope().session_id(),
                command.command().envelope().document_id(),
                experiment.variant(),
                canonical_exposure_at,
                command.received_at(),
                map_timing_mode(timing_mode),
                TIMING_RULE_VERSION,
            )
            .map_err(map_exposure_error)?;
            exposures
                .persist_on(transaction, persist)
                .await
                .map_err(map_exposure_error)?;
            Ok(())
        }
        PersistedOnboardingEventResult::DiagnosticOnly { .. } => Ok(()),
    }
}

fn to_persist_event(
    classified: &ClassifiedOnboardingEventPersist,
) -> Result<PersistOnboardingEvent, OnboardingEventIngestionRepositoryError> {
    let payload = to_canonical_payload(classified.command())?;
    let event_id = OnboardingEventId::from_bytes(classified.command().event_id().as_bytes());
    let owner = classified.command().product_user_id();
    let timing_digest = timing_evidence_digest(classified.command());
    let received_at = classified.received_at();
    match classified.result() {
        PersistedOnboardingEventResult::Recorded => {
            PersistOnboardingEvent::recorded(event_id, owner, payload, received_at)
                .map_err(map_event_error)
        }
        PersistedOnboardingEventResult::Counted {
            canonical_exposure_at,
            ..
        } => {
            let digest =
                timing_digest.ok_or(OnboardingEventIngestionRepositoryError::InvalidInput)?;
            PersistOnboardingEvent::counted(
                event_id,
                owner,
                payload,
                canonical_exposure_at,
                digest,
                received_at,
            )
            .map_err(map_event_error)
        }
        PersistedOnboardingEventResult::DiagnosticOnly { reason } => {
            PersistOnboardingEvent::diagnostic_only(
                event_id,
                owner,
                payload,
                reason.as_str().to_owned(),
                timing_digest,
                received_at,
            )
            .map_err(map_event_error)
        }
    }
}

fn timing_evidence_digest(command: &IngestOnboardingEventCommand) -> Option<[u8; 32]> {
    let IngestedOnboardingEventBody::ExperimentVariantRendered { timing_token, .. } =
        command.body()
    else {
        return None;
    };
    let mut hasher = Sha256::new();
    hasher.update(timing_token.as_bytes());
    Some(hasher.finalize().into())
}

fn to_canonical_payload(
    command: &IngestOnboardingEventCommand,
) -> Result<CanonicalEventPayload, OnboardingEventIngestionRepositoryError> {
    let envelope = command.envelope();
    let canonical_envelope = CanonicalEventEnvelope::new(
        envelope.schema_version().clone(),
        envelope.occurred_at(),
        envelope.session_id(),
        envelope.platform(),
        envelope.application_version(),
        envelope.document_id(),
        envelope.correlation_id(),
    )
    .map_err(|_| OnboardingEventIngestionRepositoryError::InvalidInput)?;
    let experiment = command
        .body()
        .experiment()
        .map(|context| CanonicalExperimentContext::new(context.assignment_id(), context.variant()));
    let body = to_canonical_body(command.body())?;
    CanonicalEventPayload::new(
        canonical_envelope,
        command.body().operation_id(),
        experiment,
        body,
    )
    .map_err(|_| OnboardingEventIngestionRepositoryError::InvalidInput)
}

fn to_canonical_body(
    body: &IngestedOnboardingEventBody,
) -> Result<CanonicalEventBody, OnboardingEventIngestionRepositoryError> {
    Ok(match body {
        IngestedOnboardingEventBody::OnboardingStarted { .. } => {
            CanonicalEventBody::OnboardingStarted
        }
        IngestedOnboardingEventBody::ExperimentVariantRendered {
            timing, anchor_id, ..
        } => CanonicalEventBody::ExperimentVariantRendered {
            timing: map_timing_evidence(*timing),
            anchor_id: TimingAnchorId::from_bytes(*anchor_id),
        },
        IngestedOnboardingEventBody::ValidationError {
            prevented_action,
            issue_codes,
            ..
        } => CanonicalEventBody::ValidationError {
            prevented_action: map_prevented_action(*prevented_action),
            issue_codes: issue_codes.iter().copied().map(map_issue_code).collect(),
        },
        IngestedOnboardingEventBody::OnboardingCompleted {
            language_set_id,
            language_set_version,
            ..
        } => CanonicalEventBody::OnboardingCompleted {
            language_set_id: LanguageSetId::from_bytes(language_set_id.as_bytes()),
            language_set_version: *language_set_version,
        },
        IngestedOnboardingEventBody::OnboardingExited { reason, .. } => {
            CanonicalEventBody::OnboardingExited {
                reason: map_exit_reason(*reason),
            }
        }
        IngestedOnboardingEventBody::SafeFallbackRendered {
            reason,
            failed_section_id,
            ..
        } => CanonicalEventBody::SafeFallbackRendered {
            reason: map_fallback_reason(*reason),
            failed_section_id: failed_section_id.clone(),
        },
        IngestedOnboardingEventBody::SynchronizationFailed {
            result_code,
            retryable,
            attempt_number,
            ..
        } => CanonicalEventBody::SynchronizationFailed {
            result_code: map_sync_code(*result_code),
            retryable: *retryable,
            attempt_number: *attempt_number,
        },
    })
}

fn product_fact_command(
    command: &IngestOnboardingEventCommand,
) -> Result<Option<PersistProductFact>, OnboardingEventIngestionRepositoryError> {
    let event_id = command.event_id().as_bytes();
    let owner = command.product_user_id();
    let occurred_at = command.envelope().occurred_at();
    let session = command.envelope().session_id();
    Ok(Some(match command.body() {
        IngestedOnboardingEventBody::OnboardingStarted { .. } => {
            PersistProductFact::start(event_id, owner, session, occurred_at)
                .map_err(map_fact_error)?
        }
        IngestedOnboardingEventBody::OnboardingExited { reason, .. } => PersistProductFact::exit(
            event_id,
            owner,
            session,
            occurred_at,
            Some(reason.as_str().to_owned()),
        )
        .map_err(map_fact_error)?,
        IngestedOnboardingEventBody::ValidationError {
            prevented_action, ..
        } => PersistProductFact::validation(
            event_id,
            owner,
            Some(session),
            occurred_at,
            Some(prevented_action.as_str().to_owned()),
        )
        .map_err(map_fact_error)?,
        IngestedOnboardingEventBody::SafeFallbackRendered { reason, .. } => {
            PersistProductFact::fallback(
                event_id,
                owner,
                session,
                command.envelope().document_id(),
                occurred_at,
                Some(reason.as_str().to_owned()),
            )
            .map_err(map_fact_error)?
        }
        IngestedOnboardingEventBody::SynchronizationFailed { result_code, .. } => {
            let operation_id = command
                .body()
                .operation_id()
                .ok_or(OnboardingEventIngestionRepositoryError::InvalidInput)?;
            PersistProductFact::sync_failure(
                event_id,
                owner,
                operation_id,
                occurred_at,
                result_code.as_str().to_owned(),
            )
            .map_err(map_fact_error)?
        }
        IngestedOnboardingEventBody::OnboardingCompleted { .. }
        | IngestedOnboardingEventBody::ExperimentVariantRendered { .. } => return Ok(None),
    }))
}

async fn map_event_outcome(
    exposures: &SqlxCountedExposureRepository,
    connection: &mut sqlx::PgConnection,
    outcome: IngestOnboardingEventOutcome,
    command: &IngestOnboardingEventCommand,
) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError> {
    Ok(match outcome {
        IngestOnboardingEventOutcome::Inserted(stored) => {
            IngestOnboardingEventPersistOutcome::Inserted(
                map_stored_event(exposures, connection, &stored, command).await?,
            )
        }
        IngestOnboardingEventOutcome::ExactRetry(stored) => {
            IngestOnboardingEventPersistOutcome::ExactRetry(
                map_stored_event(exposures, connection, &stored, command).await?,
            )
        }
        IngestOnboardingEventOutcome::IdentifierReused { stored } => {
            IngestOnboardingEventPersistOutcome::IdentifierReused {
                stored: map_stored_event(exposures, connection, &stored, command).await?,
            }
        }
    })
}

async fn map_stored_event(
    exposures: &SqlxCountedExposureRepository,
    connection: &mut sqlx::PgConnection,
    stored: &StoredOnboardingEvent,
    command: &IngestOnboardingEventCommand,
) -> Result<PersistedOnboardingEvent, OnboardingEventIngestionRepositoryError> {
    let result = match stored.ingestion_result() {
        EventIngestionResult::Recorded => PersistedOnboardingEventResult::Recorded,
        EventIngestionResult::Counted => {
            let canonical_exposure_at = stored
                .canonical_exposure_at()
                .ok_or(OnboardingEventIngestionRepositoryError::CorruptStoredState)?;
            let exposure = exposures
                .load_by_event_id_on(connection, stored.event_id().as_bytes())
                .await
                .map_err(map_exposure_error)?
                .ok_or(OnboardingEventIngestionRepositoryError::CorruptStoredState)?;
            if exposure.product_user_id() != stored.product_user_id()
                || exposure.canonical_exposure_at() != canonical_exposure_at
            {
                return Err(OnboardingEventIngestionRepositoryError::CorruptStoredState);
            }
            PersistedOnboardingEventResult::Counted {
                canonical_exposure_at,
                timing_mode: map_stored_timing_mode(exposure.timing_mode()),
            }
        }
        EventIngestionResult::DiagnosticOnly => PersistedOnboardingEventResult::DiagnosticOnly {
            reason: parse_diagnostic_reason(stored.diagnostic_reason())?,
        },
    };
    let assignment_id = command
        .body()
        .experiment()
        .map(|context| OnboardingAuditAssignmentId::from_bytes(context.assignment_id().as_bytes()));
    Ok(PersistedOnboardingEvent::new(
        IngestedOnboardingEventId::from_bytes(stored.event_id().as_bytes()),
        stored.product_user_id(),
        result,
        stored.received_at(),
        assignment_id,
    ))
}

fn parse_diagnostic_reason(
    reason: Option<&str>,
) -> Result<OnboardingTimingRejection, OnboardingEventIngestionRepositoryError> {
    match reason {
        Some("anchor_invalid") => Ok(OnboardingTimingRejection::AnchorInvalid),
        Some("anchor_expired") => Ok(OnboardingTimingRejection::AnchorExpired),
        Some("anchor_binding_mismatch") => Ok(OnboardingTimingRejection::AnchorBindingMismatch),
        Some("elapsed_out_of_range") => Ok(OnboardingTimingRejection::ElapsedOutOfRange),
        Some("derived_time_in_future") => Ok(OnboardingTimingRejection::DerivedTimeInFuture),
        Some("retry_window_exceeded") => Ok(OnboardingTimingRejection::RetryWindowExceeded),
        Some("clock_discontinuity") => Ok(OnboardingTimingRejection::ClockDiscontinuity),
        Some("assignment_not_found") => Ok(OnboardingTimingRejection::AssignmentNotFound),
        Some("variant_mismatch") => Ok(OnboardingTimingRejection::VariantMismatch),
        Some(_) | None => Err(OnboardingEventIngestionRepositoryError::CorruptStoredState),
    }
}

fn map_timing_evidence(timing: IngestedTimingEvidence) -> CanonicalTimingEvidence {
    match timing {
        IngestedTimingEvidence::Elapsed { milliseconds } => {
            CanonicalTimingEvidence::Elapsed { milliseconds }
        }
        IngestedTimingEvidence::ClockDiscontinuity => CanonicalTimingEvidence::ClockDiscontinuity,
    }
}

fn map_timing_mode(mode: CountedExposureTimingMode) -> ExposureTimingMode {
    match mode {
        CountedExposureTimingMode::OnlineReceived => ExposureTimingMode::OnlineReceived,
        CountedExposureTimingMode::OfflineAnchored => ExposureTimingMode::OfflineAnchored,
    }
}

fn map_stored_timing_mode(mode: ExposureTimingMode) -> CountedExposureTimingMode {
    match mode {
        ExposureTimingMode::OnlineReceived => CountedExposureTimingMode::OnlineReceived,
        ExposureTimingMode::OfflineAnchored => CountedExposureTimingMode::OfflineAnchored,
    }
}

fn map_prevented_action(action: IngestedValidationPreventedAction) -> ValidationPreventedAction {
    match action {
        IngestedValidationPreventedAction::Advance => ValidationPreventedAction::Advance,
        IngestedValidationPreventedAction::Save => ValidationPreventedAction::Save,
    }
}

fn map_issue_code(code: IngestedValidationIssueCode) -> ValidationIssueCode {
    match code {
        IngestedValidationIssueCode::NativeLanguageRequired => {
            ValidationIssueCode::NativeLanguageRequired
        }
        IngestedValidationIssueCode::LearningLanguageRequired => {
            ValidationIssueCode::LearningLanguageRequired
        }
        IngestedValidationIssueCode::NativeLanguageIsTarget => {
            ValidationIssueCode::NativeLanguageIsTarget
        }
        IngestedValidationIssueCode::TargetLanguageRequired => {
            ValidationIssueCode::TargetLanguageRequired
        }
        IngestedValidationIssueCode::TargetLanguageLimitExceeded => {
            ValidationIssueCode::TargetLanguageLimitExceeded
        }
        IngestedValidationIssueCode::DuplicateTargetLanguage => {
            ValidationIssueCode::DuplicateTargetLanguage
        }
        IngestedValidationIssueCode::UnsupportedLanguage => {
            ValidationIssueCode::UnsupportedLanguage
        }
        IngestedValidationIssueCode::WritingSystemRequired => {
            ValidationIssueCode::WritingSystemRequired
        }
    }
}

fn map_exit_reason(reason: IngestedOnboardingExitReason) -> OnboardingExitReason {
    match reason {
        IngestedOnboardingExitReason::UserSelectedExit => OnboardingExitReason::UserSelectedExit,
        IngestedOnboardingExitReason::UserClosedOnboarding => {
            OnboardingExitReason::UserClosedOnboarding
        }
        IngestedOnboardingExitReason::UserNavigatedAway => OnboardingExitReason::UserNavigatedAway,
    }
}

fn map_fallback_reason(reason: IngestedSafeFallbackReason) -> SafeFallbackReason {
    match reason {
        IngestedSafeFallbackReason::UnsupportedRequiredComponent => {
            SafeFallbackReason::UnsupportedRequiredComponent
        }
        IngestedSafeFallbackReason::UnsupportedRequiredAction => {
            SafeFallbackReason::UnsupportedRequiredAction
        }
        IngestedSafeFallbackReason::DocumentIncompatible => {
            SafeFallbackReason::DocumentIncompatible
        }
        IngestedSafeFallbackReason::DocumentExpired => SafeFallbackReason::DocumentExpired,
        IngestedSafeFallbackReason::CachedDocumentInvalid => {
            SafeFallbackReason::CachedDocumentInvalid
        }
    }
}

fn map_sync_code(code: IngestedSynchronizationFailureCode) -> SynchronizationFailureCode {
    match code {
        IngestedSynchronizationFailureCode::AuthenticationRequired => {
            SynchronizationFailureCode::AuthenticationRequired
        }
        IngestedSynchronizationFailureCode::TokenExpired => {
            SynchronizationFailureCode::TokenExpired
        }
        IngestedSynchronizationFailureCode::InvalidToken => {
            SynchronizationFailureCode::InvalidToken
        }
        IngestedSynchronizationFailureCode::IdentityNotMappable => {
            SynchronizationFailureCode::IdentityNotMappable
        }
        IngestedSynchronizationFailureCode::ConsentRequired => {
            SynchronizationFailureCode::ConsentRequired
        }
        IngestedSynchronizationFailureCode::AccountDisabled => {
            SynchronizationFailureCode::AccountDisabled
        }
        IngestedSynchronizationFailureCode::AccountDeleted => {
            SynchronizationFailureCode::AccountDeleted
        }
        IngestedSynchronizationFailureCode::AccountAccessUnavailable => {
            SynchronizationFailureCode::AccountAccessUnavailable
        }
        IngestedSynchronizationFailureCode::EligibilityUnavailable => {
            SynchronizationFailureCode::EligibilityUnavailable
        }
        IngestedSynchronizationFailureCode::ResourceNotFound => {
            SynchronizationFailureCode::ResourceNotFound
        }
        IngestedSynchronizationFailureCode::LanguageSetVersionConflict => {
            SynchronizationFailureCode::LanguageSetVersionConflict
        }
        IngestedSynchronizationFailureCode::OperationIdentifierReused => {
            SynchronizationFailureCode::OperationIdentifierReused
        }
        IngestedSynchronizationFailureCode::OperationExpired => {
            SynchronizationFailureCode::OperationExpired
        }
        IngestedSynchronizationFailureCode::InputLimitExceeded => {
            SynchronizationFailureCode::InputLimitExceeded
        }
        IngestedSynchronizationFailureCode::NativeLanguageRequired => {
            SynchronizationFailureCode::NativeLanguageRequired
        }
        IngestedSynchronizationFailureCode::LearningLanguageRequired => {
            SynchronizationFailureCode::LearningLanguageRequired
        }
        IngestedSynchronizationFailureCode::NativeLanguageIsTarget => {
            SynchronizationFailureCode::NativeLanguageIsTarget
        }
        IngestedSynchronizationFailureCode::TargetLanguageRequired => {
            SynchronizationFailureCode::TargetLanguageRequired
        }
        IngestedSynchronizationFailureCode::TargetLanguageLimitExceeded => {
            SynchronizationFailureCode::TargetLanguageLimitExceeded
        }
        IngestedSynchronizationFailureCode::DuplicateTargetLanguage => {
            SynchronizationFailureCode::DuplicateTargetLanguage
        }
        IngestedSynchronizationFailureCode::UnsupportedLanguage => {
            SynchronizationFailureCode::UnsupportedLanguage
        }
        IngestedSynchronizationFailureCode::WritingSystemRequired => {
            SynchronizationFailureCode::WritingSystemRequired
        }
        IngestedSynchronizationFailureCode::RateLimitExceeded => {
            SynchronizationFailureCode::RateLimitExceeded
        }
        IngestedSynchronizationFailureCode::AuthenticationUnavailable => {
            SynchronizationFailureCode::AuthenticationUnavailable
        }
    }
}

fn map_event_error(error: EventRepositoryError) -> OnboardingEventIngestionRepositoryError {
    match error {
        EventRepositoryError::Unavailable | EventRepositoryError::DigestUnavailable => {
            OnboardingEventIngestionRepositoryError::Unavailable
        }
        EventRepositoryError::CorruptStoredState => {
            OnboardingEventIngestionRepositoryError::CorruptStoredState
        }
        EventRepositoryError::Conflict => OnboardingEventIngestionRepositoryError::Conflict,
        EventRepositoryError::InvalidInput => OnboardingEventIngestionRepositoryError::InvalidInput,
        EventRepositoryError::NotFound => OnboardingEventIngestionRepositoryError::NotFound,
    }
}

fn map_fact_error(error: ProductFactRepositoryError) -> OnboardingEventIngestionRepositoryError {
    match error {
        ProductFactRepositoryError::Unavailable => {
            OnboardingEventIngestionRepositoryError::Unavailable
        }
        ProductFactRepositoryError::CorruptStoredState => {
            OnboardingEventIngestionRepositoryError::CorruptStoredState
        }
        ProductFactRepositoryError::Conflict => OnboardingEventIngestionRepositoryError::Conflict,
        ProductFactRepositoryError::InvalidInput => {
            OnboardingEventIngestionRepositoryError::InvalidInput
        }
    }
}

fn map_exposure_error(
    error: CountedExposureRepositoryError,
) -> OnboardingEventIngestionRepositoryError {
    match error {
        CountedExposureRepositoryError::Unavailable => {
            OnboardingEventIngestionRepositoryError::Unavailable
        }
        CountedExposureRepositoryError::CorruptStoredState => {
            OnboardingEventIngestionRepositoryError::CorruptStoredState
        }
        CountedExposureRepositoryError::Conflict => {
            OnboardingEventIngestionRepositoryError::Conflict
        }
        CountedExposureRepositoryError::InvalidInput => {
            OnboardingEventIngestionRepositoryError::InvalidInput
        }
    }
}
