import type { ValidateImplementationReportInput } from "../contracts/candidates.js";
import type { ValidateReviewResultInput } from "../contracts/review.js";
import type {
  ValidateImplementationReportActivityResult,
  ValidateReviewResultActivityResult,
} from "../contracts/report-validator-activity.js";
import type { ImplementationReportProtocolDiagnostic } from "../contracts/implementation-report-protocol.js";
import type { ReviewerRenderProtocolDiagnostic } from "../contracts/reviewer-protocol.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeValidateImplementationReportInput,
  decodeValidateReviewResultInput,
} from "../decode/validate-input.js";
import { buildReviewerRenderProtocolDiagnostic } from "../reviewer/build-protocol-diagnostic.js";
import { persistReviewerRenderProtocolDiagnostic } from "../reviewer/render-protocol-diagnostic.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { buildImplementationReportProtocolDiagnostic } from "../validate/build-implementation-report-protocol-diagnostic.js";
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
 * Build a bounded diagnostic for the exact implementation_report_invalid
 * rejection. Uses already-verified candidate bytes from the rejection — no
 * second artifact re-read and no integrity-failure downgrade. Not persisted:
 * report bytes already live under artifacts.validation.
 */
function buildImplementationProtocolDiagnosticFromRejection(
  rejection: ReportValidationRejection,
): ImplementationReportProtocolDiagnostic {
  const authority = rejection.implementationProtocol;
  if (authority === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "implementation_report_invalid missing protocol rejection authority",
    );
  }
  return buildImplementationReportProtocolDiagnostic({
    reportBytes: authority.reportBytes,
    rejectionClassification: {
      failureClass: authority.failureClass,
      categories: authority.categories,
    },
  });
}

/**
 * Persist a bounded diagnostic for the exact review_result_invalid rejection.
 * Uses the already-verified candidate bytes from the rejection — no second
 * artifact re-read and no integrity-failure downgrade.
 */
function persistReviewProtocolDiagnosticFromRejection(input: {
  config: ReportValidatorRuntimeConfig;
  decoded: ValidateReviewResultInput;
  rejection: ReportValidationRejection;
}): ReviewerRenderProtocolDiagnostic {
  const authority = input.rejection.reviewProtocol;
  if (authority === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "review_result_invalid missing protocol rejection authority",
    );
  }
  const protocolDiagnostic = buildReviewerRenderProtocolDiagnostic({
    logicalReviewAttempt: input.decoded.expectedLogicalReviewAttempt,
    renderAttempt: input.decoded.expectedRenderAttempt,
    reviewBytes: authority.reviewBytes,
    rejectionClassification: {
      failureClass: authority.failureClass,
      categories: authority.categories,
    },
  });
  persistReviewerRenderProtocolDiagnostic({
    storageRoot: input.config.capabilities.reviewerProtocolDiagnosticsRoot,
    executionScopeKey: input.decoded.expectedExecutionScopeKey,
    diagnostic: protocolDiagnostic,
  });
  return protocolDiagnostic;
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
          if (error.code === "implementation_report_invalid") {
            return {
              kind: "rejected",
              code: error.code,
              protocolDiagnostic:
                buildImplementationProtocolDiagnosticFromRejection(error),
            };
          }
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
          if (error.code === "review_result_invalid") {
            try {
              const protocolDiagnostic =
                persistReviewProtocolDiagnosticFromRejection({
                  config,
                  decoded,
                  rejection: error,
                });
              return {
                kind: "rejected",
                code: error.code,
                protocolDiagnostic,
              };
            } catch (persistError) {
              rethrowKnownBoundaryAsNonRetryable(persistError);
            }
          }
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
