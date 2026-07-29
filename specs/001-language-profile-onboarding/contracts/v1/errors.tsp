namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

/** Bounded, machine-readable error context. Never contains stack traces or provider IDs. */
model ApiErrorContext {
  field?: FieldPath;
  maxAllowed?: uint32;
  observedVersion?: uint32;
  currentVersion?: uint32;
  operationId?: OperationId;
  eventId?: EventId;
  retryable?: boolean;
}

model ApiErrorEnvelope<Code extends string> {
  code: Code;
  messageId: MessageId;
  correlationId: CorrelationId;
  context?: ApiErrorContext;
}

model AuthenticationRequiredError is ApiErrorEnvelope<"authentication_required">;
model TokenExpiredError is ApiErrorEnvelope<"token_expired">;
model InvalidTokenError is ApiErrorEnvelope<"invalid_token">;

model IdentityNotMappableError is ApiErrorEnvelope<"identity_not_mappable">;
model ConsentRequiredError is ApiErrorEnvelope<"consent_required">;
model AccountDisabledError is ApiErrorEnvelope<"account_disabled">;
model AccountDeletedError is ApiErrorEnvelope<"account_deleted">;

/**
 * Persistent identity-mapping conflict that requires operator resolution.
 * Context never contains issuer, external subject, competing ProductUser
 * identifiers, or other mapping details. An unchanged automatic retry does not
 * resolve the conflict.
 */
model AccountAccessUnavailableContext {
  /** An unchanged automatic retry does not resolve this conflict. */
  retryable: false;
}

model AccountAccessUnavailableError {
  code: "account_access_unavailable";
  messageId: MessageId;
  correlationId: CorrelationId;
  context?: AccountAccessUnavailableContext;
}

model ResourceNotFoundError is ApiErrorEnvelope<"resource_not_found">;
model ScreenCompatibilityUnavailableError {
  code: "screen_compatibility_unavailable";
  messageId: MessageId;
  correlationId: CorrelationId;
  screenDocumentId: ScreenDocumentId;
  onboardingSessionId: OnboardingSessionId;
  context?: ApiErrorContext;
}

model LanguageSetVersionConflictError is ApiErrorEnvelope<"language_set_version_conflict">;
model OperationIdentifierReusedError is ApiErrorEnvelope<"operation_identifier_reused">;
model EventIdentifierReusedError is ApiErrorEnvelope<"event_identifier_reused">;
model OperationExpiredError is ApiErrorEnvelope<"operation_expired">;
model InputLimitExceededError is ApiErrorEnvelope<"input_limit_exceeded">;

model NativeLanguageRequiredError is ApiErrorEnvelope<"native_language_required">;
model LearningLanguageRequiredError is ApiErrorEnvelope<"learning_language_required">;
model NativeLanguageIsTargetError is ApiErrorEnvelope<"native_language_is_target">;
model TargetLanguageRequiredError is ApiErrorEnvelope<"target_language_required">;
model TargetLanguageLimitExceededError is ApiErrorEnvelope<"target_language_limit_exceeded">;
model DuplicateTargetLanguageError is ApiErrorEnvelope<"duplicate_target_language">;
model UnsupportedLanguageError is ApiErrorEnvelope<"unsupported_language">;
model WritingSystemRequiredError is ApiErrorEnvelope<"writing_system_required">;
model EventPayloadInvalidError is ApiErrorEnvelope<"event_payload_invalid">;

model RateLimitExceededError is ApiErrorEnvelope<"rate_limit_exceeded">;

model AuthenticationUnavailableError is ApiErrorEnvelope<"authentication_unavailable">;
/**
 * Identity-resolution infrastructure is unavailable after authentication succeeded.
 * Used when persisted policy, tombstone, mapping, audit, or other identity-owned
 * dependencies fail closed without an unreliable product-access or required-consent
 * decision. Never exposes internal error names, SQL, or identity material.
 */
model IdentityUnavailableError is ApiErrorEnvelope<"identity_unavailable">;
model EligibilityUnavailableError {
  code: "eligibility_unavailable";
  messageId: MessageId;
  correlationId: CorrelationId;
  decisionKind: "product_access" | "required_consent";
  context?: ApiErrorContext;
}

@TypeSpec.JsonSchema.oneOf
union ApiError {
  authenticationRequired: AuthenticationRequiredError,
  tokenExpired: TokenExpiredError,
  invalidToken: InvalidTokenError,
  identityNotMappable: IdentityNotMappableError,
  consentRequired: ConsentRequiredError,
  accountDisabled: AccountDisabledError,
  accountDeleted: AccountDeletedError,
  accountAccessUnavailable: AccountAccessUnavailableError,
  resourceNotFound: ResourceNotFoundError,
  screenCompatibilityUnavailable: ScreenCompatibilityUnavailableError,
  languageSetVersionConflict: LanguageSetVersionConflictError,
  operationIdentifierReused: OperationIdentifierReusedError,
  eventIdentifierReused: EventIdentifierReusedError,
  operationExpired: OperationExpiredError,
  inputLimitExceeded: InputLimitExceededError,
  nativeLanguageRequired: NativeLanguageRequiredError,
  learningLanguageRequired: LearningLanguageRequiredError,
  nativeLanguageIsTarget: NativeLanguageIsTargetError,
  targetLanguageRequired: TargetLanguageRequiredError,
  targetLanguageLimitExceeded: TargetLanguageLimitExceededError,
  duplicateTargetLanguage: DuplicateTargetLanguageError,
  unsupportedLanguage: UnsupportedLanguageError,
  writingSystemRequired: WritingSystemRequiredError,
  eventPayloadInvalid: EventPayloadInvalidError,
  rateLimitExceeded: RateLimitExceededError,
  authenticationUnavailable: AuthenticationUnavailableError,
  identityUnavailable: IdentityUnavailableError,
  eligibilityUnavailable: EligibilityUnavailableError,
}

@TypeSpec.JsonSchema.oneOf
union UnauthorizedApiError {
  authenticationRequired: AuthenticationRequiredError,
  tokenExpired: TokenExpiredError,
  invalidToken: InvalidTokenError,
}

@TypeSpec.JsonSchema.oneOf
union ForbiddenApiError {
  identityNotMappable: IdentityNotMappableError,
  consentRequired: ConsentRequiredError,
  accountDisabled: AccountDisabledError,
  accountDeleted: AccountDeletedError,
}

/**
 * Identity resolution precedes every protected operation, so mapping conflict is
 * always a possible 409. Endpoint-specific unions keep it distinct from
 * operation-ID, event-ID, and LanguageSet-version conflicts.
 */
@TypeSpec.JsonSchema.oneOf
union ProfileReadConflictApiError {
  accountAccessUnavailable: AccountAccessUnavailableError,
}

@TypeSpec.JsonSchema.oneOf
union ScreenResolutionConflictApiError {
  accountAccessUnavailable: AccountAccessUnavailableError,
  operationIdentifierReused: OperationIdentifierReusedError,
}

@TypeSpec.JsonSchema.oneOf
union ProfileMutationConflictApiError {
  accountAccessUnavailable: AccountAccessUnavailableError,
  languageSetVersionConflict: LanguageSetVersionConflictError,
  operationIdentifierReused: OperationIdentifierReusedError,
}

@TypeSpec.JsonSchema.oneOf
union EventConflictApiError {
  accountAccessUnavailable: AccountAccessUnavailableError,
  eventIdentifierReused: EventIdentifierReusedError,
}

@TypeSpec.JsonSchema.oneOf
union ProfileValidationApiError {
  nativeLanguageRequired: NativeLanguageRequiredError,
  learningLanguageRequired: LearningLanguageRequiredError,
  nativeLanguageIsTarget: NativeLanguageIsTargetError,
  targetLanguageRequired: TargetLanguageRequiredError,
  targetLanguageLimitExceeded: TargetLanguageLimitExceededError,
  duplicateTargetLanguage: DuplicateTargetLanguageError,
  unsupportedLanguage: UnsupportedLanguageError,
  writingSystemRequired: WritingSystemRequiredError,
}

@TypeSpec.JsonSchema.oneOf
union UnavailableApiError {
  authenticationUnavailable: AuthenticationUnavailableError,
  identityUnavailable: IdentityUnavailableError,
  eligibilityUnavailable: EligibilityUnavailableError,
}

@error
model UnauthorizedErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 401;
  @TypeSpec.Http.body body: UnauthorizedApiError;
}

@error
model ForbiddenErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 403;
  @TypeSpec.Http.body body: ForbiddenApiError;
}

@error
model NotFoundErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 404;
  @TypeSpec.Http.body body: ResourceNotFoundError;
}

@error
model NotAcceptableErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 406;
  @TypeSpec.Http.body body: ScreenCompatibilityUnavailableError;
}

@error
model ProfileReadConflictErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 409;
  @TypeSpec.Http.body body: ProfileReadConflictApiError;
}

@error
model ScreenResolutionConflictErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 409;
  @TypeSpec.Http.body body: ScreenResolutionConflictApiError;
}

@error
model ProfileMutationConflictErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 409;
  @TypeSpec.Http.body body: ProfileMutationConflictApiError;
}

@error
model EventConflictErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 409;
  @TypeSpec.Http.body body: EventConflictApiError;
}

@error
model GoneErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 410;
  @TypeSpec.Http.body body: OperationExpiredError;
}

@error
model PayloadTooLargeErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 413;
  @TypeSpec.Http.body body: InputLimitExceededError;
}

@error
model ProfileUnprocessableEntityErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 422;
  @TypeSpec.Http.body body: ProfileValidationApiError;
}

@error
model EventUnprocessableEntityErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 422;
  @TypeSpec.Http.body body: EventPayloadInvalidError;
}

@error
model TooManyRequestsErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 429;

  /** Whole seconds until the caller should retry. */
  @TypeSpec.Http.header("Retry-After") retryAfterSeconds: uint32;

  @TypeSpec.Http.body body: RateLimitExceededError;
}

@error
model ServiceUnavailableErrorResponse {
  @TypeSpec.Http.statusCode statusCode: 503;

  @TypeSpec.Http.header("Retry-After") retryAfterSeconds?: uint32;

  @TypeSpec.Http.body body: UnavailableApiError;
}

alias CommonApiErrorResponse =
  | UnauthorizedErrorResponse
  | ForbiddenErrorResponse
  | NotFoundErrorResponse
  | NotAcceptableErrorResponse
  | ProfileReadConflictErrorResponse
  | ScreenResolutionConflictErrorResponse
  | ProfileMutationConflictErrorResponse
  | EventConflictErrorResponse
  | GoneErrorResponse
  | PayloadTooLargeErrorResponse
  | ProfileUnprocessableEntityErrorResponse
  | EventUnprocessableEntityErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;
