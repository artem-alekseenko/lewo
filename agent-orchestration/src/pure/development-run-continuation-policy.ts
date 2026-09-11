/**
 * Post-settlement campaign continuation policy (TA028 + TA030).
 *
 * Evaluated ONLY after:
 *   CommitTask success → TrustedTaskCompletion → checkout synchronization
 *   (when required) → operator pause latch (when latched)
 * and ONLY against the already-selected next eligible task.
 *
 * Resource-budget decisions share this same post-settlement boundary and
 * take precedence over phase_boundary when both would apply.
 *
 * This module does not start RunTask, does not re-parse source plans, and
 * does not accept operator/executor/reviewer phase or task injection.
 */

import type { DevelopmentRunPhaseBoundary } from "../contracts/development-run.js";
import type { CampaignResourceBudgetPolicyV1 } from "../contracts/campaign-resource-budget.js";
import type { ResourceBudgetExhaustedDimension } from "../contracts/campaign-resource-budget.js";
import type { ResourceBudgetThresholdDimension } from "../contracts/campaign-resource-budget.js";
import type { CampaignResourceUsageV1 } from "../contracts/resource-usage.js";
import type { TrustedPlanTask } from "../plan/types.js";
import type { CampaignTaskBatchStateV1 } from "../contracts/campaign-task-batch.js";
import {
  inspectTrustedPhaseKey,
  taskHasTrustedPhaseKey,
} from "../plan/phase.js";
import { evaluateCampaignResourceContinuation } from "./campaign-resource-budget.js";
import { isCampaignTaskBatchExhausted } from "./campaign-task-batch.js";
import type { CampaignPhaseWindowStateV1 } from "../contracts/campaign-phase-window.js";
import { assertCampaignPhaseWindowState } from "./campaign-phase-window.js";

export type CampaignContinuationDecision =
  | { readonly kind: "continue"; readonly phaseBoundary?: DevelopmentRunPhaseBoundary }
  | {
      readonly kind: "pause";
      readonly reason: "resource_accounting_unproven";
    }
  | {
      readonly kind: "pause";
      readonly reason: "resource_budget_exhausted";
      readonly exhaustedDimensions: readonly ResourceBudgetExhaustedDimension[];
    }
  | {
      readonly kind: "pause";
      readonly reason: "resource_budget_threshold_reached";
      readonly thresholdReachedDimensions: readonly ResourceBudgetThresholdDimension[];
    }
  | {
      readonly kind: "pause";
      readonly reason: "phase_boundary";
      readonly phaseBoundary: DevelopmentRunPhaseBoundary;
    }
  | { readonly kind: "pause"; readonly reason: "task_count_limit" };

export class CampaignContinuationPolicyError extends Error {
  readonly kind = "campaign_continuation_policy_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "CampaignContinuationPolicyError";
  }
}

function fail(message: string): never {
  throw new CampaignContinuationPolicyError(message);
}

function evaluatePhaseContinuation(input: {
  readonly currentTask: TrustedPlanTask;
  readonly nextTask: TrustedPlanTask;
  readonly phaseWindow?: CampaignPhaseWindowStateV1 | null;
}): CampaignContinuationDecision {
  const currentHas = taskHasTrustedPhaseKey(input.currentTask);
  const nextHas = taskHasTrustedPhaseKey(input.nextTask);
  if (currentHas !== nextHas) {
    fail(
      "continuation policy must not mix phase-aware and legacy task rows",
    );
  }
  if (!currentHas || !nextHas) {
    return { kind: "continue" };
  }

  const completedPhaseKey = inspectTrustedPhaseKey(input.currentTask.phaseKey);
  const nextPhaseKey = inspectTrustedPhaseKey(input.nextTask.phaseKey);
  if (completedPhaseKey === null || nextPhaseKey === null) {
    fail("phase-aware continuation requires exact-decoded phaseKey on both tasks");
  }
  if (completedPhaseKey === nextPhaseKey) {
    return { kind: "continue" };
  }
  if (typeof input.nextTask.taskKey !== "string" || input.nextTask.taskKey.length === 0) {
    fail("nextTask.taskKey must be a non-empty string");
  }
  const phaseBoundary = {
    completedPhaseKey,
    nextPhaseKey,
    nextTaskKey: input.nextTask.taskKey,
  } satisfies DevelopmentRunPhaseBoundary;
  if (input.phaseWindow !== undefined && input.phaseWindow !== null) {
    assertCampaignPhaseWindowState(input.phaseWindow);
    if (input.phaseWindow.completedPhasesInRun + 1 < input.phaseWindow.maxPhasesPerRun) {
      return { kind: "continue", phaseBoundary };
    }
  }
  return {
    kind: "pause",
    reason: "phase_boundary",
    phaseBoundary,
  };
}

/**
 * Decide whether the campaign may Continue-As-New into `nextTask`.
 *
 * Precedence owned by the supervisor BEFORE this function is called:
 *   1. hard terminal / invariant / non-recoverable failure
 *   2. existing blocked / retry-safe failed pause
 *   3. checkout_synchronization_required
 *   4. explicit operator pause already latched (after_commit_before_next /
 *      operator_requested)
 *
 * This function then:
 *   - resource_accounting_unproven (token cap + unavailable usage)
 *   - resource_budget_exhausted (consumed >= max)
 *   - resource_budget_threshold_reached (consumed/max >= stopThreshold)
 *   - task_count_limit (successful commits in this run window >= configured max)
 *   - legacy plan (no frozen phaseKey) → continue
 *   - same phaseKey → continue
 *   - different phaseKey → pause phase_boundary
 *
 * Caller handles `next === none` as campaign complete (do not resource-pause
 * merely because the final task crossed a continuation threshold).
 */
export function evaluateCampaignContinuationPolicy(input: {
  readonly currentTask: TrustedPlanTask;
  readonly nextTask: TrustedPlanTask;
  readonly resourceBudgetPolicy?: CampaignResourceBudgetPolicyV1 | null;
  readonly resourceUsage?: CampaignResourceUsageV1;
  readonly taskBatch?: CampaignTaskBatchStateV1 | null;
  readonly phaseWindow?: CampaignPhaseWindowStateV1 | null;
}): CampaignContinuationDecision {
  if (input === null || typeof input !== "object") {
    fail("continuation policy input must be an object");
  }
  if (
    input.resourceBudgetPolicy !== undefined &&
    input.resourceBudgetPolicy !== null
  ) {
    if (input.resourceUsage === undefined) {
      fail("resource budget policy requires campaign resource usage");
    }
    const resource = evaluateCampaignResourceContinuation({
      policy: input.resourceBudgetPolicy,
      usage: input.resourceUsage,
    });
    if (resource.kind === "pause") {
      if (resource.reason === "resource_accounting_unproven") {
        return { kind: "pause", reason: "resource_accounting_unproven" };
      }
      if (resource.reason === "resource_budget_exhausted") {
        return {
          kind: "pause",
          reason: "resource_budget_exhausted",
          exhaustedDimensions: resource.exhaustedDimensions,
        };
      }
      return {
        kind: "pause",
        reason: "resource_budget_threshold_reached",
        thresholdReachedDimensions: resource.thresholdReachedDimensions,
      };
    }
  }
  if (isCampaignTaskBatchExhausted(input.taskBatch ?? null)) {
    return { kind: "pause", reason: "task_count_limit" };
  }
  return evaluatePhaseContinuation({
    currentTask: input.currentTask,
    nextTask: input.nextTask,
    ...(input.phaseWindow !== undefined ? { phaseWindow: input.phaseWindow } : {}),
  });
}
