namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

/** Fields required on every client event by the v1 envelope. */
model OnboardingEventEnvelope {
  eventId: EventId;
  schemaVersion: SchemaVersion;
  occurredAt: utcDateTime;
  onboardingSessionId: OnboardingSessionId;
  platform: ClientPlatform;

  @minLength(1)
  @maxLength(64)
  applicationVersion: string;

  screenDocumentId: ScreenDocumentId;
  correlationId: CorrelationId;
}

model ExperimentEventContext {
  experimentKey: ExperimentKey;
  experimentVersion: ExperimentVersion;
  assignmentId: AssignmentId;
  variant: "guided" | "compact";
}

model OnboardingStartedEvent {
  ...OnboardingEventEnvelope;
  eventType: "onboarding_started";
  operationId: OperationId;
  meaning: "first_interactive_content_operable";
  experiment?: ExperimentEventContext;
}

model ExposureRenderEvidence {
  /** These literal values assert the exact exposure threshold. */
  visible: true;
  inAccessibilityTree: true;
  operable: true;
  timing: AnchoredElapsedTimingEvidence;
}

model ExperimentVariantRenderedEvent {
  ...OnboardingEventEnvelope;
  eventType: "experiment_variant_rendered";
  operationId: OperationId;
  experiment: ExperimentEventContext;
  renderEvidence: ExposureRenderEvidence;
}

model ValidationErrorEvent {
  ...OnboardingEventEnvelope;
  eventType: "validation_error";
  operationId: OperationId;
  preventedAction: "advance" | "save";

  @minItems(1)
  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  issues: ProfileValidationIssue[];

  experiment?: ExperimentEventContext;
}

model OnboardingCompletedEvent {
  ...OnboardingEventEnvelope;
  eventType: "onboarding_completed";
  operationId: OperationId;
  languageSetId: LanguageSetId;
  languageSetVersion: uint32;
  meaning: "accepted_first_language_set";
  experiment?: ExperimentEventContext;
}

alias OnboardingExitReason =
  | "user_selected_exit"
  | "user_closed_onboarding"
  | "user_navigated_away";

model OnboardingExitedEvent {
  ...OnboardingEventEnvelope;
  eventType: "onboarding_exited";
  operationId: OperationId;
  reason: OnboardingExitReason;
  experiment?: ExperimentEventContext;
}

alias SafeFallbackReason =
  | "unsupported_required_component"
  | "unsupported_required_action"
  | "document_incompatible"
  | "document_expired"
  | "cached_document_invalid";

model SafeFallbackRenderedEvent {
  ...OnboardingEventEnvelope;
  eventType: "safe_fallback_rendered";
  operationId?: OperationId;
  reason: SafeFallbackReason;
  meaning: "local_fallback_operable";
  failedSectionId?: SemanticId;
  experiment?: ExperimentEventContext;
}

alias SynchronizationFailureCode =
  | "authentication_required"
  | "token_expired"
  | "invalid_token"
  | "identity_not_mappable"
  | "consent_required"
  | "account_disabled"
  | "account_deleted"
  | "account_access_unavailable"
  | "eligibility_unavailable"
  | "resource_not_found"
  | "language_set_version_conflict"
  | "operation_identifier_reused"
  | "operation_expired"
  | "input_limit_exceeded"
  | "native_language_required"
  | "learning_language_required"
  | "native_language_is_target"
  | "target_language_required"
  | "target_language_limit_exceeded"
  | "duplicate_target_language"
  | "unsupported_language"
  | "writing_system_required"
  | "rate_limit_exceeded"
  | "authentication_unavailable";

model SynchronizationFailedEvent {
  ...OnboardingEventEnvelope;
  eventType: "synchronization_failed";
  operationId: OperationId;
  resultCode: SynchronizationFailureCode;
  retryable: boolean;

  @minValue(1)
  attemptNumber: uint8;
  experiment?: ExperimentEventContext;
}

/** Exactly seven closed v1 client-event variants. Abandonment is deliberately absent. */
@TypeSpec.JsonSchema.oneOf
union OnboardingEvent {
  onboardingStarted: OnboardingStartedEvent,
  experimentVariantRendered: ExperimentVariantRenderedEvent,
  validationError: ValidationErrorEvent,
  onboardingCompleted: OnboardingCompletedEvent,
  onboardingExited: OnboardingExitedEvent,
  safeFallbackRendered: SafeFallbackRenderedEvent,
  synchronizationFailed: SynchronizationFailedEvent,
}

model EventRecordedResult {
  kind: "recorded";
  eventId: EventId;
  receivedAt: utcDateTime;
}

model ExposureCountedResult {
  kind: "counted";
  eventId: EventId;
  receivedAt: utcDateTime;
  canonicalExposureAt: utcDateTime;
}

alias DiagnosticOnlyReason =
  | "anchor_invalid"
  | "anchor_expired"
  | "anchor_binding_mismatch"
  | "elapsed_out_of_range"
  | "derived_time_in_future"
  | "retry_window_exceeded"
  | "clock_discontinuity"
  | "assignment_not_found"
  | "variant_mismatch";

model ExposureDiagnosticOnlyResult {
  kind: "diagnostic_only";
  eventId: EventId;
  receivedAt: utcDateTime;
  reason: DiagnosticOnlyReason;
}

@TypeSpec.JsonSchema.oneOf
union OnboardingEventIngestionResult {
  recorded: EventRecordedResult,
  counted: ExposureCountedResult,
  diagnosticOnly: ExposureDiagnosticOnlyResult,
}
