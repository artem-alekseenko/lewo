/**
 * Post-settlement campaign continuation policy (TA028).
 *
 * Evaluated ONLY after:
 *   CommitTask success → TrustedTaskCompletion → checkout synchronization
 *   (when required) → operator pause latch (when latched)
 * and ONLY against the already-selected next eligible task.
 *
 * This module does not start RunTask, does not re-parse source plans, and
 * does not accept operator/executor/reviewer phase or task injection.
 *
 * Token/resource-budget stop policies are explicitly out of scope; they
 * SHOULD layer at this same post-settlement boundary later.
 */

import type { DevelopmentRunPhaseBoundary } from "../contracts/development-run.js";
import type { TrustedPlanTask } from "../plan/types.js";
import {
  inspectTrustedPhaseKey,
  taskHasTrustedPhaseKey,
} from "../plan/phase.js";

export type CampaignContinuationDecision =
  | { readonly kind: "continue" }
  | {
      readonly kind: "pause";
      readonly reason: "phase_boundary";
      readonly phaseBoundary: DevelopmentRunPhaseBoundary;
    };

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
 *   - legacy plan (no frozen phaseKey) → continue (no manufactured TA028 proof)
 *   - same phaseKey → continue (TA017 autonomous loop)
 *   - different phaseKey → pause phase_boundary
 *
 * Caller handles `next === none` as campaign complete / none_eligible_partial.
 * Do not call this for the campaign's first selected task (adoption/start
 * may begin mid-phase or at a phase edge).
 */
export function evaluateCampaignContinuationPolicy(input: {
  readonly currentTask: TrustedPlanTask;
  readonly nextTask: TrustedPlanTask;
}): CampaignContinuationDecision {
  if (input === null || typeof input !== "object") {
    fail("continuation policy input must be an object");
  }
  const currentHas = taskHasTrustedPhaseKey(input.currentTask);
  const nextHas = taskHasTrustedPhaseKey(input.nextTask);
  if (currentHas !== nextHas) {
    fail(
      "continuation policy must not mix phase-aware and legacy task rows",
    );
  }
  if (!currentHas || !nextHas) {
    // Pre-TA028 snapshot: no frozen phase authority, no phase-boundary pause.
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
  return {
    kind: "pause",
    reason: "phase_boundary",
    phaseBoundary: {
      completedPhaseKey,
      nextPhaseKey,
      nextTaskKey: input.nextTask.taskKey,
    },
  };
}
