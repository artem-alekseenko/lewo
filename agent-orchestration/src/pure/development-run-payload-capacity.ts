/**
 * DevelopmentRun campaign payload capacity (TA017).
 *
 * Invariant: every TrustedPlanSnapshot accepted under TA015 plan bounds must
 * be representable as Continue-As-New checkpoints and final campaign results
 * that carry the full TrustedTaskCompletion set — proven BEFORE the first
 * RunTask / CommitTask / Git side effect.
 *
 * Bounds are derived from existing closed limits (not arbitrary lifts):
 * - PLAN_MAX_COMPACT_MANIFEST_BYTES / PLAN_MAX_TASK_COUNT / KEY_MAX_LENGTH
 * - SHA-256 digest encoding, TreeRevision (40|64 hex), Temporal run UUID
 * - canonical RunTask / CommitTask workflowId forms
 * - exact TrustedTaskCompletion key set
 */

import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
  type DevelopmentRunCampaignCompletedResult,
  type DevelopmentRunCancelledAfterCommitResult,
  type DevelopmentRunCheckpoint,
  type TrustedTaskCompletion,
} from "../contracts/development-run.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
} from "../contracts/enums.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import {
  PLAN_MAX_COMPACT_MANIFEST_BYTES,
  PLAN_MAX_LOCATOR_BYTES,
  PLAN_MAX_TASK_COUNT,
} from "../plan/bounds.js";
import type { TrustedPlanSnapshot, TrustedPlanTask } from "../plan/types.js";
import { COMMIT_WORKFLOW_ID_PREFIX } from "./commit-workflow-id.js";
import { KEY_MAX_LENGTH } from "./keys.js";
import { WORKFLOW_ID_PREFIX } from "./workflow-id.js";

/** Worst-case TreeRevision encoding (full SHA-256 hex). */
export const CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS = 64;

/** Temporal firstExecutionRunId / run UUID wire length (lowercase with dashes). */
export const CAMPAIGN_PAYLOAD_TEMPORAL_RUN_ID_CHARS = 36;

/** Fixed `sha256:` + 64 lowercase hex digest wire length. */
export const CAMPAIGN_PAYLOAD_DIGEST_CHARS = 71;

/**
 * Worst-case JSON UTF-8 bytes for one TrustedTaskCompletion under closed
 * key / digest / revision / workflowId grammars.
 *
 * Measured from the explicit max-field fixture below (Temporal Workflow-safe).
 */
export const MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES = measureMaxCompletionBytes();

/**
 * Envelope slack for checkpoint metadata outside the plan body + completions
 * (schemaVersion, policies, status, executionBaseRevision, JSON punctuation)
 * plus embedding `planDigest` on the snapshot beyond the compact-manifest body.
 */
const CHECKPOINT_ENVELOPE_SLACK_BYTES = 4096;

/**
 * Envelope slack for campaign terminal results that carry `completed[]`
 * without re-embedding the full plan snapshot.
 */
const RESULT_ENVELOPE_SLACK_BYTES = 4096;

/**
 * Derived Continue-As-New checkpoint ceiling:
 *   max compact plan body
 * + envelope / planDigest embed slack
 * + PLAN_MAX_TASK_COUNT × max completion
 * + commas between completions
 */
export const DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES =
  PLAN_MAX_COMPACT_MANIFEST_BYTES +
  CHECKPOINT_ENVELOPE_SLACK_BYTES +
  PLAN_MAX_TASK_COUNT * MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES +
  Math.max(0, PLAN_MAX_TASK_COUNT - 1);

/**
 * Derived final `outcome=completed` ceiling (identity fields + completed[]).
 */
export const DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES =
  RESULT_ENVELOPE_SLACK_BYTES +
  PLAN_MAX_LOCATOR_BYTES +
  KEY_MAX_LENGTH +
  CAMPAIGN_PAYLOAD_DIGEST_CHARS +
  2 * CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS +
  PLAN_MAX_TASK_COUNT * MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES +
  Math.max(0, PLAN_MAX_TASK_COUNT - 1);

/**
 * Derived cancelled-after-commit ceiling (same completed[] carriage as final).
 */
export const DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES =
  DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES + 64;

export class DevelopmentRunPayloadCapacityError extends Error {
  readonly kind = "campaign_payload_capacity_exceeded" as const;

  constructor(message: string) {
    super(message);
    this.name = "DevelopmentRunPayloadCapacityError";
  }
}

export interface DevelopmentRunPayloadCapacityBounds {
  readonly checkpointMaxBytes: number;
  readonly completedResultMaxBytes: number;
  readonly cancelledAfterCommitMaxBytes: number;
}

export const DEVELOPMENT_RUN_PAYLOAD_CAPACITY_BOUNDS: DevelopmentRunPayloadCapacityBounds =
  {
    checkpointMaxBytes: DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
    completedResultMaxBytes: DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES,
    cancelledAfterCommitMaxBytes:
      DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES,
  };

function utf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).byteLength;
}

function measureMaxCompletionBytes(): number {
  const digest = `sha256:${"a".repeat(64)}`;
  const rev = "b".repeat(CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS);
  const runId = "01234567-89ab-4def-8901-23456789abcd";
  const repo = "r".repeat(KEY_MAX_LENGTH);
  const task = "t".repeat(KEY_MAX_LENGTH);
  const completion: TrustedTaskCompletion = {
    planDigest: digest as TrustedTaskCompletion["planDigest"],
    taskKey: task,
    definitionDigest: digest as TrustedTaskCompletion["definitionDigest"],
    acceptedRevision: rev as TreeRevision,
    committedRevision: rev as TreeRevision,
    sourceRunTaskWorkflowId: `${WORKFLOW_ID_PREFIX}${repo}:${task}`,
    sourceRunTaskFirstExecutionRunId: runId,
    commitWorkflowId: `${COMMIT_WORKFLOW_ID_PREFIX}${runId}`,
  };
  return utf8ByteLength(JSON.stringify(completion));
}

/**
 * Fail-closed UTF-8 JSON size gate used by checkpoint / result builders.
 */
export function assertCampaignPayloadByteLength(
  serializedJson: string,
  maxBytes: number,
  label: string,
): void {
  const bytes = utf8ByteLength(serializedJson);
  if (bytes > maxBytes) {
    throw new DevelopmentRunPayloadCapacityError(
      `${label} serialized size ${bytes} exceeds bound ${maxBytes}`,
    );
  }
}

function worstCaseCompletionForTask(
  plan: TrustedPlanSnapshot,
  task: TrustedPlanTask,
  runSeed: number,
): TrustedTaskCompletion {
  const runId = formatWorstCaseRunId(runSeed);
  return {
    planDigest: plan.planDigest,
    taskKey: task.taskKey,
    definitionDigest: task.definitionDigest,
    acceptedRevision: "c".repeat(
      CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS,
    ) as TreeRevision,
    committedRevision: "d".repeat(
      CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS,
    ) as TreeRevision,
    sourceRunTaskWorkflowId: `${WORKFLOW_ID_PREFIX}${plan.sourceRepositoryKey}:${task.taskKey}`,
    sourceRunTaskFirstExecutionRunId: runId,
    commitWorkflowId: `${COMMIT_WORKFLOW_ID_PREFIX}${runId}`,
  };
}

function formatWorstCaseRunId(seed: number): string {
  // Lowercase Temporal run UUID shape (36 chars); version nibble may be any hex.
  const hex = seed.toString(16).padStart(12, "0").slice(-12);
  return `ffffffff-ffff-ffff-ffff-${hex}`;
}

function worstCaseCompletions(
  plan: TrustedPlanSnapshot,
): TrustedTaskCompletion[] {
  return plan.tasks.map((task, index) =>
    worstCaseCompletionForTask(plan, task, index + 1),
  );
}

function measureCheckpointBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
): number {
  const checkpoint: DevelopmentRunCheckpoint = {
    schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
    plan,
    completed,
    executionBaseRevision: (completed.length > 0
      ? completed[completed.length - 1]!.committedRevision
      : ("e".repeat(CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS) as TreeRevision)),
    orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    status: "running",
  };
  return utf8ByteLength(JSON.stringify(checkpoint));
}

function measureCompletedResultBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
): number {
  const result: DevelopmentRunCampaignCompletedResult = {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "completed",
    planDigest: plan.planDigest,
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    executionBaseRevision:
      completed.length > 0
        ? completed[completed.length - 1]!.committedRevision
        : plan.planSourceRevision,
    completed,
  };
  return utf8ByteLength(JSON.stringify(result));
}

function measureCancelledAfterCommitBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
): number {
  const result: DevelopmentRunCancelledAfterCommitResult = {
    schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
    outcome: "cancelled",
    kind: "after_commit",
    planDigest: plan.planDigest,
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    executionBaseRevision:
      completed.length > 0
        ? completed[completed.length - 1]!.committedRevision
        : plan.planSourceRevision,
    completed,
  };
  return utf8ByteLength(JSON.stringify(result));
}

/**
 * Prove that worst-case campaign payloads for this exact plan fit the explicit
 * Continue-As-New / terminal-result bounds. Call on INITIAL DevelopmentRun
 * start only — before prove / RunTask / CommitTask / Git mutation.
 */
export function proveDevelopmentRunCampaignPayloadCapacity(
  plan: TrustedPlanSnapshot,
  bounds: DevelopmentRunPayloadCapacityBounds = DEVELOPMENT_RUN_PAYLOAD_CAPACITY_BOUNDS,
): void {
  if (!Array.isArray(plan.tasks)) {
    throw new DevelopmentRunPayloadCapacityError(
      "campaign payload capacity proof requires plan.tasks",
    );
  }
  if (plan.tasks.length > PLAN_MAX_TASK_COUNT) {
    throw new DevelopmentRunPayloadCapacityError(
      `plan task count ${plan.tasks.length} exceeds PLAN_MAX_TASK_COUNT ${PLAN_MAX_TASK_COUNT}`,
    );
  }

  const completions = worstCaseCompletions(plan);

  // Largest CAN payload: all-but-final completion when more than one task remains
  // after the commit that triggers Continue-As-New (completed.length === n-1).
  if (completions.length >= 2) {
    const canCompletions = completions.slice(0, completions.length - 1);
    const checkpointBytes = measureCheckpointBytes(plan, canCompletions);
    if (checkpointBytes > bounds.checkpointMaxBytes) {
      throw new DevelopmentRunPayloadCapacityError(
        `worst-case Continue-As-New checkpoint ${checkpointBytes} exceeds bound ${bounds.checkpointMaxBytes}`,
      );
    }
  }

  // Single-task campaigns never Continue-As-New with completions, but still
  // measure a one-completion checkpoint shape as defense in depth when n === 1
  // is not applicable — skip. Final/cancel results always include all completions.

  const completedBytes = measureCompletedResultBytes(plan, completions);
  if (completedBytes > bounds.completedResultMaxBytes) {
    throw new DevelopmentRunPayloadCapacityError(
      `worst-case campaign completed result ${completedBytes} exceeds bound ${bounds.completedResultMaxBytes}`,
    );
  }

  const cancelledBytes = measureCancelledAfterCommitBytes(plan, completions);
  if (cancelledBytes > bounds.cancelledAfterCommitMaxBytes) {
    throw new DevelopmentRunPayloadCapacityError(
      `worst-case cancelled-after-commit result ${cancelledBytes} exceeds bound ${bounds.cancelledAfterCommitMaxBytes}`,
    );
  }
}

/**
 * Global upper-bound fixture sizes used by unit proofs (max keys / max count).
 * Not a Git-backed plan — capacity arithmetic only.
 */
export function measureGlobalWorstCaseCampaignPayloadBytes(): {
  readonly maxCompletionBytes: number;
  readonly checkpointWithMaxCompletionsBytes: number;
  readonly completedResultWithMaxCompletionsBytes: number;
  readonly cancelledAfterCommitWithMaxCompletionsBytes: number;
} {
  const digest = `sha256:${"a".repeat(64)}`;
  const rev = "b".repeat(CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS);
  const repo = "r".repeat(KEY_MAX_LENGTH);
  const tasks: TrustedPlanTask[] = [];
  for (let i = 0; i < PLAN_MAX_TASK_COUNT; i += 1) {
    const taskKey = `t${String(i).padStart(KEY_MAX_LENGTH - 1, "0")}`.slice(
      0,
      KEY_MAX_LENGTH,
    );
    tasks.push({
      taskKey,
      definitionDigest: digest as TrustedPlanTask["definitionDigest"],
      dependsOn: [],
      ordinal: i,
    });
  }
  // Pad locator to max so the snapshot approaches real plan-bound pressure.
  const locator = "p".repeat(PLAN_MAX_LOCATOR_BYTES);
  const plan: TrustedPlanSnapshot = {
    planDigest: digest as TrustedPlanSnapshot["planDigest"],
    sourceRepositoryKey: repo,
    planSourceRevision: rev as TreeRevision,
    sourcePlanLocator: locator,
    tasks,
  };
  const completions = worstCaseCompletions(plan);
  return {
    maxCompletionBytes: MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES,
    checkpointWithMaxCompletionsBytes: measureCheckpointBytes(
      plan,
      completions.slice(0, Math.max(0, completions.length - 1)),
    ),
    completedResultWithMaxCompletionsBytes: measureCompletedResultBytes(
      plan,
      completions,
    ),
    cancelledAfterCommitWithMaxCompletionsBytes:
      measureCancelledAfterCommitBytes(plan, completions),
  };
}
