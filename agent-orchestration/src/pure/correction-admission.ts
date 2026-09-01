import type { OrchestrationPolicyV1 } from "../contracts/enums.js";

export interface CorrectionCounters {
  correctionAttempts: number;
  logicalImplementationAttempt: number;
  executorRenderAttempt: number;
}

export type CorrectionAdmissionDecision =
  | {
      kind: "admitted";
      next: CorrectionCounters;
    }
  | {
      kind: "limit_blocked";
      attempts: number;
    };

/**
 * Admit a trusted correction trigger under orchestration policy budgets.
 * Atomically (Workflow semantics): correctionAttempts += 1,
 * logicalImplementationAttempt += 1, executor render resets to 0.
 *
 * After `policy.maxCorrectionAttempts` corrections have been admitted,
 * further triggers are blocked with attempts equal to that cap and no
 * additional correction process is spawned.
 */
export function admitCorrection(input: {
  counters: CorrectionCounters;
  policy: OrchestrationPolicyV1;
}): CorrectionAdmissionDecision {
  if (input.counters.correctionAttempts >= input.policy.maxCorrectionAttempts) {
    return {
      kind: "limit_blocked",
      attempts: input.policy.maxCorrectionAttempts,
    };
  }
  return {
    kind: "admitted",
    next: {
      correctionAttempts: input.counters.correctionAttempts + 1,
      logicalImplementationAttempt:
        input.counters.logicalImplementationAttempt + 1,
      executorRenderAttempt: 0,
    },
  };
}

export function canRetryExecutorRender(input: {
  renderAttempt: number;
  policy: OrchestrationPolicyV1;
}): boolean {
  return input.renderAttempt + 1 < input.policy.maxExecutorRenderAttempts;
}

export function canRetryReviewerRender(input: {
  renderAttempt: number;
  policy: OrchestrationPolicyV1;
}): boolean {
  return input.renderAttempt + 1 < input.policy.maxReviewRenderAttempts;
}
