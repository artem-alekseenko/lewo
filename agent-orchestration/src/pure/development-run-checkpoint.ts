/**
 * DevelopmentRunCheckpoint validation + size bound (TA017 Continue-As-New).
 *
 * TA019 adds checkpoint v2, which carries the compact trusted completion
 * baseline so an adopted campaign survives Continue-As-New without re-reading
 * mutable Markdown. Baseline entries are NEVER TrustedTaskCompletion.
 *
 * TA026 adds checkpoint v3, which preserves the frozen campaign
 * `requiredRuntimeIdentity` across every Continue-As-New hop. Pre-TA026 v1/v2
 * checkpoints remain replay-compatible without the field.
 */

import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6,
  type DevelopmentRunCheckpoint,
  type DevelopmentRunCheckpointV2,
  type DevelopmentRunCheckpointV3,
  type DevelopmentRunCheckpointV4,
  type DevelopmentRunCheckpointV5,
  type DevelopmentRunCheckpointV6,
  type TrustedDevelopmentCompletionBaselineV1,
  type TrustedTaskCompletion,
} from "../contracts/development-run.js";
import {
  isDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";
import {
  REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS,
  SUPPORTED_AGENT_POLICY_VERSION,
  isReplayCompatibleOrchestrationPolicyVersion,
  type OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import { assertTrustedPlanSnapshotIntegrity } from "../plan/canonicalize.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import type {
  PlanEligibilityCompletion,
  TrustedPlanSnapshot,
} from "../plan/types.js";
import {
  assertTrustedDevelopmentCompletionBaseline,
  DevelopmentCompletionBaselineError,
  projectBaselineForEligibility,
} from "./development-completion-baseline.js";
import {
  assertCampaignPayloadByteLength,
  DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
  DevelopmentRunPayloadCapacityError,
} from "./development-run-payload-capacity.js";
import { assertSourceRunTaskWorkflowIdForPlan } from "./workflow-id.js";
import {
  assertTrustedTaskCompletionMatchesPlan,
  assertTrustedTaskCompletionShape,
  projectCompletionForEligibility,
} from "./trusted-task-completion.js";
import type { CampaignResourceBudgetStateV1 } from "../contracts/campaign-resource-budget.js";
import type { CampaignTaskBatchStateV1 } from "../contracts/campaign-task-batch.js";
import { assertCampaignTaskBatchState } from "./campaign-task-batch.js";
import type { CampaignPhaseWindowStateV1 } from "../contracts/campaign-phase-window.js";
import { assertCampaignPhaseWindowState } from "./campaign-phase-window.js";

export { DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES };

export class DevelopmentRunCheckpointError extends Error {
  readonly kind = "development_run_checkpoint_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "DevelopmentRunCheckpointError";
  }
}

function fail(message: string): never {
  throw new DevelopmentRunCheckpointError(message);
}

function supportedSchemaVersion(
  schemaVersion: unknown,
): schemaVersion is
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5
  | typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6 {
  return (
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2 ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3 ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4 ||
    schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5
    || schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6
  );
}

/**
 * Prove a Continue-As-New checkpoint is safe to resume.
 *
 * Requires:
 * - plan snapshot integrity
 * - every completion matches plan digests / canonical IDs
 * - no duplicate taskKeys
 * - completions form a valid deterministic selection prefix
 * - completed.length > 0
 * - executionBaseRevision == last completion.committedRevision
 * - status === "running"
 * - no activeTaskKey encoded
 * - serialized size within bound
 * - v3 carries canonical requiredRuntimeIdentity (never silent null)
 */
export function assertDevelopmentRunCheckpoint(
  value: DevelopmentRunCheckpoint,
): void {
  if (value === null || typeof value !== "object") {
    fail("checkpoint must be an object");
  }
  if (!supportedSchemaVersion(value.schemaVersion)) {
    fail("checkpoint.schemaVersion unsupported");
  }
  const baseline = checkpointCompletionBaseline(value);
  if (
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION &&
    "completionBaseline" in (value as unknown as Record<string, unknown>)
  ) {
    fail("checkpoint v1 must not carry completionBaseline");
  }
  if (
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3 &&
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4 &&
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5 &&
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6 &&
    "requiredRuntimeIdentity" in (value as unknown as Record<string, unknown>)
  ) {
    fail("checkpoint v1/v2 must not carry requiredRuntimeIdentity");
  }
  if (
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4 &&
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5 &&
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6 &&
    "resourceBudget" in (value as unknown as Record<string, unknown>)
  ) {
    fail("checkpoint v1/v2/v3 must not carry resourceBudget");
  }
  if (value.status !== "running") {
    fail("checkpoint.status must be running at Continue-As-New boundary");
  }
  if (
    !isReplayCompatibleOrchestrationPolicyVersion(
      value.orchestrationPolicyVersion,
    )
  ) {
    fail(
      `checkpoint.orchestrationPolicyVersion unsupported (replay-compatible=${REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS.join("|")})`,
    );
  }
  if (value.policyVersion !== SUPPORTED_AGENT_POLICY_VERSION) {
    fail("checkpoint.policyVersion unsupported");
  }

  // Reject active child encoding at the boundary.
  const raw = value as unknown as Record<string, unknown>;
  if ("activeTaskKey" in raw && raw.activeTaskKey != null) {
    fail("checkpoint must not encode activeTaskKey at Continue-As-New boundary");
  }
  for (const banned of [
    "sourceRunTaskWorkflowId",
    "sourceRunTaskFirstExecutionRunId",
    "commitWorkflowId",
    "taskBody",
    "implementationReport",
    "review",
    "readyForCommit",
    "phaseBoundary",
    "nextPhaseKey",
    "nextTaskKey",
    "completedPhaseKey",
    "currentPhaseKey",
    "consumed",
    "providerInvocationAttempts",
    "totalTokens",
    "exhaustedDimensions",
  ] as const) {
    if (banned in raw) {
      fail(`checkpoint must not carry ${banned}`);
    }
  }

  if (isCheckpointV3(value) || isCheckpointV4(value) || isCheckpointV5(value) || isCheckpointV6(value)) {
    if (!isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)) {
      fail(
      "checkpoint v3/v4 requiredRuntimeIdentity must be canonical development-runtime-identity/1 digest (cannot erase TA026 authority)",
      );
    }
  }
  if (isCheckpointV5(value) || isCheckpointV6(value)) {
    if (value.taskBatch !== null) {
      try { assertCampaignTaskBatchState(value.taskBatch, "checkpoint.taskBatch"); }
      catch (error) { fail(error instanceof Error ? error.message : "checkpoint.taskBatch invalid"); }
    }
  }
  if (isCheckpointV6(value)) {
    try { assertCampaignPhaseWindowState(value.phaseWindow, "checkpoint.phaseWindow"); }
    catch (error) { fail(error instanceof Error ? error.message : "checkpoint.phaseWindow invalid"); }
  }

  try {
    assertTrustedPlanSnapshotIntegrity(value.plan);
  } catch {
    fail("checkpoint plan snapshot integrity failed");
  }

  if (baseline !== null) {
    try {
      assertTrustedDevelopmentCompletionBaseline(baseline, value.plan);
    } catch (error) {
      if (error instanceof DevelopmentCompletionBaselineError) {
        fail(`checkpoint.completionBaseline invalid: ${error.message}`);
      }
      throw error;
    }
  }

  if (!Array.isArray(value.completed) || value.completed.length === 0) {
    fail("checkpoint.completed must be a non-empty array");
  }

  assertCompletionPrefix(value.plan, value.completed, baseline);

  const last = value.completed[value.completed.length - 1]!;
  if (value.executionBaseRevision !== last.committedRevision) {
    fail(
      "checkpoint.executionBaseRevision must equal most recently appended committedRevision",
    );
  }

  try {
    assertCampaignPayloadByteLength(
      JSON.stringify(value),
      DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
      "checkpoint",
    );
  } catch (error) {
    if (error instanceof DevelopmentRunPayloadCapacityError) {
      fail(error.message);
    }
    throw error;
  }
}

/** Narrow a checkpoint union to the TA019 baseline-carrying shape (v2 or v3). */
export function isCheckpointV2(
  value: DevelopmentRunCheckpoint,
): value is DevelopmentRunCheckpointV2 {
  return value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2;
}

/** Narrow a checkpoint union to the TA026 identity-carrying shape. */
export function isCheckpointV3(
  value: DevelopmentRunCheckpoint,
): value is DevelopmentRunCheckpointV3 {
  return value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3;
}

export function isCheckpointV4(
  value: DevelopmentRunCheckpoint,
): value is DevelopmentRunCheckpointV4 {
  return value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4;
}

export function isCheckpointV5(
  value: DevelopmentRunCheckpoint,
): value is DevelopmentRunCheckpointV5 {
  return value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5;
}

export function isCheckpointV6(value: DevelopmentRunCheckpoint): value is DevelopmentRunCheckpointV6 {
  return value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6;
}

/**
 * Completions must be a deterministic selection prefix: each successive
 * completion must have been the unique eligible task given prior completions.
 *
 * TA019: prior eligibility includes the trusted baseline projection, so an
 * adopted campaign's first autonomous completion is the task that follows the
 * legacy baseline — never a manufactured baseline TrustedTaskCompletion.
 */
export function assertCompletionPrefix(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
  completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null,
): void {
  const baselinePrior: readonly PlanEligibilityCompletion[] =
    projectBaselineForEligibility(completionBaseline);
  const seen = new Set<string>();
  for (let i = 0; i < completed.length; i += 1) {
    const completion = completed[i]!;
    assertTrustedTaskCompletionShape(completion, `completed[${i}]`);
    assertTrustedTaskCompletionMatchesPlan(completion, plan);

    if (seen.has(completion.taskKey)) {
      fail(`duplicate completed taskKey ${completion.taskKey}`);
    }

    try {
      assertSourceRunTaskWorkflowIdForPlan({
        sourceRunTaskWorkflowId: completion.sourceRunTaskWorkflowId,
        repositoryKey: plan.sourceRepositoryKey,
        taskKey: completion.taskKey,
        planDigest: plan.planDigest,
      });
    } catch {
      fail(
        `completed[${i}].sourceRunTaskWorkflowId must be canonical for repository/task`,
      );
    }

    const prior = [
      ...baselinePrior,
      ...completed.slice(0, i).map(projectCompletionForEligibility),
    ];
    const selection = selectEligibleTask({
      plan,
      completed: prior,
    });
    if (selection.kind !== "eligible") {
      fail(
        `completed[${i}] is not reachable: no eligible task under prior completions`,
      );
    }
    if (selection.task.taskKey !== completion.taskKey) {
      fail(
        `completed[${i}] breaks deterministic selection prefix (expected ${selection.task.taskKey})`,
      );
    }
    if (selection.task.definitionDigest !== completion.definitionDigest) {
      fail(`completed[${i}] definitionDigest mismatches eligible selection`);
    }
    seen.add(completion.taskKey);
  }
}

/**
 * Build a Continue-As-New checkpoint.
 *
 * Omitting `completionBaseline` yields schema v1 (pre-TA019 shape, unchanged).
 * Passing `completionBaseline` without `requiredRuntimeIdentity` yields schema
 * v2 (TA019). Passing a canonical `requiredRuntimeIdentity` yields schema v3
 * (TA026) and requires `completionBaseline` to be provided explicitly
 * (including `null`) so baseline carriage stays unambiguous.
 */
export function buildDevelopmentRunCheckpoint(input: {
  plan: TrustedPlanSnapshot;
  completed: readonly TrustedTaskCompletion[];
  executionBaseRevision: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: typeof SUPPORTED_AGENT_POLICY_VERSION;
  completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
  requiredRuntimeIdentity?: string;
  resourceBudget?: CampaignResourceBudgetStateV1 | null;
  taskBatch?: CampaignTaskBatchStateV1;
  phaseWindow?: CampaignPhaseWindowStateV1;
}): DevelopmentRunCheckpoint {
  const executionBaseRevision =
    input.executionBaseRevision as DevelopmentRunCheckpoint["executionBaseRevision"];

  if (input.taskBatch !== undefined || input.phaseWindow !== undefined) {
    if (input.requiredRuntimeIdentity === undefined) {
      fail("checkpoint v5 requires requiredRuntimeIdentity");
    }
    if (!isDevelopmentRuntimeIdentityDigest(input.requiredRuntimeIdentity)) {
      fail(
        "requiredRuntimeIdentity must be canonical development-runtime-identity/1 digest when building checkpoint v5",
      );
    }
    if (input.completionBaseline === undefined) {
      fail("checkpoint v5 requires explicit completionBaseline (including null)");
    }
    if (input.taskBatch !== undefined) {
      try { assertCampaignTaskBatchState(input.taskBatch, "taskBatch"); }
      catch (error) { fail(error instanceof Error ? error.message : "taskBatch invalid"); }
    }
    if (input.phaseWindow !== undefined) {
      try { assertCampaignPhaseWindowState(input.phaseWindow, "phaseWindow"); }
      catch (error) { fail(error instanceof Error ? error.message : "phaseWindow invalid"); }
    }
    if (input.phaseWindow !== undefined) {
      try { assertCampaignPhaseWindowState(input.phaseWindow, "phaseWindow"); }
      catch (error) { fail(error instanceof Error ? error.message : "phaseWindow invalid"); }
    }
    const checkpoint: DevelopmentRunCheckpointV5 | DevelopmentRunCheckpointV6 = input.phaseWindow === undefined ? {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5,
      plan: input.plan,
      completed: input.completed,
      completionBaseline: input.completionBaseline,
      executionBaseRevision,
      orchestrationPolicyVersion: input.orchestrationPolicyVersion,
      policyVersion: input.policyVersion,
      status: "running",
      requiredRuntimeIdentity: input.requiredRuntimeIdentity,
      resourceBudget: input.resourceBudget ?? null,
      taskBatch: input.taskBatch!,
    } : {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6,
      plan: input.plan,
      completed: input.completed,
      completionBaseline: input.completionBaseline,
      executionBaseRevision,
      orchestrationPolicyVersion: input.orchestrationPolicyVersion,
      policyVersion: input.policyVersion,
      status: "running",
      requiredRuntimeIdentity: input.requiredRuntimeIdentity,
      resourceBudget: input.resourceBudget ?? null,
      taskBatch: input.taskBatch ?? null,
      phaseWindow: input.phaseWindow,
    };
    assertDevelopmentRunCheckpoint(checkpoint);
    return checkpoint;
  }

  if (input.resourceBudget !== undefined) {
    if (input.requiredRuntimeIdentity === undefined) {
      fail("checkpoint v4 requires requiredRuntimeIdentity");
    }
    if (!isDevelopmentRuntimeIdentityDigest(input.requiredRuntimeIdentity)) {
      fail(
        "requiredRuntimeIdentity must be canonical development-runtime-identity/1 digest when building checkpoint v4",
      );
    }
    if (input.completionBaseline === undefined) {
      fail(
        "checkpoint v4 requires explicit completionBaseline (including null)",
      );
    }
    const checkpoint: DevelopmentRunCheckpointV4 = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
      plan: input.plan,
      completed: input.completed,
      completionBaseline: input.completionBaseline,
      executionBaseRevision,
      orchestrationPolicyVersion: input.orchestrationPolicyVersion,
      policyVersion: input.policyVersion,
      status: "running",
      requiredRuntimeIdentity: input.requiredRuntimeIdentity,
      resourceBudget: input.resourceBudget,
    };
    assertDevelopmentRunCheckpoint(checkpoint);
    return checkpoint;
  }

  if (input.requiredRuntimeIdentity !== undefined) {
    if (!isDevelopmentRuntimeIdentityDigest(input.requiredRuntimeIdentity)) {
      fail(
        "requiredRuntimeIdentity must be canonical development-runtime-identity/1 digest when building checkpoint v3",
      );
    }
    if (input.completionBaseline === undefined) {
      fail(
        "checkpoint v3 requires explicit completionBaseline (including null)",
      );
    }
    const checkpoint: DevelopmentRunCheckpointV3 = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
      plan: input.plan,
      completed: input.completed,
      completionBaseline: input.completionBaseline,
      executionBaseRevision,
      orchestrationPolicyVersion: input.orchestrationPolicyVersion,
      policyVersion: input.policyVersion,
      status: "running",
      requiredRuntimeIdentity: input.requiredRuntimeIdentity,
    };
    assertDevelopmentRunCheckpoint(checkpoint);
    return checkpoint;
  }

  const checkpoint: DevelopmentRunCheckpoint =
    input.completionBaseline === undefined
      ? {
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
          plan: input.plan,
          completed: input.completed,
          executionBaseRevision,
          orchestrationPolicyVersion: input.orchestrationPolicyVersion,
          policyVersion: input.policyVersion,
          status: "running",
        }
      : {
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
          plan: input.plan,
          completed: input.completed,
          completionBaseline: input.completionBaseline,
          executionBaseRevision,
          orchestrationPolicyVersion: input.orchestrationPolicyVersion,
          policyVersion: input.policyVersion,
          status: "running",
        };
  assertDevelopmentRunCheckpoint(checkpoint);
  return checkpoint;
}

/** Read the checkpoint baseline regardless of schema version. */
export function checkpointCompletionBaseline(
  checkpoint: DevelopmentRunCheckpoint,
): TrustedDevelopmentCompletionBaselineV1 | null {
  if (
    isCheckpointV5(checkpoint) ||
    isCheckpointV6(checkpoint) ||
    isCheckpointV4(checkpoint) ||
    isCheckpointV3(checkpoint) ||
    isCheckpointV2(checkpoint)
  ) {
    return checkpoint.completionBaseline;
  }
  return null;
}

/**
 * Frozen TA026 campaign identity from a checkpoint.
 * v1/v2 (pre-TA026) → null (replay-compatible absence).
 * v3/v4 → exact canonical requiredRuntimeIdentity (never synthesized null).
 */
export function checkpointRequiredRuntimeIdentity(
  checkpoint: DevelopmentRunCheckpoint,
): DevelopmentRuntimeIdentityDigest | null {
  return isCheckpointV3(checkpoint) || isCheckpointV4(checkpoint) || isCheckpointV5(checkpoint) || isCheckpointV6(checkpoint)
    ? checkpoint.requiredRuntimeIdentity
    : null;
}

export function checkpointResourceBudget(
  checkpoint: DevelopmentRunCheckpoint,
): CampaignResourceBudgetStateV1 | null {
  return isCheckpointV5(checkpoint) || isCheckpointV6(checkpoint) || isCheckpointV4(checkpoint)
    ? checkpoint.resourceBudget
    : null;
}

export function checkpointTaskBatch(
  checkpoint: DevelopmentRunCheckpoint,
): CampaignTaskBatchStateV1 | null {
  return isCheckpointV5(checkpoint) || isCheckpointV6(checkpoint) ? checkpoint.taskBatch : null;
}

export function checkpointPhaseWindow(checkpoint: DevelopmentRunCheckpoint): CampaignPhaseWindowStateV1 | null {
  return isCheckpointV6(checkpoint) ? checkpoint.phaseWindow : null;
}
