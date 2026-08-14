import { ApplicationFailure } from "@temporalio/common";
import {
  NON_RETRYABLE_BOUNDARY_FAILURE_TYPES,
  type NonRetryableBoundaryFailureType,
} from "../pure/activity-failure-types.js";
import { ReportValidationRejection } from "../validate/errors.js";
import { isCommitBoundaryError } from "../commit/errors.js";
import { isPublicationBoundaryError } from "../publication/errors.js";
import {
  isOrchestrationBoundaryError,
  type OrchestrationBoundaryError,
} from "../storage/errors.js";

export {
  NON_RETRYABLE_BOUNDARY_FAILURE_TYPES,
  type NonRetryableBoundaryFailureType,
};

/**
 * Convert known trusted boundary errors into non-retryable ApplicationFailure
 * so Temporal does not treat them as infrastructure retries.
 * Unknown errors are rethrown unchanged.
 */
export function rethrowKnownBoundaryAsNonRetryable(error: unknown): never {
  if (isOrchestrationBoundaryError(error)) {
    throw toNonRetryableBoundaryFailure(error);
  }
  if (isCommitBoundaryError(error)) {
    throw ApplicationFailure.nonRetryable(error.message, error.code, {
      code: error.code,
    });
  }
  if (isPublicationBoundaryError(error)) {
    throw ApplicationFailure.nonRetryable(error.message, error.code, {
      code: error.code,
    });
  }
  if (error instanceof ReportValidationRejection) {
    throw ApplicationFailure.nonRetryable(error.message, error.code, {
      code: error.code,
    });
  }
  throw error;
}

export function toNonRetryableBoundaryFailure(
  error: OrchestrationBoundaryError,
): ApplicationFailure {
  return ApplicationFailure.nonRetryable(error.message, error.code, {
    code: error.code,
  });
}
