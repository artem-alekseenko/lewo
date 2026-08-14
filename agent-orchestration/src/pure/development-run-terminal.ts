/**
 * Pure builders for typed DevelopmentRunWorkflow terminal results (TA016/TA017).
 */

import type {
  DevelopmentRunAuthorityIdentity,
  DevelopmentRunBlockedResult,
  DevelopmentRunCampaignCompletedResult,
  DevelopmentRunCancelledAfterCommitResult,
  DevelopmentRunCancelledResult,
  DevelopmentRunCommitFailedResult,
  DevelopmentRunResult,
  DevelopmentRunSupervisorFailedResult,
  DevelopmentRunSupervisorFailureKind,
  DevelopmentRunTaskFailedResult,
  ReadyForExplicitCommitResult,
  TrustedDevelopmentCompletionBaselineV1,
  TrustedTaskCompletion,
} from "../contracts/development-run.js";
import { DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION } from "../contracts/development-run.js";
import type { CommitFailedResult } from "../contracts/commit.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type {
  BlockedResult,
  CancelledResult,
  FailedResult,
  ReadyForCommitResult,
} from "../contracts/results.js";
import {
  assertCampaignPayloadByteLength,
  DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES,
  DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES,
} from "./development-run-payload-capacity.js";

export function buildReadyForExplicitCommitResult(input: {
  identity: DevelopmentRunAuthorityIdentity;
  readyForCommit: ReadyForCommitResult;
}): ReadyForExplicitCommitResult {
  return {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "ready_for_explicit_commit",
    ...input.identity,
    readyForCommit: input.readyForCommit,
  };
}

/**
 * TA019: `completionBaseline` is provenance only. It is emitted when the
 * campaign was adopted and never converted into TrustedTaskCompletion entries.
 */
export function buildDevelopmentRunCampaignCompletedResult(input: {
  planDigest: TaskPlanDigest;
  sourceRepositoryKey: string;
  planSourceRevision: TreeRevision;
  sourcePlanLocator: string;
  executionBaseRevision: TreeRevision;
  completed: readonly TrustedTaskCompletion[];
  completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
}): DevelopmentRunCampaignCompletedResult {
  const result: DevelopmentRunCampaignCompletedResult = {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "completed",
    planDigest: input.planDigest,
    sourceRepositoryKey: input.sourceRepositoryKey,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
    executionBaseRevision: input.executionBaseRevision,
    completed: input.completed,
    ...(input.completionBaseline === undefined
      ? {}
      : { completionBaseline: input.completionBaseline }),
  };
  assertCampaignPayloadByteLength(
    JSON.stringify(result),
    DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES,
    "campaign completed result",
  );
  return result;
}

export function buildDevelopmentRunBlockedResult(input: {
  identity: DevelopmentRunAuthorityIdentity;
  runTaskResult: BlockedResult;
}): DevelopmentRunBlockedResult {
  return {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "blocked",
    ...input.identity,
    runTaskResult: input.runTaskResult,
  };
}

export function buildDevelopmentRunCancelledResult(input: {
  identity: DevelopmentRunAuthorityIdentity;
  runTaskResult: CancelledResult;
}): DevelopmentRunCancelledResult {
  return {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "cancelled",
    ...input.identity,
    runTaskResult: input.runTaskResult,
  };
}

export function buildDevelopmentRunCancelledAfterCommitResult(input: {
  planDigest: TaskPlanDigest;
  sourceRepositoryKey: string;
  planSourceRevision: TreeRevision;
  sourcePlanLocator: string;
  executionBaseRevision: TreeRevision;
  completed: readonly TrustedTaskCompletion[];
  completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
}): DevelopmentRunCancelledAfterCommitResult {
  const result: DevelopmentRunCancelledAfterCommitResult = {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "cancelled",
    kind: "after_commit",
    planDigest: input.planDigest,
    sourceRepositoryKey: input.sourceRepositoryKey,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
    executionBaseRevision: input.executionBaseRevision,
    completed: input.completed,
    ...(input.completionBaseline === undefined
      ? {}
      : { completionBaseline: input.completionBaseline }),
  };
  assertCampaignPayloadByteLength(
    JSON.stringify(result),
    DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES,
    "cancelled-after-commit result",
  );
  return result;
}

export function buildDevelopmentRunTaskFailedResult(input: {
  identity: DevelopmentRunAuthorityIdentity;
  runTaskResult: FailedResult;
}): DevelopmentRunTaskFailedResult {
  return {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "failed",
    kind: "run_task",
    ...input.identity,
    runTaskResult: input.runTaskResult,
  };
}

export function buildDevelopmentRunCommitFailedResult(input: {
  identity: DevelopmentRunAuthorityIdentity;
  commitWorkflowId: string;
  commitResult: CommitFailedResult;
}): DevelopmentRunCommitFailedResult {
  return {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "failed",
    kind: "commit",
    ...input.identity,
    commitWorkflowId: input.commitWorkflowId,
    commitResult: input.commitResult,
  };
}

export function buildDevelopmentRunSupervisorFailedResult(input: {
  planDigest: TaskPlanDigest;
  sourceRepositoryKey: string;
  planSourceRevision: TreeRevision;
  sourcePlanLocator: string;
  executionBaseRevision: TreeRevision;
  supervisorFailureKind: DevelopmentRunSupervisorFailureKind;
  taskKey?: string;
  definitionDigest?: TaskDefinitionDigest;
  sourceRunTaskWorkflowId?: string;
  sourceRunTaskFirstExecutionRunId?: string;
  commitWorkflowId?: string;
}): DevelopmentRunSupervisorFailedResult {
  const result: DevelopmentRunSupervisorFailedResult = {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "failed",
    kind: "supervisor",
    planDigest: input.planDigest,
    sourceRepositoryKey: input.sourceRepositoryKey,
    planSourceRevision: input.planSourceRevision,
    sourcePlanLocator: input.sourcePlanLocator,
    executionBaseRevision: input.executionBaseRevision,
    workflowFailureCode: "orchestration_invariant_failed",
    supervisorFailureKind: input.supervisorFailureKind,
  };
  if (input.taskKey !== undefined) {
    (result as { taskKey?: string }).taskKey = input.taskKey;
  }
  if (input.definitionDigest !== undefined) {
    (result as { definitionDigest?: TaskDefinitionDigest }).definitionDigest =
      input.definitionDigest;
  }
  if (input.sourceRunTaskWorkflowId !== undefined) {
    (result as { sourceRunTaskWorkflowId?: string }).sourceRunTaskWorkflowId =
      input.sourceRunTaskWorkflowId;
  }
  if (input.sourceRunTaskFirstExecutionRunId !== undefined) {
    (
      result as { sourceRunTaskFirstExecutionRunId?: string }
    ).sourceRunTaskFirstExecutionRunId = input.sourceRunTaskFirstExecutionRunId;
  }
  if (input.commitWorkflowId !== undefined) {
    (result as { commitWorkflowId?: string }).commitWorkflowId =
      input.commitWorkflowId;
  }
  return result;
}

export type { DevelopmentRunResult };
