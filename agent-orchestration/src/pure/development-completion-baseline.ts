/**
 * Trusted development completion baseline binding (TA019).
 *
 * Source JSON is human-reviewed legacy adoption authority. Digests and task
 * keys are derived only from the bound TrustedPlanSnapshot at the same exact
 * planSourceRevision. Checkbox Markdown is never authority.
 */

import {
  DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
  TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
  type BaselineTaskCompletion,
  type DevelopmentCompletionBaselineSourceV1,
  type TrustedDevelopmentCompletionBaselineV1,
} from "../contracts/development-completion-baseline.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import { brandTaskPlanDigest } from "../decode/digests.js";
import { sha256HexDigest } from "../validate/hash.js";
import { assertTrustedPlanSnapshotIntegrity } from "../plan/canonicalize.js";
import { failPlan } from "../plan/errors.js";
import { assertValidSourcePlanLocator } from "../plan/locator.js";
import {
  assertValidSpeckitTaskId,
  mapSpeckitTaskIdToTaskKey,
} from "../plan/task-key-map.js";
import type {
  PlanEligibilityCompletion,
  TrustedPlanSnapshot,
} from "../plan/types.js";
import { assertValidRepositoryKey, assertValidTaskKey } from "./keys.js";

export class DevelopmentCompletionBaselineError extends Error {
  readonly kind = "development_completion_baseline_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "DevelopmentCompletionBaselineError";
  }
}

function fail(message: string): never {
  throw new DevelopmentCompletionBaselineError(message);
}

/**
 * Parse the human-reviewed source artifact (exact keys).
 */
export function parseDevelopmentCompletionBaselineSource(
  value: unknown,
  label = "DevelopmentCompletionBaselineSource",
): DevelopmentCompletionBaselineSourceV1 {
  if (value === null || typeof value !== "object") {
    fail(`${label} must be an object`);
  }
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj);
  if (keys.length !== 2) {
    fail(`${label}: exact keys schemaVersion, completedSourceTaskIds required`);
  }
  for (const key of keys) {
    if (key !== "schemaVersion" && key !== "completedSourceTaskIds") {
      fail(`${label}: unknown field ${key}`);
    }
  }
  if (obj.schemaVersion !== DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION) {
    fail(`${label}.schemaVersion unsupported`);
  }
  if (!Array.isArray(obj.completedSourceTaskIds)) {
    fail(`${label}.completedSourceTaskIds must be an array`);
  }
  if (obj.completedSourceTaskIds.length === 0) {
    fail(`${label}.completedSourceTaskIds must be non-empty`);
  }
  const completedSourceTaskIds: string[] = [];
  for (let i = 0; i < obj.completedSourceTaskIds.length; i += 1) {
    const id = obj.completedSourceTaskIds[i];
    if (typeof id !== "string") {
      fail(`${label}.completedSourceTaskIds[${i}] must be string`);
    }
    try {
      assertValidSpeckitTaskId(id);
    } catch {
      fail(`${label}.completedSourceTaskIds[${i}] malformed Speckit task id`);
    }
    completedSourceTaskIds.push(id);
  }
  return {
    schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
    completedSourceTaskIds,
  };
}

/**
 * Canonical UTF-8 preimage for baselineDigest (trusted bound form without digest).
 */
export function canonicalizeTrustedDevelopmentCompletionBaselineBody(input: {
  sourceRepositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  planDigest: string;
  baselineSourceLocator: string;
  tasks: readonly BaselineTaskCompletion[];
}): string {
  return JSON.stringify({
    schemaVersion: TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
    sourceRepositoryKey: input.sourceRepositoryKey,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
    planDigest: input.planDigest,
    baselineSourceLocator: input.baselineSourceLocator,
    tasks: input.tasks.map((task) => ({
      taskKey: task.taskKey,
      definitionDigest: task.definitionDigest,
      sourceTaskId: task.sourceTaskId,
    })),
  });
}

export function digestTrustedDevelopmentCompletionBaselineBody(input: {
  sourceRepositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  planDigest: string;
  baselineSourceLocator: string;
  tasks: readonly BaselineTaskCompletion[];
}): TaskPlanDigest {
  const canonical = canonicalizeTrustedDevelopmentCompletionBaselineBody(input);
  return brandTaskPlanDigest(
    sha256HexDigest(new TextEncoder().encode(canonical)),
  );
}

/**
 * Bind source baseline ids to an exact TrustedPlanSnapshot.
 *
 * Proves:
 * 1. each source task exists in the plan (via canonical taskKey mapping);
 * 2. definitionDigest comes from that plan;
 * 3. no duplicates;
 * 4. dependency-closed (every dependsOn of a baseline task is also baseline);
 * 5. malformed / unknown tasks fail closed.
 */
export function bindTrustedDevelopmentCompletionBaseline(input: {
  plan: TrustedPlanSnapshot;
  baselineSourceLocator: string;
  source: DevelopmentCompletionBaselineSourceV1;
}): TrustedDevelopmentCompletionBaselineV1 {
  const { plan, baselineSourceLocator, source } = input;

  try {
    assertTrustedPlanSnapshotIntegrity(plan);
  } catch {
    fail("baseline bind requires intact TrustedPlanSnapshot");
  }

  try {
    assertValidRepositoryKey(plan.sourceRepositoryKey);
  } catch {
    fail("plan.sourceRepositoryKey invalid");
  }
  try {
    assertValidSourcePlanLocator(baselineSourceLocator);
  } catch {
    fail("baselineSourceLocator invalid");
  }
  if (baselineSourceLocator.length === 0) {
    fail("baselineSourceLocator must be non-empty");
  }

  if (source.schemaVersion !== DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION) {
    fail("baseline source schemaVersion unsupported");
  }

  const byKey = new Map(
    plan.tasks.map((task) => [task.taskKey, task] as const),
  );
  const seenSource = new Set<string>();
  const seenKeys = new Set<string>();
  const tasks: BaselineTaskCompletion[] = [];

  for (let i = 0; i < source.completedSourceTaskIds.length; i += 1) {
    const sourceTaskId = source.completedSourceTaskIds[i]!;
    if (seenSource.has(sourceTaskId)) {
      fail(`duplicate baseline source task id ${sourceTaskId}`);
    }
    seenSource.add(sourceTaskId);

    let taskKey: string;
    try {
      taskKey = mapSpeckitTaskIdToTaskKey(sourceTaskId);
      assertValidTaskKey(taskKey);
    } catch {
      fail(`malformed baseline source task id ${sourceTaskId}`);
    }

    if (seenKeys.has(taskKey)) {
      fail(`duplicate baseline taskKey ${taskKey}`);
    }
    seenKeys.add(taskKey);

    const planTask = byKey.get(taskKey);
    if (planTask === undefined) {
      fail(`baseline task ${sourceTaskId} is not in TrustedPlanSnapshot`);
    }

    tasks.push({
      taskKey,
      definitionDigest: planTask.definitionDigest,
      sourceTaskId,
    });
  }

  // Dependency closure: every dependsOn of a baseline task must also be baseline.
  for (const entry of tasks) {
    const planTask = byKey.get(entry.taskKey)!;
    for (const dep of planTask.dependsOn) {
      if (!seenKeys.has(dep)) {
        fail(
          `baseline is not dependency-closed: ${entry.sourceTaskId} depends on missing ${dep}`,
        );
      }
    }
  }

  const baselineDigest = digestTrustedDevelopmentCompletionBaselineBody({
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    planDigest: plan.planDigest,
    baselineSourceLocator,
    tasks,
  });

  const baseline: TrustedDevelopmentCompletionBaselineV1 = {
    schemaVersion: TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    planDigest: plan.planDigest,
    baselineSourceLocator,
    baselineDigest,
    tasks,
  };

  assertTrustedDevelopmentCompletionBaseline(baseline, plan);
  return baseline;
}

/**
 * Re-verify a trusted baseline against its bound plan (checkpoint / decode).
 */
export function assertTrustedDevelopmentCompletionBaseline(
  baseline: TrustedDevelopmentCompletionBaselineV1,
  plan: TrustedPlanSnapshot,
): void {
  if (baseline.schemaVersion !== TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION) {
    fail("trusted baseline schemaVersion unsupported");
  }
  if (baseline.sourceRepositoryKey !== plan.sourceRepositoryKey) {
    fail("baseline.sourceRepositoryKey must equal plan.sourceRepositoryKey");
  }
  if (baseline.planSourceRevision !== plan.planSourceRevision) {
    fail("baseline.planSourceRevision must equal plan.planSourceRevision");
  }
  if (baseline.sourcePlanLocator !== plan.sourcePlanLocator) {
    fail("baseline.sourcePlanLocator must equal plan.sourcePlanLocator");
  }
  if (baseline.planDigest !== plan.planDigest) {
    fail("baseline.planDigest must equal plan.planDigest");
  }
  if (baseline.tasks.length === 0) {
    fail("trusted baseline tasks must be non-empty");
  }

  const byKey = new Map(
    plan.tasks.map((task) => [task.taskKey, task] as const),
  );
  const seen = new Set<string>();
  for (let i = 0; i < baseline.tasks.length; i += 1) {
    const entry = baseline.tasks[i]!;
    try {
      assertValidTaskKey(entry.taskKey);
      assertValidSpeckitTaskId(entry.sourceTaskId);
    } catch {
      fail(`baseline.tasks[${i}] malformed task identity`);
    }
    if (mapSpeckitTaskIdToTaskKey(entry.sourceTaskId) !== entry.taskKey) {
      fail(`baseline.tasks[${i}] sourceTaskId/taskKey mapping mismatch`);
    }
    if (seen.has(entry.taskKey)) {
      fail(`duplicate baseline taskKey ${entry.taskKey}`);
    }
    seen.add(entry.taskKey);
    const planTask = byKey.get(entry.taskKey);
    if (planTask === undefined) {
      fail(`baseline.tasks[${i}] not in plan`);
    }
    if (entry.definitionDigest !== planTask.definitionDigest) {
      fail(`baseline.tasks[${i}] definitionDigest mismatch versus plan`);
    }
  }
  for (const entry of baseline.tasks) {
    const planTask = byKey.get(entry.taskKey)!;
    for (const dep of planTask.dependsOn) {
      if (!seen.has(dep)) {
        fail(`baseline dependency closure broken for ${entry.taskKey}`);
      }
    }
  }

  const expected = digestTrustedDevelopmentCompletionBaselineBody({
    sourceRepositoryKey: baseline.sourceRepositoryKey,
    planSourceRevision: baseline.planSourceRevision,
    sourcePlanLocator: baseline.sourcePlanLocator,
    planDigest: baseline.planDigest,
    baselineSourceLocator: baseline.baselineSourceLocator,
    tasks: baseline.tasks,
  });
  if (baseline.baselineDigest !== expected) {
    fail("baseline.baselineDigest integrity check failed");
  }
}

/**
 * Project baseline entries into eligibility completions (taskKey + digest only).
 */
export function projectBaselineForEligibility(
  baseline: TrustedDevelopmentCompletionBaselineV1 | null | undefined,
): PlanEligibilityCompletion[] {
  if (baseline == null) {
    return [];
  }
  return baseline.tasks.map((task) => ({
    taskKey: task.taskKey,
    definitionDigest: task.definitionDigest,
  }));
}

/**
 * Optional diagnostic: verify Speckit checkbox state at the exact Git markdown
 * is consistent with the proposed baseline. Checkbox is NEVER authority —
 * mismatches are reported as diagnostic failures when callers opt in.
 */
export function assertBaselineCheckboxConsistency(input: {
  markdown: string;
  source: DevelopmentCompletionBaselineSourceV1;
}): void {
  const checked = new Set<string>();
  const unchecked = new Set<string>();
  const lineRe =
    /^- \[([ xX])\] (T[0-9]{3,})\b/gm;
  for (;;) {
    const match = lineRe.exec(input.markdown);
    if (match === null) {
      break;
    }
    const box = match[1]!;
    const id = match[2]!;
    if (box === "x" || box === "X") {
      checked.add(id);
    } else {
      unchecked.add(id);
    }
  }
  for (const id of input.source.completedSourceTaskIds) {
    if (unchecked.has(id)) {
      fail(
        `checkbox diagnostic: baseline id ${id} is unchecked in plan markdown`,
      );
    }
    if (!checked.has(id) && !unchecked.has(id)) {
      fail(
        `checkbox diagnostic: baseline id ${id} absent from plan markdown`,
      );
    }
  }
}

/**
 * Plan-authority error bridge when bind is invoked from Client paths that
 * already speak PlanAuthorityError.
 */
export function bindTrustedDevelopmentCompletionBaselineOrPlanError(input: {
  plan: TrustedPlanSnapshot;
  baselineSourceLocator: string;
  source: DevelopmentCompletionBaselineSourceV1;
}): TrustedDevelopmentCompletionBaselineV1 {
  try {
    return bindTrustedDevelopmentCompletionBaseline(input);
  } catch (error) {
    if (error instanceof DevelopmentCompletionBaselineError) {
      failPlan("eligibility_input_invalid", error.message);
    }
    throw error;
  }
}
