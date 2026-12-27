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

import { CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION } from "../contracts/campaign-phase-window.js";
import { CAMPAIGN_TASK_BATCH_SCHEMA_VERSION } from "../contracts/campaign-task-batch.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
  type DevelopmentRunCampaignCompletedResult,
  type DevelopmentRunCancelledAfterCommitResult,
  type DevelopmentRunCheckpoint,
  type TrustedTaskCompletion,
} from "../contracts/development-run.js";
import type { CampaignResourceBudgetStateV1 } from "../contracts/campaign-resource-budget.js";
import {
  CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX,
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
  MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
  MAX_STOP_THRESHOLD_BASIS_POINTS,
  MAX_TOTAL_TOKENS_BOUND,
  brandCampaignResourceBudgetDigest,
} from "../contracts/campaign-resource-budget.js";
import { CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION } from "../contracts/resource-usage.js";
import { DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS } from "../contracts/development-runtime-identity.js";
import {
  brandDevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";
import {
  TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
  type BaselineTaskCompletion,
  type TrustedDevelopmentCompletionBaselineV1,
} from "../contracts/development-completion-baseline.js";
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
import { DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX } from "./development-run-task-workflow-id.js";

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
 * Worst-case JSON UTF-8 bytes for one BaselineTaskCompletion (TA019).
 * Baseline entries carry only taskKey / plan definitionDigest / Speckit id.
 */
export const MAX_BASELINE_TASK_COMPLETION_JSON_BYTES =
  measureMaxBaselineEntryBytes();

/**
 * Envelope slack for the compact trusted baseline outside its `tasks[]`
 * (schemaVersion, repository key, revision, locators, two digests, punctuation).
 */
const BASELINE_ENVELOPE_SLACK_BYTES = 2048;

/**
 * Derived TA019 baseline ceiling: every plan task may be baseline-completed.
 */
export const DEVELOPMENT_RUN_COMPLETION_BASELINE_MAX_BYTES =
  BASELINE_ENVELOPE_SLACK_BYTES +
  PLAN_MAX_LOCATOR_BYTES +
  KEY_MAX_LENGTH +
  2 * CAMPAIGN_PAYLOAD_DIGEST_CHARS +
  CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS +
  PLAN_MAX_TASK_COUNT * MAX_BASELINE_TASK_COMPLETION_JSON_BYTES +
  Math.max(0, PLAN_MAX_TASK_COUNT - 1);

/**
 * Envelope slack for checkpoint metadata outside the plan body + completions
 * (schemaVersion, policies, status, executionBaseRevision, JSON punctuation)
 * plus embedding `planDigest` on the snapshot beyond the compact-manifest body.
 */
const CHECKPOINT_ENVELOPE_SLACK_BYTES = 4096;

/**
 * `requiredRuntimeIdentity` (digest wire + JSON key).
 * Measured as fixed overhead on the Continue-As-New ceiling.
 */
export const DEVELOPMENT_RUN_CHECKPOINT_RUNTIME_IDENTITY_OVERHEAD_BYTES =
  // JSON fragment: ,"requiredRuntimeIdentity":"<digest>"
  2 + // ,"
  "requiredRuntimeIdentity".length +
  3 + // ":"
  DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS +
  1; // closing "

/** Fixed overhead of `resourceBudget` (null or frozen state + usage). */
export const DEVELOPMENT_RUN_CHECKPOINT_RESOURCE_BUDGET_OVERHEAD_BYTES = 2048;

/** Fixed overhead of `taskBatch` and `phaseWindow`. */
const DEVELOPMENT_RUN_CHECKPOINT_WINDOWS_OVERHEAD_BYTES = 512;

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
 * + compact baseline, runtime identity, budget state and windows
 */
export const DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES =
  PLAN_MAX_COMPACT_MANIFEST_BYTES +
  CHECKPOINT_ENVELOPE_SLACK_BYTES +
  PLAN_MAX_TASK_COUNT * MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES +
  Math.max(0, PLAN_MAX_TASK_COUNT - 1) +
  DEVELOPMENT_RUN_COMPLETION_BASELINE_MAX_BYTES +
  DEVELOPMENT_RUN_CHECKPOINT_RUNTIME_IDENTITY_OVERHEAD_BYTES +
  DEVELOPMENT_RUN_CHECKPOINT_RESOURCE_BUDGET_OVERHEAD_BYTES +
  DEVELOPMENT_RUN_CHECKPOINT_WINDOWS_OVERHEAD_BYTES;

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
  Math.max(0, PLAN_MAX_TASK_COUNT - 1) +
  // TA019 terminal results may carry baseline provenance.
  DEVELOPMENT_RUN_COMPLETION_BASELINE_MAX_BYTES;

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
    sourceRunTaskWorkflowId: `${DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX}${repo}:${"a".repeat(64)}:${task}`,
    sourceRunTaskFirstExecutionRunId: runId,
    commitWorkflowId: `${COMMIT_WORKFLOW_ID_PREFIX}${runId}`,
  };
  return utf8ByteLength(JSON.stringify(completion));
}

function measureMaxBaselineEntryBytes(): number {
  const digest = `sha256:${"a".repeat(64)}`;
  const task = "t".repeat(KEY_MAX_LENGTH);
  const entry: BaselineTaskCompletion = {
    taskKey: task,
    definitionDigest: digest as BaselineTaskCompletion["definitionDigest"],
    sourceTaskId: `T${"9".repeat(Math.max(3, KEY_MAX_LENGTH - 1))}`,
  };
  return utf8ByteLength(JSON.stringify(entry));
}

/**
 * Worst-case baseline for this exact plan: every task baseline-completed.
 * Used for capacity arithmetic only (not a bound authority claim).
 */
function worstCaseBaseline(
  plan: TrustedPlanSnapshot,
): TrustedDevelopmentCompletionBaselineV1 {
  return {
    schemaVersion: TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    planDigest: plan.planDigest,
    baselineSourceLocator: "b".repeat(PLAN_MAX_LOCATOR_BYTES),
    baselineDigest: plan.planDigest,
    tasks: plan.tasks.map((task) => ({
      taskKey: task.taskKey,
      definitionDigest: task.definitionDigest,
      sourceTaskId: `T${"9".repeat(Math.max(3, KEY_MAX_LENGTH - 1))}`,
    })),
  };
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
    sourceRunTaskWorkflowId: `${DEVELOPMENT_RUN_TASK_WORKFLOW_ID_PREFIX}${plan.sourceRepositoryKey}:${plan.planDigest.slice("sha256:".length)}:${task.taskKey}`,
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

function worstCaseResourceBudgetState(): CampaignResourceBudgetStateV1 {
  const policy = {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    maxProviderInvocationAttempts: MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
    maxTotalTokens: MAX_TOTAL_TOKENS_BOUND,
    stopThresholdBasisPoints: MAX_STOP_THRESHOLD_BASIS_POINTS,
  };
  return {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
    initialPolicy: policy,
    currentPolicy: policy,
    policyRevision: Number.MAX_SAFE_INTEGER,
    policyDigest: brandCampaignResourceBudgetDigest(
      `${CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX}${"a".repeat(64)}`,
    ),
    usage: {
      schemaVersion: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
      providerInvocationAttempts: MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
      tokenAccounting: "unavailable",
      totalTokens: null,
    },
    lastCountedChild: {
      workflowId: "w".repeat(256),
      firstExecutionRunId: "ffffffff-ffff-ffff-ffff-ffffffffffff",
    },
  };
}

function measureCheckpointBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
  completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null,
): number {
  const executionBaseRevision =
    completed.length > 0
      ? completed[completed.length - 1]!.committedRevision
      : ("e".repeat(CAMPAIGN_PAYLOAD_MAX_TREE_REVISION_CHARS) as TreeRevision);
  const checkpoint: DevelopmentRunCheckpoint = {
    schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
    plan,
    completed,
    completionBaseline,
    executionBaseRevision,
    orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    status: "running",
    requiredRuntimeIdentity: brandDevelopmentRuntimeIdentityDigest(
      `development-runtime-identity/1:sha256:${"a".repeat(64)}`,
    ),
    resourceBudget: worstCaseResourceBudgetState(),
    taskBatch: {
      schemaVersion: CAMPAIGN_TASK_BATCH_SCHEMA_VERSION,
      maxTasksPerRun: Number.MAX_SAFE_INTEGER,
      completedInRun: Number.MAX_SAFE_INTEGER,
    },
    phaseWindow: {
      schemaVersion: CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION,
      maxPhasesPerRun: Number.MAX_SAFE_INTEGER,
      completedPhasesInRun: Number.MAX_SAFE_INTEGER,
    },
  };
  return utf8ByteLength(JSON.stringify(checkpoint));
}

function measureCompletedResultBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
  completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null,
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
    completionBaseline,
  };
  return utf8ByteLength(JSON.stringify(result));
}

function measureCancelledAfterCommitBytes(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
  completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null,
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
    completionBaseline,
  };
  return utf8ByteLength(JSON.stringify(result));
}

function isCapacityBounds(
  value: unknown,
): value is DevelopmentRunPayloadCapacityBounds {
  return (
    value !== null &&
    typeof value === "object" &&
    typeof (value as { checkpointMaxBytes?: unknown }).checkpointMaxBytes ===
      "number"
  );
}

/**
 * Prove that worst-case campaign payloads for this exact plan fit the explicit
 * Continue-As-New / terminal-result bounds. Call on INITIAL DevelopmentRun
 * start only — before prove / RunTask / CommitTask / Git mutation.
 *
 * The second parameter accepts either the adopted baseline or injected bounds.
 */
export function proveDevelopmentRunCampaignPayloadCapacity(
  plan: TrustedPlanSnapshot,
  completionBaselineOrBounds?:
    | TrustedDevelopmentCompletionBaselineV1
    | null
    | DevelopmentRunPayloadCapacityBounds,
  boundsArg: DevelopmentRunPayloadCapacityBounds = DEVELOPMENT_RUN_PAYLOAD_CAPACITY_BOUNDS,
): void {
  const bounds = isCapacityBounds(completionBaselineOrBounds)
    ? completionBaselineOrBounds
    : boundsArg;
  const baselineForMeasure: TrustedDevelopmentCompletionBaselineV1 | null =
    isCapacityBounds(completionBaselineOrBounds)
      ? null
      : (completionBaselineOrBounds ?? null);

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
  if (
    baselineForMeasure !== null &&
    baselineForMeasure.tasks.length > plan.tasks.length
  ) {
    throw new DevelopmentRunPayloadCapacityError(
      "completion baseline carries more tasks than the bound plan",
    );
  }

  const completions = worstCaseCompletions(plan);

  // Measure the widest baseline this plan could carry so an adopt-started
  // campaign is proven representable before any side effect.
  const measureBaseline: TrustedDevelopmentCompletionBaselineV1 | null =
    baselineForMeasure === null ? null : worstCaseBaseline(plan);

  // Largest CAN payload: all-but-final completion when more than one task remains
  // after the commit that triggers Continue-As-New (completed.length === n-1).
  if (completions.length >= 2) {
    const canCompletions = completions.slice(0, completions.length - 1);
    const checkpointBytes = measureCheckpointBytes(
      plan,
      canCompletions,
      measureBaseline,
    );
    if (checkpointBytes > bounds.checkpointMaxBytes) {
      throw new DevelopmentRunPayloadCapacityError(
        `worst-case Continue-As-New checkpoint ${checkpointBytes} exceeds bound ${bounds.checkpointMaxBytes}`,
      );
    }
  }

  // Single-task campaigns never Continue-As-New with completions, but still
  // measure a one-completion checkpoint shape as defense in depth when n === 1
  // is not applicable — skip. Final/cancel results always include all completions.

  const completedBytes = measureCompletedResultBytes(
    plan,
    completions,
    measureBaseline,
  );
  if (completedBytes > bounds.completedResultMaxBytes) {
    throw new DevelopmentRunPayloadCapacityError(
      `worst-case campaign completed result ${completedBytes} exceeds bound ${bounds.completedResultMaxBytes}`,
    );
  }

  const cancelledBytes = measureCancelledAfterCommitBytes(
    plan,
    completions,
    measureBaseline,
  );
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
      null,
    ),
    completedResultWithMaxCompletionsBytes: measureCompletedResultBytes(
      plan,
      completions,
      null,
    ),
    cancelledAfterCommitWithMaxCompletionsBytes:
      measureCancelledAfterCommitBytes(plan, completions, null),
  };
}
