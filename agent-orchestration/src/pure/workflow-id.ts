import { assertValidRepositoryKey, assertValidTaskKey } from "./keys.js";

export const WORKFLOW_ID_PREFIX = "lewo:v1:";

/**
 * Canonical Workflow ID: lewo:v1:<repositoryKey>:<taskKey>
 */
export function buildWorkflowId(
  repositoryKey: string,
  taskKey: string,
): string {
  assertValidRepositoryKey(repositoryKey);
  assertValidTaskKey(taskKey);
  return `${WORKFLOW_ID_PREFIX}${repositoryKey}:${taskKey}`;
}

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
