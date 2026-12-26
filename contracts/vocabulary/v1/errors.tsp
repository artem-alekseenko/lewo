using TypeSpec.Http;

namespace Lewo.Contracts.Vocabulary.V1;

/** Vocabulary error codes; open enum, clients ignore unknown values. */
union VocabularyErrorCode {
  "invalid_input",
  "invalid_cursor",
  "not_found",
  "language_not_in_set",
  "onboarding_incomplete",
  "operation_conflict",
  "language_set_changed",
  "knowledge_changed",
  "no_translations",
  "vocabulary_limit_reached",
  "language_not_missing",
  "rate_limited",
  "temporarily_unavailable",
  string,
}

@minLength(1)
@maxLength(80)
scalar MessageId extends string;

@format("uuid")
scalar CorrelationId extends string;

@minLength(1)
@maxLength(64)
scalar FieldPath extends string;

/** Bounded, machine-readable error context. Never contains typed forms or internal ids. */
model VocabularyErrorContext {
  field?: FieldPath;
  maxAllowed?: uint32;
  retryable?: boolean;
}

/** Error envelope of 001/004 (code, messageId, correlationId, optional context). */
model VocabularyApiError {
  code: VocabularyErrorCode;
  messageId: MessageId;
  correlationId: CorrelationId;
  context?: VocabularyErrorContext;
}

alias NoStore = "no-store";

/** `invalid_input`, `invalid_cursor`. */
@error
model BadRequestErrorResponse {
  @statusCode statusCode: 400;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: VocabularyApiError;
}

/** `not_found`; also every operation while LEWO_VOCABULARY_ENABLED is off. */
@error
model NotFoundErrorResponse {
  @statusCode statusCode: 404;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: VocabularyApiError;
}

/** `operation_conflict`, `language_set_changed`, `knowledge_changed`, `onboarding_incomplete`. */
@error
model ConflictErrorResponse {
  @statusCode statusCode: 409;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: VocabularyApiError;
}

/**
 * `language_not_in_set`, `no_translations`, `vocabulary_limit_reached`,
 * `language_not_missing`.
 */
@error
model UnprocessableErrorResponse {
  @statusCode statusCode: 422;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: VocabularyApiError;
}

/** `rate_limited` (CL-002, FM-005). */
@error
model TooManyRequestsErrorResponse {
  @statusCode statusCode: 429;
  @header("Cache-Control") cacheControl: NoStore;

  /** Whole seconds until the caller should retry. */
  @header("Retry-After") retryAfterSeconds: uint32;

  @body body: VocabularyApiError;
}

/** `temporarily_unavailable` (FM-014). */
@error
model ServiceUnavailableErrorResponse {
  @statusCode statusCode: 503;
  @header("Cache-Control") cacheControl: NoStore;
  @header("Retry-After") retryAfterSeconds?: uint32;
  @body body: VocabularyApiError;
}
