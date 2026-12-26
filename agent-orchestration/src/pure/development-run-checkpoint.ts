/**
 * DevelopmentRunCheckpoint validation + size bound for Continue-As-New.
 *
 * The checkpoint carries the compact completion baseline, the runtime identity
 * and the budget state, so a campaign survives Continue-As-New without reading
 * mutable Markdown again. Baseline entries are NEVER TrustedTaskCompletion.
 */

import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  type DevelopmentRunCheckpoint,
  type TrustedDevelopmentCompletionBaselineV1,
  type TrustedTaskCompletion,
} from "../contracts/development-run.js";
import {
  isDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  isCurrentOrchestrationPolicyVersion,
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
 * - requiredRuntimeIdentity is null or canonical
 */
export function assertDevelopmentRunCheckpoint(
  value: DevelopmentRunCheckpoint,
): void {
  if (value === null || typeof value !== "object") {
    fail("checkpoint must be an object");
  }
  if (value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION) {
    fail("checkpoint.schemaVersion unsupported");
  }
  const baseline = value.completionBaseline;
  if (value.status !== "running") {
    fail("checkpoint.status must be running at Continue-As-New boundary");
  }
  if (!isCurrentOrchestrationPolicyVersion(value.orchestrationPolicyVersion)) {
    fail(
      `checkpoint.orchestrationPolicyVersion unsupported (supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION})`,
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

  if (
    value.requiredRuntimeIdentity !== null &&
    !isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)
  ) {
    fail(
      "checkpoint.requiredRuntimeIdentity must be null or a canonical development-runtime-identity/1 digest",
    );
  }
  if (value.taskBatch !== null) {
    try { assertCampaignTaskBatchState(value.taskBatch, "checkpoint.taskBatch"); }
    catch (error) { fail(error instanceof Error ? error.message : "checkpoint.taskBatch invalid"); }
  }
  if (value.phaseWindow !== null) {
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

/**
 * Completions must be a deterministic selection prefix: each successive
 * completion must have been the unique eligible task given prior completions.
 *
 * TA019: prior eligibility includes the trusted baseline projection, so an
 * adopted campaign's first autonomous completion is the task that follows the
 * baseline — never a manufactured baseline TrustedTaskCompletion.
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

/** Build a Continue-As-New checkpoint. An omitted optional field becomes null. */
export function buildDevelopmentRunCheckpoint(input: {
  plan: TrustedPlanSnapshot;
  completed: readonly TrustedTaskCompletion[];
  executionBaseRevision: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: typeof SUPPORTED_AGENT_POLICY_VERSION;
  completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
  requiredRuntimeIdentity?: string | null;
  resourceBudget?: CampaignResourceBudgetStateV1 | null;
  taskBatch?: CampaignTaskBatchStateV1 | null;
  phaseWindow?: CampaignPhaseWindowStateV1 | null;
}): DevelopmentRunCheckpoint {
  const checkpoint: DevelopmentRunCheckpoint = {
    schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
    plan: input.plan,
    completed: input.completed,
    completionBaseline: input.completionBaseline ?? null,
    executionBaseRevision:
      input.executionBaseRevision as DevelopmentRunCheckpoint["executionBaseRevision"],
    orchestrationPolicyVersion: input.orchestrationPolicyVersion,
    policyVersion: input.policyVersion,
    status: "running",
    requiredRuntimeIdentity: (input.requiredRuntimeIdentity ??
      null) as DevelopmentRuntimeIdentityDigest | null,
    resourceBudget: input.resourceBudget ?? null,
    taskBatch: input.taskBatch ?? null,
    phaseWindow: input.phaseWindow ?? null,
  };
  assertDevelopmentRunCheckpoint(checkpoint);
  return checkpoint;
}
