import { activityInfo } from "@temporalio/activity";
import type { ReadyForCommitResult } from "../contracts/results.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { buildCommitWorkflowId } from "../pure/commit-workflow-id.js";
import { buildWorkflowId } from "../pure/workflow-id.js";
import {
  buildDevelopmentRunTaskWorkflowId,
  isDevelopmentRunTaskWorkflowId,
  parseDevelopmentRunTaskWorkflowId,
} from "../pure/development-run-task-workflow-id.js";
import { failCommit } from "./errors.js";

export interface TrustedCommitActivityScope {
  namespace: string;
  commitWorkflowId: string;
  sourceExecutionScopeKey: ExecutionScopeKey;
}

/**
 * Commit Activity context authority.
 *
 * Commit runs under a distinct Workflow ID from the source RunTaskWorkflow, so
 * this MUST NOT reuse requireTrustedActivityScope (wrong scope identity).
 *
 * Trusted Temporal Activity context supplies namespace + commit workflowId.
 * Source ExecutionScopeKey is re-derived from namespace + sourceWorkflowId +
 * ReadyForCommit.requestCorrelationId and compared to the Ready payload.
 */
export function requireTrustedCommitActivityScope(input: {
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  readyForCommit: ReadyForCommitResult;
  configuredRepositoryKey: string;
}): TrustedCommitActivityScope {
  let info: ReturnType<typeof activityInfo>;
  try {
    info = activityInfo();
  } catch {
    failCommit(
      "orchestration_invariant_failed",
      "Commit Activity requires Temporal Activity context",
    );
  }

  const commitWorkflowId = info.workflowExecution?.workflowId;
  if (
    commitWorkflowId === undefined ||
    commitWorkflowId.length === 0 ||
    info.namespace.length === 0
  ) {
    failCommit(
      "orchestration_invariant_failed",
      "Commit Activity requires scheduling Workflow identity",
    );
  }

  return verifyTrustedCommitActivityScope({
    namespace: info.namespace,
    commitWorkflowId,
    sourceWorkflowId: input.sourceWorkflowId,
    sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
    readyForCommit: input.readyForCommit,
    configuredRepositoryKey: input.configuredRepositoryKey,
  });
}

/**
 * Test helper: same verification as production with injected namespace /
 * commitWorkflowId (no Temporal Activity import required by callers).
 */
export function verifyTrustedCommitActivityScope(input: {
  namespace: string;
  commitWorkflowId: string;
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  readyForCommit: ReadyForCommitResult;
  configuredRepositoryKey: string;
}): TrustedCommitActivityScope {
  let expectedCommitWorkflowId: string;
  try {
    expectedCommitWorkflowId = buildCommitWorkflowId(
      input.sourceFirstExecutionRunId,
    );
  } catch {
    failCommit(
      "orchestration_invariant_failed",
      "sourceFirstExecutionRunId is not a valid Temporal run UUID",
    );
  }
  if (input.commitWorkflowId !== expectedCommitWorkflowId) {
    failCommit(
      "orchestration_invariant_failed",
      "commit workflowId mismatch versus sourceFirstExecutionRunId",
    );
  }

  const ready = input.readyForCommit;
  const sourceExecutionScopeKey = deriveExecutionScopeKey({
    namespace: input.namespace,
    workflowId: input.sourceWorkflowId,
    requestCorrelationId: ready.requestCorrelationId,
  });
  const claimed = decodeExecutionScopeKey(ready.executionScopeKey);
  if (sourceExecutionScopeKey !== claimed) {
    failCommit(
      "orchestration_invariant_failed",
      "source executionScopeKey mismatch versus derived commit Activity context",
    );
  }

  let expectedSourceWorkflowId: string;
  try {
    expectedSourceWorkflowId = buildWorkflowId(
      input.configuredRepositoryKey,
      ready.taskKey,
    );
  } catch {
    failCommit(
      "orchestration_invariant_failed",
      "configured repositoryKey/taskKey cannot form source workflowId",
    );
  }
  if (input.sourceWorkflowId === expectedSourceWorkflowId) {
    return {
      namespace: input.namespace,
      commitWorkflowId: input.commitWorkflowId,
      sourceExecutionScopeKey,
    };
  }

  // TA020: DevelopmentRun campaign child IDs are legal when they bind the
  // configured repository + Ready taskKey (planDigest is embedded in the ID).
  if (isDevelopmentRunTaskWorkflowId(input.sourceWorkflowId)) {
    let parsed;
    try {
      parsed = parseDevelopmentRunTaskWorkflowId(input.sourceWorkflowId);
    } catch {
      failCommit(
        "orchestration_invariant_failed",
        "sourceWorkflowId campaign form malformed",
      );
    }
    if (
      parsed.repositoryKey !== input.configuredRepositoryKey ||
      parsed.taskKey !== ready.taskKey
    ) {
      failCommit(
        "orchestration_invariant_failed",
        "sourceWorkflowId campaign binding mismatch versus configured repositoryKey and Ready taskKey",
      );
    }
    const expectedCampaign = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: input.configuredRepositoryKey,
      planDigest: parsed.planDigest,
      taskKey: ready.taskKey,
    });
    if (input.sourceWorkflowId !== expectedCampaign) {
      failCommit(
        "orchestration_invariant_failed",
        "sourceWorkflowId campaign form mismatch",
      );
    }
    return {
      namespace: input.namespace,
      commitWorkflowId: input.commitWorkflowId,
      sourceExecutionScopeKey,
    };
  }

  failCommit(
    "orchestration_invariant_failed",
    "sourceWorkflowId mismatch versus configured repositoryKey and Ready taskKey",
  );
}
