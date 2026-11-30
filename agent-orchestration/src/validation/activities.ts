import { ApplicationFailure, CancelledFailure, Context } from "@temporalio/activity";
import type { ImplementationReportCandidateEnvelope } from "../contracts/candidates.js";
import type { ValidationStageResult } from "../contracts/stages.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeAssembleImplementationReportInput,
  decodeImportContinuationValidationInput,
  decodeRunValidationInput,
} from "../decode/validation-activity.js";
import { isExecutorProcessTimeoutError } from "../executor/process.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import type { ValidationService } from "./service.js";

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
 * Production Temporal Activities for agent-validation.
 * Registers exactly TA009 Activities: runValidation, assembleImplementationReport.
 */
export function createValidationActivities(service: ValidationService): {
  importContinuationValidation: (input: unknown) => Promise<ValidationStageResult>;
  runValidation: (input: unknown) => Promise<ValidationStageResult>;
  assembleImplementationReport: (
    input: unknown,
  ) => Promise<ImplementationReportCandidateEnvelope>;
} {
  return {
    async importContinuationValidation(input: unknown): Promise<ValidationStageResult> {
      const decoded = decodeActivityInputOrFail(() => decodeImportContinuationValidationInput(input));
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      try {
        return service.importContinuationValidation(decoded);
      } catch (error) {
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
    async runValidation(input: unknown): Promise<ValidationStageResult> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeRunValidationInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });

      const ctx = Context.current();
      try {
        return await service.runValidation(decoded, {
          cancellationSignal: ctx.cancellationSignal,
          onHeartbeat: (details) => {
            ctx.heartbeat(details);
          },
        });
      } catch (error) {
        if (error instanceof CancelledFailure) {
          throw error;
        }
        if (isExecutorProcessTimeoutError(error)) {
          throw ApplicationFailure.nonRetryable("validation gate timed out", "task_environment_unavailable");
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },

    async assembleImplementationReport(
      input: unknown,
    ): Promise<ImplementationReportCandidateEnvelope> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeAssembleImplementationReportInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      try {
        return service.assembleImplementationReport(decoded);
      } catch (error) {
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}

export type ValidationActivities = ReturnType<typeof createValidationActivities>;
