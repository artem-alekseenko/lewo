/**
 * Canonical TrustedTaskCompletion causal proof (TA017).
 *
 * A completion may be constructed ONLY after a successful decoded CommittedResult
 * from the supervisor-owned CommitTaskWorkflow. commitRunId / completedAtUtc /
 * Markdown / agent claims are non-authority and rejected if present.
 */

import type { CommittedResult } from "../contracts/commit.js";
import type { TrustedTaskCompletion } from "../contracts/development-run.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../contracts/digests.js";
import type { ExecutionScopeKey, TreeRevision } from "../contracts/identifiers.js";
import type { ReadyForCommitResult } from "../contracts/results.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import { buildCommitWorkflowId } from "./commit-workflow-id.js";

export class TrustedTaskCompletionError extends Error {
  readonly kind = "trusted_task_completion_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "TrustedTaskCompletionError";
  }
}

function fail(message: string): never {
  throw new TrustedTaskCompletionError(message);
}

export interface TrustedTaskCompletionProof {
  readonly plan: TrustedPlanSnapshot;
  readonly selectedTaskKey: string;
  readonly selectedDefinitionDigest: TaskDefinitionDigest;
  readonly readyForCommit: ReadyForCommitResult;
  readonly commitResult: CommittedResult;
  readonly sourceRunTaskWorkflowId: string;
  readonly sourceRunTaskFirstExecutionRunId: string;
  readonly requestCorrelationId: string;
  readonly executionBaseRevision: TreeRevision;
  readonly expectedExecutionScopeKey: ExecutionScopeKey;
}

const BANNED_COMPLETION_AUTHORITY_FIELDS = [
  "commitRunId",
  "completedAtUtc",
  "runId",
  "currentRunId",
  "markdownCheckbox",
  "executorSuccess",
  "reviewerAccepted",
] as const;

/**
 * Prove causal commit→completion binding and build canonical TrustedTaskCompletion.
 */
export function buildTrustedTaskCompletion(
  proof: TrustedTaskCompletionProof,
): TrustedTaskCompletion {
  if (proof === null || typeof proof !== "object") {
    fail("proof must be an object");
  }

  const {
    plan,
    selectedTaskKey,
    selectedDefinitionDigest,
    readyForCommit,
    commitResult,
    sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId,
    requestCorrelationId,
    executionBaseRevision,
    expectedExecutionScopeKey,
  } = proof;

  if (commitResult.outcome !== "committed") {
    fail("commit result outcome must be committed");
  }

  // Reject smuggled non-authority fields if a wider object was passed.
  const rawCommit = commitResult as unknown as Record<string, unknown>;
  for (const banned of BANNED_COMPLETION_AUTHORITY_FIELDS) {
    if (banned in rawCommit) {
      fail(`commit result must not carry non-authority field ${banned}`);
    }
  }

  if (plan.planDigest.length === 0) {
    fail("plan.planDigest must be non-empty");
  }

  if (selectedTaskKey !== readyForCommit.taskKey) {
    fail("selected taskKey must equal ReadyForCommit.taskKey");
  }

  if (commitResult.taskKey !== selectedTaskKey) {
    fail("commit result taskKey must equal selected taskKey");
  }

  if (commitResult.sourceWorkflowId !== sourceRunTaskWorkflowId) {
    fail("commit result sourceWorkflowId must equal RunTask workflowId");
  }

  if (commitResult.sourceFirstExecutionRunId !== sourceRunTaskFirstExecutionRunId) {
    fail(
      "commit result sourceFirstExecutionRunId must equal RunTask firstExecutionRunId",
    );
  }

  if (commitResult.requestCorrelationId !== requestCorrelationId) {
    fail("commit result requestCorrelationId must equal current task correlation id");
  }

  if (commitResult.executionScopeKey !== expectedExecutionScopeKey) {
    fail("commit result executionScopeKey must equal expected RunTask scope");
  }

  if (commitResult.acceptedRevision !== readyForCommit.acceptedRevision) {
    fail("commit result acceptedRevision must equal ReadyForCommit.acceptedRevision");
  }

  if (commitResult.baseRevision !== executionBaseRevision) {
    fail("commit result baseRevision must equal current executionBaseRevision");
  }

  const expectedCommitWorkflowId = buildCommitWorkflowId(
    sourceRunTaskFirstExecutionRunId,
  );

  // definitionDigest is not on CommittedResult — bind via selected + Ready path.
  if (selectedDefinitionDigest.length === 0) {
    fail("selectedDefinitionDigest must be non-empty");
  }

  const planTask = plan.tasks.find((t) => t.taskKey === selectedTaskKey);
  if (planTask === undefined) {
    fail("selected taskKey is not in TrustedPlanSnapshot");
  }
  if (planTask.definitionDigest !== selectedDefinitionDigest) {
    fail("selectedDefinitionDigest must match plan manifest");
  }

  const completion: TrustedTaskCompletion = {
    planDigest: plan.planDigest as TaskPlanDigest,
    taskKey: selectedTaskKey,
    definitionDigest: selectedDefinitionDigest,
    acceptedRevision: commitResult.acceptedRevision,
    committedRevision: commitResult.commitRevision,
    sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId,
    commitWorkflowId: expectedCommitWorkflowId,
  };

  assertTrustedTaskCompletionShape(completion);
  assertTrustedTaskCompletionMatchesPlan(completion, plan);

  // Extra equality: completion.planDigest == bound plan
  if (completion.planDigest !== plan.planDigest) {
    fail("completion.planDigest must equal bound plan.planDigest");
  }

  return completion;
}

/**
 * Structural + banned-field assertion for a TrustedTaskCompletion record.
 */
export function assertTrustedTaskCompletionShape(
  value: unknown,
  label = "TrustedTaskCompletion",
): asserts value is TrustedTaskCompletion {
  if (value === null || typeof value !== "object") {
    fail(`${label} must be an object`);
  }
  const obj = value as Record<string, unknown>;
  const required = [
    "planDigest",
    "taskKey",
    "definitionDigest",
    "acceptedRevision",
    "committedRevision",
    "sourceRunTaskWorkflowId",
    "sourceRunTaskFirstExecutionRunId",
    "commitWorkflowId",
  ] as const;
  for (const key of Object.keys(obj)) {
    if (!(required as readonly string[]).includes(key)) {
      fail(`${label}: unknown or non-authority field ${key}`);
    }
  }
  for (const key of required) {
    if (!(key in obj)) {
      fail(`${label}: missing field ${key}`);
    }
    if (typeof obj[key] !== "string" || (obj[key] as string).length === 0) {
      fail(`${label}.${key}: must be non-empty string`);
    }
  }
  for (const banned of BANNED_COMPLETION_AUTHORITY_FIELDS) {
    if (banned in obj) {
      fail(`${label}: forbidden non-authority field ${banned}`);
    }
  }
}

export function assertTrustedTaskCompletionMatchesPlan(
  completion: TrustedTaskCompletion,
  plan: TrustedPlanSnapshot,
): void {
  if (completion.planDigest !== plan.planDigest) {
    fail("completion.planDigest must equal plan.planDigest");
  }
  const task = plan.tasks.find((t) => t.taskKey === completion.taskKey);
  if (task === undefined) {
    fail("completion.taskKey is not in TrustedPlanSnapshot");
  }
  if (task.definitionDigest !== completion.definitionDigest) {
    fail("completion.definitionDigest must match plan manifest");
  }
  const expectedCommitId = buildCommitWorkflowId(
    completion.sourceRunTaskFirstExecutionRunId,
  );
  if (completion.commitWorkflowId !== expectedCommitId) {
    fail("completion.commitWorkflowId must derive from sourceFirstExecutionRunId");
  }
}

/**
 * Canonical equality for TrustedTaskCompletion — excludes time/runId non-authority.
 */
export function trustedTaskCompletionsEqual(
  a: TrustedTaskCompletion,
  b: TrustedTaskCompletion,
): boolean {
  return (
    a.planDigest === b.planDigest &&
    a.taskKey === b.taskKey &&
    a.definitionDigest === b.definitionDigest &&
    a.acceptedRevision === b.acceptedRevision &&
    a.committedRevision === b.committedRevision &&
    a.sourceRunTaskWorkflowId === b.sourceRunTaskWorkflowId &&
    a.sourceRunTaskFirstExecutionRunId === b.sourceRunTaskFirstExecutionRunId &&
    a.commitWorkflowId === b.commitWorkflowId
  );
}

export function projectCompletionForEligibility(
  completion: TrustedTaskCompletion,
): { taskKey: string; definitionDigest: TaskDefinitionDigest } {
  return {
    taskKey: completion.taskKey,
    definitionDigest: completion.definitionDigest,
  };
}
