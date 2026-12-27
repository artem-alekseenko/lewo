using TypeSpec.Http;

namespace Lewo.Contracts.AccountPolicy.V1;

/** Bounded error body. No internal identifiers or sensitive failure reasons. */
model ErrorEnvelope<Code extends string> {
  code: Code;
}

model InvalidRequestError is ErrorEnvelope<"invalid_request">;
model AuthenticationRequiredError is ErrorEnvelope<"authentication_required">;
model OperationConflictError is ErrorEnvelope<"operation_conflict">;
model RateLimitExceededError is ErrorEnvelope<"rate_limit_exceeded">;
model PolicyUnavailableError is ErrorEnvelope<"policy_unavailable">;

@TypeSpec.JsonSchema.oneOf
union PolicyApiError {
  invalidRequest: InvalidRequestError,
  authenticationRequired: AuthenticationRequiredError,
  operationConflict: OperationConflictError,
  rateLimitExceeded: RateLimitExceededError,
  policyUnavailable: PolicyUnavailableError,
}

alias NoStore = "no-store";

model PolicyOkResponse {
  @statusCode statusCode: 200;
  @header("Cache-Control") cacheControl: NoStore;
  /** Present only when the closed preview uses policy without documents. */
  @header("X-Lewo-Closed-Preview") closedPreview?: true;
  @body body: PolicyState;
}

@error
model BadRequestErrorResponse {
  @statusCode statusCode: 400;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: InvalidRequestError;
}

@error
model UnauthorizedErrorResponse {
  @statusCode statusCode: 401;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: AuthenticationRequiredError;
}

@error
model ConflictErrorResponse {
  @statusCode statusCode: 409;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: OperationConflictError;
}

@error
model TooManyRequestsErrorResponse {
  @statusCode statusCode: 429;
  @header("Cache-Control") cacheControl: NoStore;
  /** Whole seconds until the caller should retry. */
  @header("Retry-After") retryAfterSeconds: uint32;
  @body body: RateLimitExceededError;
}

@error
model ServiceUnavailableErrorResponse {
  @statusCode statusCode: 503;
  @header("Cache-Control") cacheControl: NoStore;
  @header("Retry-After") retryAfterSeconds?: uint32;
  @body body: PolicyUnavailableError;
}

alias PolicyErrorResponse =
  | BadRequestErrorResponse
  | UnauthorizedErrorResponse
  | ConflictErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;
