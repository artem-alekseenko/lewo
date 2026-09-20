import { ApplicationFailure, CancelledFailure, Context } from "@temporalio/activity";
import type { ExecutionStageResult } from "../contracts/stages.js";
import { DecodeError } from "../decode/errors.js";
import { decodeRunCorrectionInput } from "../decode/correction-activity.js";
import { decodeImportContinuationDraftInput, decodeRunExecutorInput } from "../decode/executor-activity.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import { isExecutorProcessTimeoutError } from "./process.js";
import { ExecutorAttemptInterruptedError } from "./attempt-journal.js";
import type { ExecutorService } from "./service.js";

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
 * Production Temporal Activities for agent-executor.
 * Registers runExecutor and runCorrection only.
 */
export function createExecutorActivities(service: ExecutorService): {
  importContinuationDraft: (input: unknown) => Promise<ExecutionStageResult>;
  runExecutor: (input: unknown) => Promise<ExecutionStageResult>;
  runCorrection: (input: unknown) => Promise<ExecutionStageResult>;
} {
  return {
    async importContinuationDraft(input: unknown): Promise<ExecutionStageResult> {
      const decoded = decodeActivityInputOrFail(() => decodeImportContinuationDraftInput(input));
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      try {
        return service.importContinuationDraft(decoded);
      } catch (error) {
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
    async runExecutor(input: unknown): Promise<ExecutionStageResult> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeRunExecutorInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });

      const ctx = Context.current();
      try {
        return await service.runExecutor(decoded, {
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
          throw error;
        }
        if (error instanceof ExecutorAttemptInterruptedError) {
          throw ApplicationFailure.nonRetryable(
            error.message,
            "executor_attempt_interrupted",
          );
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },

    async runCorrection(input: unknown): Promise<ExecutionStageResult> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeRunCorrectionInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });

      const ctx = Context.current();
      try {
        return await service.runCorrection(decoded, {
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
          throw error;
        }
        if (error instanceof ExecutorAttemptInterruptedError) {
          throw ApplicationFailure.nonRetryable(
            error.message,
            "executor_attempt_interrupted",
          );
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}

export type ExecutorActivities = ReturnType<typeof createExecutorActivities>;
