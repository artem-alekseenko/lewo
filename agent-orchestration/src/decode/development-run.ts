/**
 * Structural decoders for TrustedPlanSnapshot / TrustedTaskExecutionAuthority /
 * DevelopmentRun contracts (TA016).
 */

import type {
  DevelopmentRunInput,
  DevelopmentRunResult,
  DevelopmentRunStatus,
  DevelopmentRunSupervisorFailureKind,
  TrustedTaskExecutionAuthority,
} from "../contracts/development-run.js";
import {
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
} from "../contracts/development-run.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  type AgentPolicyVersion,
  type OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import { TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION } from "../plan/execution-authority.js";
import {
  assertTrustedPlanSnapshotIntegrity,
} from "../plan/canonicalize.js";
import type {
  TrustedPlanSnapshot,
  TrustedPlanTask,
} from "../plan/types.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import {
  decodeTaskDefinitionDigest,
  decodeTaskPlanDigest,
} from "./digests.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import {
  decodeBlockedResult,
  decodeCancelledResult,
  decodeFailedResult,
  decodeReadyForCommitResult,
} from "./results.js";
import { decodeTreeRevision } from "./stages.js";

function decodePlanTask(
  value: unknown,
  label: string,
): TrustedPlanTask {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["taskKey", "definitionDigest", "dependsOn", "ordinal"],
    label,
  );
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  if (!Array.isArray(value.dependsOn)) {
    failDecode(`${label}.dependsOn: must be array`);
  }
  const dependsOn: string[] = [];
  for (let i = 0; i < value.dependsOn.length; i += 1) {
    const dep = value.dependsOn[i];
    if (typeof dep !== "string") {
      failDecode(`${label}.dependsOn[${i}]: must be string`);
    }
    assertValidTaskKey(dep);
    dependsOn.push(dep);
  }
  if (
    typeof value.ordinal !== "number" ||
    !Number.isInteger(value.ordinal) ||
    value.ordinal < 0
  ) {
    failDecode(`${label}.ordinal: must be non-negative integer`);
  }
  return {
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
    dependsOn,
    ordinal: value.ordinal,
  };
}

/**
 * Decode and integrity-check a TrustedPlanSnapshot (recomputes planDigest).
 */
export function decodeTrustedPlanSnapshot(
  value: unknown,
  label = "TrustedPlanSnapshot",
): TrustedPlanSnapshot {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "planDigest",
      "sourceRepositoryKey",
      "planSourceRevision",
      "sourcePlanLocator",
      "tasks",
    ],
    label,
  );
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  assertValidRepositoryKey(value.sourceRepositoryKey);
  if (typeof value.sourcePlanLocator !== "string") {
    failDecode(`${label}.sourcePlanLocator: must be string`);
  }
  if (value.sourcePlanLocator.length === 0) {
    failDecode(`${label}.sourcePlanLocator: must be non-empty`);
  }
  if (!Array.isArray(value.tasks) || value.tasks.length === 0) {
    failDecode(`${label}.tasks: must be non-empty array`);
  }
  const tasks = value.tasks.map((task, i) =>
    decodePlanTask(task, `${label}.tasks[${i}]`),
  );
  const plan: TrustedPlanSnapshot = {
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    sourceRepositoryKey: value.sourceRepositoryKey,
    planSourceRevision: decodeTreeRevision(
      value.planSourceRevision,
      `${label}.planSourceRevision`,
    ),
    sourcePlanLocator: value.sourcePlanLocator,
    tasks,
  };
  try {
    assertTrustedPlanSnapshotIntegrity(plan);
  } catch {
    failDecode(`${label}: planDigest integrity check failed`);
  }
  return plan;
}

export function decodeTrustedTaskExecutionAuthority(
  value: unknown,
  label = "TrustedTaskExecutionAuthority",
): TrustedTaskExecutionAuthority {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "planDigest",
      "sourceRepositoryKey",
      "planSourceRevision",
      "sourcePlanLocator",
      "taskKey",
      "definitionDigest",
    ],
    label,
  );
  if (value.schemaVersion !== TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION) {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  assertValidRepositoryKey(value.sourceRepositoryKey);
  if (typeof value.sourcePlanLocator !== "string") {
    failDecode(`${label}.sourcePlanLocator: must be string`);
  }
  if (value.sourcePlanLocator.length === 0) {
    failDecode(`${label}.sourcePlanLocator: must be non-empty`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidTaskKey(value.taskKey);

  // Reject smuggled full-definition / path fields.
  for (const banned of [
    "canonicalUtf8",
    "instruction",
    "canonical",
    "prompt",
    "absolutePath",
    "path",
    "repositoryRoot",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }

  return {
    schemaVersion: TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION,
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    sourceRepositoryKey: value.sourceRepositoryKey,
    planSourceRevision: decodeTreeRevision(
      value.planSourceRevision,
      `${label}.planSourceRevision`,
    ),
    sourcePlanLocator: value.sourcePlanLocator,
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
  };
}

/**
 * Decode DevelopmentRunInput at Workflow / client boundary.
 */
export function decodeDevelopmentRunInput(
  value: unknown,
  label = "DevelopmentRunInput",
): DevelopmentRunInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "plan",
      "executionBaseRevision",
      "runTaskRequestCorrelationId",
      "orchestrationPolicyVersion",
      "policyVersion",
    ],
    label,
  );

  for (const banned of [
    "planId",
    "taskKey",
    "completed",
    "targetRef",
    "commitMessage",
    "acceptedRevision",
    "baseRevision",
    "requestCorrelationId",
    "maxCorrectionAttempts",
    "maxExecutorRenderAttempts",
    "maxReviewRenderAttempts",
    "executionScopeKey",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }

  if (
    value.orchestrationPolicyVersion !== SUPPORTED_ORCHESTRATION_POLICY_VERSION
  ) {
    failDecode(
      `${label}.orchestrationPolicyVersion: unsupported (supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION})`,
    );
  }
  if (value.policyVersion !== SUPPORTED_AGENT_POLICY_VERSION) {
    failDecode(
      `${label}.policyVersion: unsupported (supported=${SUPPORTED_AGENT_POLICY_VERSION})`,
    );
  }
  if (typeof value.runTaskRequestCorrelationId !== "string") {
    failDecode(`${label}.runTaskRequestCorrelationId: must be string`);
  }
  assertValidUuidV4(value.runTaskRequestCorrelationId);

  return {
    plan: decodeTrustedPlanSnapshot(value.plan, `${label}.plan`),
    executionBaseRevision: decodeTreeRevision(
      value.executionBaseRevision,
      `${label}.executionBaseRevision`,
    ),
    runTaskRequestCorrelationId: value.runTaskRequestCorrelationId,
    orchestrationPolicyVersion:
      SUPPORTED_ORCHESTRATION_POLICY_VERSION as OrchestrationPolicyVersion,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
  };
}

const DEVELOPMENT_RUN_STAGES = new Set([
  "STARTED",
  "PLAN_VERIFIED",
  "TASK_SELECTED",
  "DEFINITION_PROVING",
  "TASK_RUNNING",
]);

export function decodeDevelopmentRunStatus(
  value: unknown,
  label = "DevelopmentRunStatus",
): DevelopmentRunStatus {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "stage",
      "planDigest",
      "activeTaskKey",
      "sourceRunTaskWorkflowId",
      "sourceRunTaskFirstExecutionRunId",
    ],
    label,
  );
  if (typeof value.stage !== "string" || !DEVELOPMENT_RUN_STAGES.has(value.stage)) {
    failDecode(`${label}.stage: unknown`);
  }
  const activeTaskKey =
    value.activeTaskKey === null
      ? null
      : (() => {
          if (typeof value.activeTaskKey !== "string") {
            failDecode(`${label}.activeTaskKey: must be string or null`);
          }
          assertValidTaskKey(value.activeTaskKey);
          return value.activeTaskKey;
        })();
  const sourceRunTaskWorkflowId =
    value.sourceRunTaskWorkflowId === null
      ? null
      : (() => {
          if (typeof value.sourceRunTaskWorkflowId !== "string") {
            failDecode(
              `${label}.sourceRunTaskWorkflowId: must be string or null`,
            );
          }
          return value.sourceRunTaskWorkflowId;
        })();
  const sourceRunTaskFirstExecutionRunId =
    value.sourceRunTaskFirstExecutionRunId === null
      ? null
      : (() => {
          if (typeof value.sourceRunTaskFirstExecutionRunId !== "string") {
            failDecode(
              `${label}.sourceRunTaskFirstExecutionRunId: must be string or null`,
            );
          }
          return value.sourceRunTaskFirstExecutionRunId;
        })();

  return {
    stage: value.stage as DevelopmentRunStatus["stage"],
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    activeTaskKey,
    sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId,
  };
}

const SUPERVISOR_FAILURE_KINDS = new Set<DevelopmentRunSupervisorFailureKind>([
  "no_eligible_task",
  "definition_proof_failed",
  "child_start_failed",
  "child_result_invalid",
  "child_identity_mismatch",
  "campaign_invariant_failed",
]);

function decodeOptionalTaskKey(
  value: unknown,
  label: string,
): string | undefined {
  if (value === undefined) {
    return undefined;
  }
  if (typeof value !== "string") {
    failDecode(`${label}: must be string when present`);
  }
  assertValidTaskKey(value);
  return value;
}

function decodeOptionalString(
  value: unknown,
  label: string,
): string | undefined {
  if (value === undefined) {
    return undefined;
  }
  if (typeof value !== "string" || value.length === 0) {
    failDecode(`${label}: must be non-empty string when present`);
  }
  return value;
}

function decodeAuthorityIdentityFields(
  value: Record<string, unknown>,
  label: string,
): {
  planDigest: TaskPlanDigest;
  sourceRepositoryKey: string;
  planSourceRevision: TreeRevision;
  sourcePlanLocator: string;
  executionBaseRevision: TreeRevision;
  taskKey: string;
  definitionDigest: TaskDefinitionDigest;
  sourceRunTaskWorkflowId: string;
  sourceRunTaskFirstExecutionRunId: string;
} {
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  assertValidRepositoryKey(value.sourceRepositoryKey);
  if (typeof value.sourcePlanLocator !== "string") {
    failDecode(`${label}.sourcePlanLocator: must be string`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  if (typeof value.sourceRunTaskWorkflowId !== "string") {
    failDecode(`${label}.sourceRunTaskWorkflowId: must be string`);
  }
  if (typeof value.sourceRunTaskFirstExecutionRunId !== "string") {
    failDecode(`${label}.sourceRunTaskFirstExecutionRunId: must be string`);
  }
  return {
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    sourceRepositoryKey: value.sourceRepositoryKey,
    planSourceRevision: decodeTreeRevision(
      value.planSourceRevision,
      `${label}.planSourceRevision`,
    ),
    sourcePlanLocator: value.sourcePlanLocator,
    executionBaseRevision: decodeTreeRevision(
      value.executionBaseRevision,
      `${label}.executionBaseRevision`,
    ),
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
    sourceRunTaskWorkflowId: value.sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId: value.sourceRunTaskFirstExecutionRunId,
  };
}

/**
 * Structural decode of closed DevelopmentRunResult.
 */
export function decodeDevelopmentRunResult(
  value: unknown,
  label = "DevelopmentRunResult",
): DevelopmentRunResult {
  assertObject(value, label);
  if (value.schemaVersion !== DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION) {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.outcome !== "string") {
    failDecode(`${label}.outcome: must be string`);
  }

  if (value.outcome === "ready_for_explicit_commit") {
    assertExactKeys(
      value,
      [
        "schemaVersion",
        "outcome",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "taskKey",
        "definitionDigest",
        "sourceRunTaskWorkflowId",
        "sourceRunTaskFirstExecutionRunId",
        "readyForCommit",
      ],
      label,
    );
    const identity = decodeAuthorityIdentityFields(value, label);
    return {
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "ready_for_explicit_commit",
      ...identity,
      readyForCommit: decodeReadyForCommitResult(
        value.readyForCommit,
        `${label}.readyForCommit`,
      ),
    };
  }

  if (value.outcome === "blocked") {
    assertExactKeys(
      value,
      [
        "schemaVersion",
        "outcome",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "taskKey",
        "definitionDigest",
        "sourceRunTaskWorkflowId",
        "sourceRunTaskFirstExecutionRunId",
        "runTaskResult",
      ],
      label,
    );
    const identity = decodeAuthorityIdentityFields(value, label);
    return {
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "blocked",
      ...identity,
      runTaskResult: decodeBlockedResult(
        value.runTaskResult,
        `${label}.runTaskResult`,
      ),
    };
  }

  if (value.outcome === "cancelled") {
    assertExactKeys(
      value,
      [
        "schemaVersion",
        "outcome",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "taskKey",
        "definitionDigest",
        "sourceRunTaskWorkflowId",
        "sourceRunTaskFirstExecutionRunId",
        "runTaskResult",
      ],
      label,
    );
    const identity = decodeAuthorityIdentityFields(value, label);
    return {
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "cancelled",
      ...identity,
      runTaskResult: decodeCancelledResult(
        value.runTaskResult,
        `${label}.runTaskResult`,
      ),
    };
  }

  if (value.outcome === "failed") {
    if (value.kind === "run_task") {
      assertExactKeys(
        value,
        [
          "schemaVersion",
          "outcome",
          "kind",
          "planDigest",
          "sourceRepositoryKey",
          "planSourceRevision",
          "sourcePlanLocator",
          "executionBaseRevision",
          "taskKey",
          "definitionDigest",
          "sourceRunTaskWorkflowId",
          "sourceRunTaskFirstExecutionRunId",
          "runTaskResult",
        ],
        label,
      );
      const identity = decodeAuthorityIdentityFields(value, label);
      return {
        schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
        outcome: "failed",
        kind: "run_task",
        ...identity,
        runTaskResult: decodeFailedResult(
          value.runTaskResult,
          `${label}.runTaskResult`,
        ),
      };
    }
    if (value.kind === "supervisor") {
      const allowed = new Set([
        "schemaVersion",
        "outcome",
        "kind",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "workflowFailureCode",
        "supervisorFailureKind",
        "taskKey",
        "definitionDigest",
        "sourceRunTaskWorkflowId",
        "sourceRunTaskFirstExecutionRunId",
      ]);
      for (const key of Object.keys(value)) {
        if (!allowed.has(key)) {
          failDecode(`${label}: unknown field ${key}`);
        }
      }
      for (const key of [
        "schemaVersion",
        "outcome",
        "kind",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "workflowFailureCode",
        "supervisorFailureKind",
      ] as const) {
        if (!(key in value)) {
          failDecode(`${label}: missing field ${key}`);
        }
      }
      if (typeof value.sourceRepositoryKey !== "string") {
        failDecode(`${label}.sourceRepositoryKey: must be string`);
      }
      assertValidRepositoryKey(value.sourceRepositoryKey);
      if (typeof value.sourcePlanLocator !== "string") {
        failDecode(`${label}.sourcePlanLocator: must be string`);
      }
      if (value.workflowFailureCode !== "orchestration_invariant_failed") {
        failDecode(`${label}.workflowFailureCode: must be orchestration_invariant_failed`);
      }
      if (
        typeof value.supervisorFailureKind !== "string" ||
        !SUPERVISOR_FAILURE_KINDS.has(
          value.supervisorFailureKind as DevelopmentRunSupervisorFailureKind,
        )
      ) {
        failDecode(`${label}.supervisorFailureKind: unknown`);
      }
      const result: DevelopmentRunResult = {
        schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
        outcome: "failed",
        kind: "supervisor",
        planDigest: decodeTaskPlanDigest(
          value.planDigest,
          `${label}.planDigest`,
        ),
        sourceRepositoryKey: value.sourceRepositoryKey,
        planSourceRevision: decodeTreeRevision(
          value.planSourceRevision,
          `${label}.planSourceRevision`,
        ),
        sourcePlanLocator: value.sourcePlanLocator,
        executionBaseRevision: decodeTreeRevision(
          value.executionBaseRevision,
          `${label}.executionBaseRevision`,
        ),
        workflowFailureCode: "orchestration_invariant_failed",
        supervisorFailureKind:
          value.supervisorFailureKind as DevelopmentRunSupervisorFailureKind,
      };
      const taskKey = decodeOptionalTaskKey(value.taskKey, `${label}.taskKey`);
      if (taskKey !== undefined) {
        (result as { taskKey?: string }).taskKey = taskKey;
      }
      if (value.definitionDigest !== undefined) {
        (result as { definitionDigest?: TaskDefinitionDigest }).definitionDigest =
          decodeTaskDefinitionDigest(
            value.definitionDigest,
            `${label}.definitionDigest`,
          );
      }
      const childId = decodeOptionalString(
        value.sourceRunTaskWorkflowId,
        `${label}.sourceRunTaskWorkflowId`,
      );
      if (childId !== undefined) {
        (result as { sourceRunTaskWorkflowId?: string }).sourceRunTaskWorkflowId =
          childId;
      }
      const childRun = decodeOptionalString(
        value.sourceRunTaskFirstExecutionRunId,
        `${label}.sourceRunTaskFirstExecutionRunId`,
      );
      if (childRun !== undefined) {
        (
          result as { sourceRunTaskFirstExecutionRunId?: string }
        ).sourceRunTaskFirstExecutionRunId = childRun;
      }
      return result;
    }
    failDecode(`${label}.kind: unknown failed kind`);
  }

  failDecode(`${label}.outcome: unknown`);
}
