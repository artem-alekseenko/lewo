/**
 * Exact trusted task-definition resolver / digest proof (TA015).
 *
 * Mandatory before TA016 may invoke RunTaskWorkflow.
 * Always re-reads the bound Git revision — never working-tree tasks.md.
 */

import {
  assertTrustedPlanSnapshotIntegrity,
  canonicalizeTaskDefinitionV1,
  digestTaskDefinitionV1,
} from "./canonicalize.js";
import { failPlan } from "./errors.js";
import { readPlanBlobAtRevision } from "./git-plan-source.js";
import { parseSpeckitTasksMarkdown } from "./parse-speckit.js";
import type {
  ResolvedTrustedTaskDefinition,
  TrustedPlanSnapshot,
} from "./types.js";

export interface ResolveTrustedTaskDefinitionDeps {
  readonly resolveRepositoryRoot: (repositoryKey: string) => string;
}

function sameStringArray(
  a: readonly string[],
  b: readonly string[],
): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) {
      return false;
    }
  }
  return true;
}

/**
 * Locate task in compact manifest → verify planDigest → re-read definition
 * from exact Git revision → canonicalize → recompute digest → prove compact
 * row + definitionDigest equality → return.
 */
export function resolveTrustedTaskDefinition(
  plan: TrustedPlanSnapshot,
  taskKey: string,
  deps: ResolveTrustedTaskDefinitionDeps,
): ResolvedTrustedTaskDefinition {
  assertTrustedPlanSnapshotIntegrity(plan);

  if (typeof taskKey !== "string" || taskKey.length === 0) {
    failPlan("task_not_in_plan", "taskKey must be a non-empty string");
  }

  const manifestTask = plan.tasks.find((t) => t.taskKey === taskKey);
  if (manifestTask === undefined) {
    failPlan("task_not_in_plan", "taskKey is not present in TrustedPlanSnapshot");
  }

  let repositoryRoot: string;
  try {
    repositoryRoot = deps.resolveRepositoryRoot(plan.sourceRepositoryKey);
  } catch {
    failPlan(
      "repository_key_mismatch",
      "plan sourceRepositoryKey is unknown or mismatched",
    );
  }

  const markdown = readPlanBlobAtRevision({
    repositoryRoot,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
  });

  const parsed = parseSpeckitTasksMarkdown(markdown);
  const found = parsed.tasks.find((t) => t.taskKey === taskKey);
  if (found === undefined) {
    failPlan(
      "definition_digest_mismatch",
      "task absent from bound Git plan source at planSourceRevision",
    );
  }

  const definitionDigest = digestTaskDefinitionV1(found.canonical);
  if (definitionDigest !== manifestTask.definitionDigest) {
    failPlan(
      "definition_digest_mismatch",
      "recomputed definitionDigest does not match TrustedPlanSnapshot",
    );
  }

  // Compact row authority must match the exact Git-bound parse (not only digest).
  if (
    found.taskKey !== manifestTask.taskKey ||
    found.ordinal !== manifestTask.ordinal ||
    !sameStringArray(found.dependsOn, manifestTask.dependsOn)
  ) {
    failPlan(
      "definition_digest_mismatch",
      "TrustedPlanSnapshot compact row does not match bound Git plan source",
    );
  }
  if (manifestTask.phaseKey !== undefined) {
    if (found.phaseKey !== manifestTask.phaseKey) {
      failPlan(
        "definition_digest_mismatch",
        "TrustedPlanSnapshot phaseKey does not match bound Git plan source",
      );
    }
  }

  const canonicalUtf8 = canonicalizeTaskDefinitionV1(found.canonical);
  return {
    taskKey,
    definitionDigest,
    canonical: found.canonical,
    canonicalUtf8,
  };
}
