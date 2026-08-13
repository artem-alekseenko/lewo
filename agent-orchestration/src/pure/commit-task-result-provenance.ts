/**
 * Common CommitTaskResult provenance assertion (TA017).
 *
 * Used by DevelopmentRunWorkflow BEFORE branching on committed vs failed so a
 * forged/mismatched CommitFailedResult cannot become an authoritative
 * kind=commit campaign terminal.
 */

import type { CommitTaskResult } from "../contracts/commit.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { buildCommitWorkflowId } from "./commit-workflow-id.js";

export class CommitTaskResultProvenanceError extends Error {
  readonly kind = "commit_identity_mismatch" as const;

  constructor(message: string) {
    super(message);
    this.name = "CommitTaskResultProvenanceError";
  }
}

export interface CommitTaskResultProvenanceExpected {
  /** Actual supervised RunTaskWorkflow workflowId. */
  readonly sourceWorkflowId: string;
  /** Actual supervised RunTaskWorkflow firstExecutionRunId. */
  readonly sourceFirstExecutionRunId: string;
  /** Actual CommitTask child workflowId observed by the supervisor. */
  readonly actualCommitWorkflowId: string;
  readonly selectedTaskKey: string;
  readonly requestCorrelationId: string;
  readonly expectedExecutionScopeKey: ExecutionScopeKey;
}

function fail(message: string): never {
  throw new CommitTaskResultProvenanceError(message);
}

/**
 * Prove CommitTaskResult belongs to the supervised RunTask/CommitTask pair.
 * Optional CommitFailedResult fields are checked only when present.
 */
export function assertCommitTaskResultProvenance(
  result: CommitTaskResult,
  expected: CommitTaskResultProvenanceExpected,
): void {
  if (result === null || typeof result !== "object") {
    fail("CommitTaskResult must be an object");
  }

  if (result.sourceWorkflowId !== expected.sourceWorkflowId) {
    fail(
      "CommitTaskResult.sourceWorkflowId must equal supervised RunTask workflowId",
    );
  }

  if (result.sourceFirstExecutionRunId !== expected.sourceFirstExecutionRunId) {
    fail(
      "CommitTaskResult.sourceFirstExecutionRunId must equal supervised RunTask firstExecutionRunId",
    );
  }

  const expectedCommitWorkflowId = buildCommitWorkflowId(
    expected.sourceFirstExecutionRunId,
  );
  if (expected.actualCommitWorkflowId !== expectedCommitWorkflowId) {
    fail(
      "actual CommitTask child workflowId must equal buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId)",
    );
  }

  if (result.outcome === "failed") {
    if (
      result.taskKey !== undefined &&
      result.taskKey !== expected.selectedTaskKey
    ) {
      fail("CommitFailedResult.taskKey must equal selected taskKey when present");
    }
    if (
      result.requestCorrelationId !== undefined &&
      result.requestCorrelationId !== expected.requestCorrelationId
    ) {
      fail(
        "CommitFailedResult.requestCorrelationId must equal current task correlation when present",
      );
    }
    if (
      result.executionScopeKey !== undefined &&
      result.executionScopeKey !== expected.expectedExecutionScopeKey
    ) {
      fail(
        "CommitFailedResult.executionScopeKey must equal expected RunTask ExecutionScopeKey when present",
      );
    }
    return;
  }

  if (result.outcome !== "committed") {
    fail("CommitTaskResult outcome must be committed or failed");
  }

  if (result.taskKey !== expected.selectedTaskKey) {
    fail("CommittedResult.taskKey must equal selected taskKey");
  }
  if (result.requestCorrelationId !== expected.requestCorrelationId) {
    fail(
      "CommittedResult.requestCorrelationId must equal current task correlation",
    );
  }
  if (result.executionScopeKey !== expected.expectedExecutionScopeKey) {
    fail(
      "CommittedResult.executionScopeKey must equal expected RunTask ExecutionScopeKey",
    );
  }
}
