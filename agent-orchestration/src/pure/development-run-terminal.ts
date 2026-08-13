/**
 * Pure builders for typed DevelopmentRunWorkflow terminal results (TA016).
 */

import type {
  DevelopmentRunAuthorityIdentity,
  DevelopmentRunBlockedResult,
  DevelopmentRunCancelledResult,
  DevelopmentRunResult,
  DevelopmentRunSupervisorFailedResult,
  DevelopmentRunSupervisorFailureKind,
  DevelopmentRunTaskFailedResult,
  ReadyForExplicitCommitResult,
} from "../contracts/development-run.js";
import { DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION } from "../contracts/development-run.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type {
  BlockedResult,
  CancelledResult,
  FailedResult,
  ReadyForCommitResult,
} from "../contracts/results.js";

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
  return result;
}

export type { DevelopmentRunResult };
