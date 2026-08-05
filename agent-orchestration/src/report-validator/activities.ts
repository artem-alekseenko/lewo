import type { ValidateImplementationReportInput } from "../contracts/candidates.js";
import type { ValidateReviewResultInput } from "../contracts/review.js";
import type {
  ValidatedImplementationReport,
} from "../contracts/validation.js";
import type { ValidatedReviewResult } from "../contracts/review.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeValidateImplementationReportInput,
  decodeValidateReviewResultInput,
} from "../decode/validate-input.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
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
 * Registers only trusted validation Activities — no Workflow, workspace,
 * snapshot, or model provider dependencies.
 */
export function createReportValidatorActivities(
  config: ReportValidatorRuntimeConfig,
): {
  validateImplementationReport: (
    input: unknown,
  ) => Promise<ValidatedImplementationReport>;
  validateReviewResult: (input: unknown) => Promise<ValidatedReviewResult>;
} {
  const artifactStore = new FilesystemArtifactStore(config.storageRoot);

  return {
    async validateImplementationReport(
      input: unknown,
    ): Promise<ValidatedImplementationReport> {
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
      return validateImplementationReport(decoded, reader);
    },

    async validateReviewResult(
      input: unknown,
    ): Promise<ValidatedReviewResult> {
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
      return validateReviewResult(decoded, reader);
    },
  };
}

export type ReportValidatorActivities = ReturnType<
  typeof createReportValidatorActivities
>;
