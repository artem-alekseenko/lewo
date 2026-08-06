import type { ValidateImplementationReportInput } from "../contracts/candidates.js";
import type { ValidateReviewResultInput } from "../contracts/review.js";
import type {
  ValidateImplementationReportActivityResult,
  ValidateReviewResultActivityResult,
} from "../contracts/report-validator-activity.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeValidateImplementationReportInput,
  decodeValidateReviewResultInput,
} from "../decode/validate-input.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { ReportValidationRejection } from "../validate/errors.js";
import { validateImplementationReport } from "../validate/implementation-report.js";
import { validateReviewResult } from "../validate/review-result.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import type { ReportValidatorRuntimeConfig } from "./config.js";
import { createScopedArtifactByteReader } from "./scoped-reader.js";

function decodeActivityInputOrFail<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "malformed Activity input",
      );
    }
    throw error;
  }
}

/**
 * Activity-only report-validator Worker Activities.
 * Deterministic ReportValidationRejection becomes a typed successful result.
 */
export function createReportValidatorActivities(
  config: ReportValidatorRuntimeConfig,
): {
  validateImplementationReport: (
    input: unknown,
  ) => Promise<ValidateImplementationReportActivityResult>;
  validateReviewResult: (
    input: unknown,
  ) => Promise<ValidateReviewResultActivityResult>;
} {
  const artifactStore = new FilesystemArtifactStore(config.capabilities.artifacts);

  return {
    async validateImplementationReport(
      input: unknown,
    ): Promise<ValidateImplementationReportActivityResult> {
      const decoded: ValidateImplementationReportInput =
        decodeActivityInputOrFail(() =>
          decodeValidateImplementationReportInput(input),
        );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.expectedRequestCorrelationId,
        claimedExecutionScopeKey: decoded.expectedExecutionScopeKey,
      });
      const reader = createScopedArtifactByteReader({
        artifactStore,
        executionScopeKey: decoded.expectedExecutionScopeKey,
      });
      try {
        const implementation = await validateImplementationReport(
          decoded,
          reader,
        );
        return { kind: "validated", implementation };
      } catch (error) {
        if (error instanceof ReportValidationRejection) {
          return { kind: "rejected", code: error.code };
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },

    async validateReviewResult(
      input: unknown,
    ): Promise<ValidateReviewResultActivityResult> {
      const decoded: ValidateReviewResultInput = decodeActivityInputOrFail(
        () => decodeValidateReviewResultInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.expectedRequestCorrelationId,
        claimedExecutionScopeKey: decoded.expectedExecutionScopeKey,
      });
      const reader = createScopedArtifactByteReader({
        artifactStore,
        executionScopeKey: decoded.expectedExecutionScopeKey,
      });
      try {
        const review = await validateReviewResult(decoded, reader);
        return { kind: "validated", review };
      } catch (error) {
        if (error instanceof ReportValidationRejection) {
          return { kind: "rejected", code: error.code };
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}

export type ReportValidatorActivities = ReturnType<
  typeof createReportValidatorActivities
>;
