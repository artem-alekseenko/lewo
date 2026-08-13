/**
 * Canonical DevelopmentRunWorkflow ID (TA016).
 *
 * `lewo:development:v1:<repositoryKey>:<planDigestHex>`
 * where planDigest = `sha256:<64-lowercase-hex>` and planDigestHex is the hex part.
 */

import { SHA256_DIGEST_PATTERN } from "../contracts/digests.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import { assertValidRepositoryKey } from "./keys.js";

export const DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX = "lewo:development:v1:";

const PLAN_DIGEST_HEX_PATTERN = /^[0-9a-f]{64}$/;

/**
 * Extract the 64-char lowercase hex from a validated task-plan digest.
 */
export function planDigestHex(planDigest: string): string {
  if (!SHA256_DIGEST_PATTERN.test(planDigest)) {
    throw new Error(
      "orchestration_invariant_failed: planDigest failed digest grammar",
    );
  }
  return planDigest.slice("sha256:".length);
}

/**
 * Canonical campaign Workflow ID for a bound TrustedPlanSnapshot.
 */
export function buildDevelopmentRunWorkflowId(
  repositoryKey: string,
  planDigest: TaskPlanDigest | string,
): string {
  assertValidRepositoryKey(repositoryKey);
  if (typeof planDigest !== "string" || !SHA256_DIGEST_PATTERN.test(planDigest)) {
    throw new Error(
      "orchestration_invariant_failed: planDigest failed digest grammar",
    );
  }
  const hex = planDigestHex(planDigest);
  if (!PLAN_DIGEST_HEX_PATTERN.test(hex)) {
    throw new Error(
      "orchestration_invariant_failed: planDigestHex failed grammar",
    );
  }
  return `${DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX}${repositoryKey}:${hex}`;
}

/**
 * Workflow-boundary assertion: Temporal workflowId must equal the canonical
 * campaign ID derived from repositoryKey + planDigest.
 */
export function assertDevelopmentRunWorkflowIdMatches(
  workflowId: string,
  repositoryKey: string,
  planDigest: TaskPlanDigest | string,
): void {
  const expected = buildDevelopmentRunWorkflowId(repositoryKey, planDigest);
  if (workflowId !== expected) {
    throw new Error(
      "orchestration_invariant_failed: DevelopmentRun workflowId mismatch",
    );
  }
}

/**
 * Parse a canonical DevelopmentRun workflowId into repositoryKey + planDigest.
 * Fail closed on malformed IDs.
 */
export function parseDevelopmentRunWorkflowId(workflowId: string): {
  repositoryKey: string;
  planDigest: TaskPlanDigest;
} {
  if (
    typeof workflowId !== "string" ||
    !workflowId.startsWith(DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX)
  ) {
    throw new Error(
      "orchestration_invariant_failed: not a DevelopmentRun workflowId",
    );
  }
  const rest = workflowId.slice(DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX.length);
  const sep = rest.lastIndexOf(":");
  if (sep <= 0 || sep === rest.length - 1) {
    throw new Error(
      "orchestration_invariant_failed: malformed DevelopmentRun workflowId",
    );
  }
  const repositoryKey = rest.slice(0, sep);
  const hex = rest.slice(sep + 1);
  assertValidRepositoryKey(repositoryKey);
  if (!PLAN_DIGEST_HEX_PATTERN.test(hex)) {
    throw new Error(
      "orchestration_invariant_failed: DevelopmentRun workflowId planDigestHex invalid",
    );
  }
  const planDigest = `sha256:${hex}` as TaskPlanDigest;
  return { repositoryKey, planDigest };
}
