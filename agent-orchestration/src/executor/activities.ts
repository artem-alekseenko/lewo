import { CancelledFailure, Context } from "@temporalio/activity";
import type { ExecutionStageResult } from "../contracts/stages.js";
import { DecodeError } from "../decode/errors.js";
import { decodeRunExecutorInput } from "../decode/executor-activity.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import {
  isExecutorProcessTimeoutError,
} from "./process.js";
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
 * Registers only TA008 executor-owned Activities.
 */
export function createExecutorActivities(service: ExecutorService): {
  runExecutor: (input: unknown) => Promise<ExecutionStageResult>;
} {
  return {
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
          // Do not convert timeout into a successful ExecutionStageResult.
          throw error;
        }
        throw error;
      }
    },
  };
}

export type ExecutorActivities = ReturnType<typeof createExecutorActivities>;
