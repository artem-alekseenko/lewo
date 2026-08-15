import { assertValidRepositoryKey, assertValidTaskKey } from "./keys.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import {
  buildDevelopmentRunTaskWorkflowId,
  isDevelopmentRunTaskWorkflowId,
  parseDevelopmentRunTaskWorkflowId,
} from "./development-run-task-workflow-id.js";

export const WORKFLOW_ID_PREFIX = "lewo:v1:";

/**
 * Canonical standalone Task Execution Plane Workflow ID:
 * `lewo:v1:<repositoryKey>:<taskKey>`
 */
export function buildWorkflowId(
  repositoryKey: string,
  taskKey: string,
): string {
  assertValidRepositoryKey(repositoryKey);
  assertValidTaskKey(taskKey);
  return `${WORKFLOW_ID_PREFIX}${repositoryKey}:${taskKey}`;
}

/**
 * Legacy assertion: Workflow ID must equal standalone canonical form.
 * Prefer {@link assertRunTaskWorkflowIdMatches} for RunTask boundaries that
 * also accept DevelopmentRun campaign child IDs (TA020).
 */
export function assertWorkflowIdMatchesKeys(
  workflowId: string,
  repositoryKey: string,
  taskKey: string,
): void {
  const expected = buildWorkflowId(repositoryKey, taskKey);
  if (workflowId !== expected) {
    throw new Error(
      `orchestration_invariant_failed: workflowId mismatch (expected canonical key form)`,
    );
  }
}

/**
 * RunTask Workflow identity boundary (TA020):
 *
 * A. Standalone Task Execution Plane:
 *    `lewo:v1:<repositoryKey>:<taskKey>`
 *
 * B. DevelopmentRun-owned campaign child (requires matching authority):
 *    `lewo:development-task:v1:<repositoryKey>:<planDigestHex>:<taskKey>`
 *
 * Arbitrary / caller-selected Workflow IDs remain forbidden.
 */
export function assertRunTaskWorkflowIdMatches(input: {
  workflowId: string;
  repositoryKey: string;
  taskKey: string;
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
}): void {
  const { workflowId, repositoryKey, taskKey, taskDefinitionAuthority } =
    input;
  const standalone = buildWorkflowId(repositoryKey, taskKey);
  if (workflowId === standalone) {
    return;
  }

  if (!isDevelopmentRunTaskWorkflowId(workflowId)) {
    throw new Error(
      "orchestration_invariant_failed: workflowId mismatch (expected canonical key form)",
    );
  }

  if (taskDefinitionAuthority === undefined) {
    throw new Error(
      "orchestration_invariant_failed: campaign RunTask workflowId requires taskDefinitionAuthority",
    );
  }

  let parsed;
  try {
    parsed = parseDevelopmentRunTaskWorkflowId(workflowId);
  } catch {
    throw new Error(
      "orchestration_invariant_failed: malformed campaign RunTask workflowId",
    );
  }

  if (
    parsed.repositoryKey !== repositoryKey ||
    parsed.taskKey !== taskKey ||
    parsed.planDigest !== taskDefinitionAuthority.planDigest ||
    taskDefinitionAuthority.sourceRepositoryKey !== repositoryKey ||
    taskDefinitionAuthority.taskKey !== taskKey
  ) {
    throw new Error(
      "orchestration_invariant_failed: campaign RunTask workflowId authority binding mismatch",
    );
  }

  const expected = buildDevelopmentRunTaskWorkflowId({
    repositoryKey,
    planDigest: taskDefinitionAuthority.planDigest,
    taskKey,
  });
  if (workflowId !== expected) {
    throw new Error(
      "orchestration_invariant_failed: campaign RunTask workflowId mismatch",
    );
  }
}

/**
 * Accept standalone OR campaign-scoped sourceRunTaskWorkflowId when validating
 * TrustedTaskCompletion against a bound plan (TA020 coexistence).
 */
export function assertSourceRunTaskWorkflowIdForPlan(input: {
  sourceRunTaskWorkflowId: string;
  repositoryKey: string;
  taskKey: string;
  planDigest: string;
}): void {
  const standalone = buildWorkflowId(input.repositoryKey, input.taskKey);
  if (input.sourceRunTaskWorkflowId === standalone) {
    return;
  }
  const campaign = buildDevelopmentRunTaskWorkflowId({
    repositoryKey: input.repositoryKey,
    planDigest: input.planDigest,
    taskKey: input.taskKey,
  });
  if (input.sourceRunTaskWorkflowId === campaign) {
    return;
  }
  throw new Error(
    "orchestration_invariant_failed: sourceRunTaskWorkflowId must be canonical standalone or campaign-scoped for repository/task/plan",
  );
}
