/**
 * Pure deterministic eligible-task selection primitive (TA015).
 *
 * For later TA016/TA017 use. No persistence / cursor / Workflow.
 */

import { SHA256_DIGEST_PATTERN } from "../contracts/digests.js";
import { KEY_PATTERN, KEY_MAX_LENGTH } from "../pure/keys.js";
import { assertTrustedPlanSnapshotIntegrity } from "./canonicalize.js";
import { failPlan } from "./errors.js";
import type {
  EligibleTaskSelection,
  PlanEligibilityCompletion,
  TrustedPlanSnapshot,
  TrustedPlanTask,
} from "./types.js";

function assertCompletionShape(
  completion: PlanEligibilityCompletion,
  label: string,
): void {
  if (completion === null || typeof completion !== "object") {
    failPlan("eligibility_input_invalid", `${label} must be an object`);
  }
  if (typeof completion.taskKey !== "string") {
    failPlan("eligibility_input_invalid", `${label}.taskKey must be string`);
  }
  if (
    completion.taskKey.length === 0 ||
    completion.taskKey.length > KEY_MAX_LENGTH ||
    !KEY_PATTERN.test(completion.taskKey)
  ) {
    failPlan("eligibility_input_invalid", `${label}.taskKey failed KEY_PATTERN`);
  }
  if (typeof completion.definitionDigest !== "string") {
    failPlan(
      "eligibility_input_invalid",
      `${label}.definitionDigest must be string`,
    );
  }
  if (!SHA256_DIGEST_PATTERN.test(completion.definitionDigest)) {
    failPlan(
      "eligibility_input_invalid",
      `${label}.definitionDigest failed digest grammar`,
    );
  }
}

/**
 * Select the next eligible task from a bound plan.
 *
 * Rules:
 * 1. completion entries must be well-formed;
 * 2. each completion.taskKey must exist in the plan;
 * 3. each completion.definitionDigest must equal the plan manifest digest
 *    for that task (malformed / forged completions cannot authorize);
 * 4. duplicate completion taskKeys fail closed;
 * 5. a task is eligible when not completed and every dependsOn task is
 *    completed with matching digests;
 * 6. among eligible tasks, lowest ordinal wins;
 * 7. none_eligible when no task qualifies.
 */
export function selectEligibleTask(input: {
  plan: TrustedPlanSnapshot;
  completed: readonly PlanEligibilityCompletion[];
}): EligibleTaskSelection {
  if (input === null || typeof input !== "object") {
    failPlan("eligibility_input_invalid", "selectEligibleTask input invalid");
  }
  if (input.plan === null || typeof input.plan !== "object") {
    failPlan("eligibility_input_invalid", "plan must be a TrustedPlanSnapshot");
  }
  if (!Array.isArray(input.completed)) {
    failPlan("eligibility_input_invalid", "completed must be an array");
  }

  // Refuse corrupted compact manifest authority before dependsOn/ordinal use.
  assertTrustedPlanSnapshotIntegrity(input.plan);

  const byKey = new Map<string, TrustedPlanTask>();
  for (const task of input.plan.tasks) {
    byKey.set(task.taskKey, task);
  }

  const completedDigests = new Map<string, string>();
  for (let i = 0; i < input.completed.length; i += 1) {
    const entry = input.completed[i]!;
    assertCompletionShape(entry, `completed[${i}]`);
    const planTask = byKey.get(entry.taskKey);
    if (planTask === undefined) {
      failPlan(
        "eligibility_input_invalid",
        "completed taskKey is not in TrustedPlanSnapshot",
      );
    }
    if (entry.definitionDigest !== planTask.definitionDigest) {
      failPlan(
        "eligibility_input_invalid",
        "completed definitionDigest does not match plan manifest",
      );
    }
    if (completedDigests.has(entry.taskKey)) {
      failPlan(
        "eligibility_input_invalid",
        "duplicate completed taskKey",
      );
    }
    completedDigests.set(entry.taskKey, entry.definitionDigest);
  }

  const eligible: TrustedPlanTask[] = [];
  for (const task of input.plan.tasks) {
    if (completedDigests.has(task.taskKey)) {
      continue;
    }
    let depsSatisfied = true;
    for (const dep of task.dependsOn) {
      const depDigest = completedDigests.get(dep);
      if (depDigest === undefined) {
        depsSatisfied = false;
        break;
      }
      const depTask = byKey.get(dep);
      if (depTask === undefined || depDigest !== depTask.definitionDigest) {
        depsSatisfied = false;
        break;
      }
    }
    if (depsSatisfied) {
      eligible.push(task);
    }
  }

  if (eligible.length === 0) {
    return { kind: "none_eligible" };
  }

  eligible.sort((a, b) => {
    if (a.ordinal !== b.ordinal) {
      return a.ordinal - b.ordinal;
    }
    // Deterministic tie-break (should not happen with unique ordinals).
    return a.taskKey < b.taskKey ? -1 : a.taskKey > b.taskKey ? 1 : 0;
  });

  return { kind: "eligible", task: eligible[0]! };
}
