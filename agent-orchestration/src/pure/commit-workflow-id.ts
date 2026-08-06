import { failDecode } from "../decode/errors.js";

export const COMMIT_WORKFLOW_ID_PREFIX = "lewo:commit:v1:";

/**
 * Temporal Run ID grammar accepted as source-run audit binding.
 * Lowercase UUID (any RFC-4122 version digit in the version nibble).
 */
export const TEMPORAL_RUN_ID_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

export function assertValidTemporalRunId(
  value: string,
  label = "sourceFirstExecutionRunId",
): void {
  if (!TEMPORAL_RUN_ID_PATTERN.test(value)) {
    failDecode(`${label}: must be a lowercase Temporal run UUID`);
  }
}

/**
 * Deterministic CommitTaskWorkflow ID bound to the exact source execution
 * (firstExecutionRunId), not the reusable RunTask workflowId alone.
 */
export function buildCommitWorkflowId(sourceFirstExecutionRunId: string): string {
  assertValidTemporalRunId(sourceFirstExecutionRunId);
  return `${COMMIT_WORKFLOW_ID_PREFIX}${sourceFirstExecutionRunId}`;
}

export function assertCommitWorkflowIdMatchesSourceRun(
  commitWorkflowId: string,
  sourceFirstExecutionRunId: string,
): void {
  const expected = buildCommitWorkflowId(sourceFirstExecutionRunId);
  if (commitWorkflowId !== expected) {
    throw new Error(
      "orchestration_invariant_failed: commit workflowId mismatch versus sourceFirstExecutionRunId",
    );
  }
}
