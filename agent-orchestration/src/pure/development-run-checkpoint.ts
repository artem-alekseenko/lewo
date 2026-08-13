/**
 * DevelopmentRunCheckpoint validation + size bound (TA017 Continue-As-New).
 */

import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  type DevelopmentRunCheckpoint,
  type TrustedTaskCompletion,
} from "../contracts/development-run.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
} from "../contracts/enums.js";
import { assertTrustedPlanSnapshotIntegrity } from "../plan/canonicalize.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import {
  assertCampaignPayloadByteLength,
  DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
  DevelopmentRunPayloadCapacityError,
} from "./development-run-payload-capacity.js";
import { buildWorkflowId } from "./workflow-id.js";
import {
  assertTrustedTaskCompletionMatchesPlan,
  assertTrustedTaskCompletionShape,
  projectCompletionForEligibility,
} from "./trusted-task-completion.js";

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
  if (value.status !== "running") {
    fail("checkpoint.status must be running at Continue-As-New boundary");
  }
  if (
    value.orchestrationPolicyVersion !== SUPPORTED_ORCHESTRATION_POLICY_VERSION
  ) {
    fail("checkpoint.orchestrationPolicyVersion unsupported");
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
  ] as const) {
    if (banned in raw) {
      fail(`checkpoint must not carry ${banned}`);
    }
  }

  try {
    assertTrustedPlanSnapshotIntegrity(value.plan);
  } catch {
    fail("checkpoint plan snapshot integrity failed");
  }

  if (!Array.isArray(value.completed) || value.completed.length === 0) {
    fail("checkpoint.completed must be a non-empty array");
  }

  assertCompletionPrefix(value.plan, value.completed);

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
 */
export function assertCompletionPrefix(
  plan: TrustedPlanSnapshot,
  completed: readonly TrustedTaskCompletion[],
): void {
  const seen = new Set<string>();
  for (let i = 0; i < completed.length; i += 1) {
    const completion = completed[i]!;
    assertTrustedTaskCompletionShape(completion, `completed[${i}]`);
    assertTrustedTaskCompletionMatchesPlan(completion, plan);

    if (seen.has(completion.taskKey)) {
      fail(`duplicate completed taskKey ${completion.taskKey}`);
    }

    const expectedWorkflowId = buildWorkflowId(
      plan.sourceRepositoryKey,
      completion.taskKey,
    );
    if (completion.sourceRunTaskWorkflowId !== expectedWorkflowId) {
      fail(
        `completed[${i}].sourceRunTaskWorkflowId must be canonical for repository/task`,
      );
    }

    const prior = completed.slice(0, i).map(projectCompletionForEligibility);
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

export function buildDevelopmentRunCheckpoint(input: {
  plan: TrustedPlanSnapshot;
  completed: readonly TrustedTaskCompletion[];
  executionBaseRevision: string;
  orchestrationPolicyVersion: typeof SUPPORTED_ORCHESTRATION_POLICY_VERSION;
  policyVersion: typeof SUPPORTED_AGENT_POLICY_VERSION;
}): DevelopmentRunCheckpoint {
  const checkpoint: DevelopmentRunCheckpoint = {
    schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
    plan: input.plan,
    completed: input.completed,
    executionBaseRevision: input.executionBaseRevision as DevelopmentRunCheckpoint["executionBaseRevision"],
    orchestrationPolicyVersion: input.orchestrationPolicyVersion,
    policyVersion: input.policyVersion,
    status: "running",
  };
  assertDevelopmentRunCheckpoint(checkpoint);
  return checkpoint;
}
