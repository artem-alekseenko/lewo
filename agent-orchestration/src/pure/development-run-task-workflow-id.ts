/**
 * DevelopmentRun-owned campaign RunTask child Workflow ID (TA020).
 *
 * Distinct from standalone Task Execution Plane identity
 * (`lewo:v1:<repositoryKey>:<taskKey>`).
 *
 * Form: `lewo:development-task:v1:<repositoryKey>:<planDigestHex>:<taskKey>`
 */

import { SHA256_DIGEST_PATTERN } from "../contracts/digests.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import { assertValidRepositoryKey, assertValidTaskKey } from "./keys.js";
import { planDigestHex } from "./development-run-workflow-id.js";

export const DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX =
  "lewo:development-task:v1:" as const;

const PLAN_DIGEST_HEX_PATTERN = /^[0-9a-f]{64}$/;

/**
 * Deterministic campaign-scoped RunTask child Workflow ID.
 * Same campaign (same planDigest) + same task → same ID (retry-safe).
 * New campaign revision → different planDigest → different ID.
 */
export function buildDevelopmentRunTaskWorkflowId(input: {
  repositoryKey: string;
  planDigest: TaskPlanDigest | string;
  taskKey: string;
}): string {
  assertValidRepositoryKey(input.repositoryKey);
  assertValidTaskKey(input.taskKey);
  if (
    typeof input.planDigest !== "string" ||
    !SHA256_DIGEST_PATTERN.test(input.planDigest)
  ) {
    throw new Error(
      "orchestration_invariant_failed: planDigest failed digest grammar",
    );
  }
  const hex = planDigestHex(input.planDigest);
  if (!PLAN_DIGEST_HEX_PATTERN.test(hex)) {
    throw new Error(
      "orchestration_invariant_failed: planDigestHex failed grammar",
    );
  }
  return `${DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX}${input.repositoryKey}:${hex}:${input.taskKey}`;
}

/**
 * Parse a campaign-scoped RunTask Workflow ID.
 * Fail closed on malformed IDs (including legacy standalone form).
 */
export function parseDevelopmentRunTaskWorkflowId(workflowId: string): {
  repositoryKey: string;
  planDigest: TaskPlanDigest;
  taskKey: string;
} {
  if (
    typeof workflowId !== "string" ||
    !workflowId.startsWith(DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX)
  ) {
    throw new Error(
      "orchestration_invariant_failed: not a DevelopmentRun task workflowId",
    );
  }
  const rest = workflowId.slice(DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX.length);
  // repositoryKey:planDigestHex:taskKey — hex is fixed 64 chars.
  const firstSep = rest.indexOf(":");
  if (firstSep <= 0) {
    throw new Error(
      "orchestration_invariant_failed: malformed DevelopmentRun task workflowId",
    );
  }
  const repositoryKey = rest.slice(0, firstSep);
  const afterRepo = rest.slice(firstSep + 1);
  const secondSep = afterRepo.indexOf(":");
  if (secondSep !== 64) {
    throw new Error(
      "orchestration_invariant_failed: malformed DevelopmentRun task workflowId planDigestHex",
    );
  }
  const hex = afterRepo.slice(0, 64);
  const taskKey = afterRepo.slice(65);
  assertValidRepositoryKey(repositoryKey);
  assertValidTaskKey(taskKey);
  if (!PLAN_DIGEST_HEX_PATTERN.test(hex)) {
    throw new Error(
      "orchestration_invariant_failed: DevelopmentRun task workflowId planDigestHex invalid",
    );
  }
  return {
    repositoryKey,
    planDigest: `sha256:${hex}` as TaskPlanDigest,
    taskKey,
  };
}

/**
 * True when workflowId uses the campaign-scoped DevelopmentRun child form.
 */
export function isDevelopmentRunTaskWorkflowId(workflowId: string): boolean {
  return (
    typeof workflowId === "string" &&
    workflowId.startsWith(DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX)
  );
}
