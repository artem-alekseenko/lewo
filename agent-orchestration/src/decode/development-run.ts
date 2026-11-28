/**
 * Structural decoders for TrustedPlanSnapshot / TrustedTaskExecutionAuthority /
 * DevelopmentRun contracts (TA016 / TA017).
 */

import type {
  DevelopmentRunCampaignCompletedResult,
  DevelopmentRunCampaignStatus,
  DevelopmentRunCheckpoint,
  DevelopmentRunCancelledAfterCommitResult,
  DevelopmentRunCommitFailedResult,
  DevelopmentRunInput,
  DevelopmentRunPauseReason,
  DevelopmentRunPhaseBoundary,
  DevelopmentRunResult,
  DevelopmentRunStatus,
  DevelopmentRunSupervisorFailureKind,
  TrustedTaskCompletion,
  TrustedTaskExecutionAuthority,
} from "../contracts/development-run.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6,
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
} from "../contracts/development-run.js";
import {
  isDevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";
import { decodeOptionalCompletionBaseline } from "./development-completion-baseline.js";
import {
  REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS,
  SUPPORTED_AGENT_POLICY_VERSION,
  isReplayCompatibleOrchestrationPolicyVersion,
  type AgentPolicyVersion,
} from "../contracts/enums.js";
import {
  decodeCampaignResourceBudgetPolicy,
  decodeCampaignResourceBudgetState,
  decodeDevelopmentRunResourceBudgetStatus,
} from "./campaign-resource-budget.js";
import {
  assertCampaignTaskBatchState,
  assertDevelopmentRunTaskBatchStatus,
  createCampaignTaskBatch,
} from "../pure/campaign-task-batch.js";
import { createCampaignPhaseWindow, assertCampaignPhaseWindowState } from "../pure/campaign-phase-window.js";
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
  inspectTrustedPhaseKey,
  trustedPlanHasPhaseAuthority,
} from "../plan/phase.js";
import { assertDevelopmentRunCheckpoint } from "../pure/development-run-checkpoint.js";
import { buildCommitWorkflowId } from "../pure/commit-workflow-id.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import { assertSourceRunTaskWorkflowIdForPlan } from "../pure/workflow-id.js";
import {
  decodeTaskDefinitionDigest,
  decodeTaskPlanDigest,
} from "./digests.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { isOrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";
import {
  decodeBlockedResult,
  decodeCancelledResult,
  decodeFailedResult,
  decodeReadyForCommitResult,
} from "./results.js";
import { decodeCommitFailedResult } from "./commit.js";
import { decodeTreeRevision } from "./stages.js";

const PLAN_TASK_LEGACY_KEYS = [
  "taskKey",
  "definitionDigest",
  "dependsOn",
  "ordinal",
] as const;

const PLAN_TASK_PHASE_KEYS = [...PLAN_TASK_LEGACY_KEYS, "phaseKey"] as const;

function decodePlanTask(
  value: unknown,
  label: string,
): TrustedPlanTask {
  assertObject(value, label);
  const hasPhaseKey = "phaseKey" in value;
  assertExactKeys(
    value,
    hasPhaseKey ? PLAN_TASK_PHASE_KEYS : PLAN_TASK_LEGACY_KEYS,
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
  const task: {
    taskKey: string;
    definitionDigest: ReturnType<typeof decodeTaskDefinitionDigest>;
    dependsOn: string[];
    ordinal: number;
    phaseKey?: string;
  } = {
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
    dependsOn,
    ordinal: value.ordinal,
  };
  if (hasPhaseKey) {
    const phaseKey = inspectTrustedPhaseKey(value.phaseKey);
    if (phaseKey === null) {
      failDecode(`${label}.phaseKey: failed exact phaseKey grammar`);
    }
    task.phaseKey = phaseKey;
  }
  return task;
}

/**
 * Decode and integrity-check a TrustedPlanSnapshot (recomputes planDigest).
 */
export function decodeTrustedPlanSnapshot(
  value: unknown,
  label = "TrustedPlanSnapshot",
): TrustedPlanSnapshot {
  assertObject(value, label);
  const planKeys = [
    "planDigest",
    "sourceRepositoryKey",
    "planSourceRevision",
    "sourcePlanLocator",
    "tasks",
  ];
  if ("verificationAuthority" in value) {
    planKeys.push("verificationAuthority");
  }
  assertExactKeys(value, planKeys, label);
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
  try {
    trustedPlanHasPhaseAuthority(tasks);
  } catch {
    failDecode(
      `${label}.tasks: mixed or invalid phase membership is not allowed`,
    );
  }
  const planBase = {
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    sourceRepositoryKey: value.sourceRepositoryKey,
    planSourceRevision: decodeTreeRevision(
      value.planSourceRevision,
      `${label}.planSourceRevision`,
    ),
    sourcePlanLocator: value.sourcePlanLocator,
    tasks,
  };
  let plan: TrustedPlanSnapshot = planBase;
  if ("verificationAuthority" in value) {
    const authority =
      typeof value.verificationAuthority === "string"
        ? value.verificationAuthority
        : undefined;
    if (!isOrdinaryChecksVerificationAuthority(authority)) {
      failDecode(`${label}.verificationAuthority: unsupported`);
    }
    plan = { ...planBase, verificationAuthority: authority };
  }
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
 * Decode DevelopmentRunInput at Workflow / client structural boundary.
 *
 * Structural/replay-compatible decode may carry historical `1.0.0`.
 * That is not current-start authority: official clients reject 1.0.0 before
 * Temporal start, and native Workflow histories overlay a patched() gate
 * requiring 1.1.0. A fresh `workflow.start` is not replay.
 */
export function decodeDevelopmentRunInput(
  value: unknown,
  label = "DevelopmentRunInput",
): DevelopmentRunInput {
  assertObject(value, label);
  const allowedKeys = [
    "plan",
    "executionBaseRevision",
    "runTaskRequestCorrelationId",
    "orchestrationPolicyVersion",
    "policyVersion",
  ];
  // TA019: `completionBaseline` is present only on the adopt path.
  if ("completionBaseline" in value) {
    allowedKeys.push("completionBaseline");
  }
  // TA026: optional frozen live runtime identity from client freshness proof.
  if ("requiredRuntimeIdentity" in value) {
    allowedKeys.push("requiredRuntimeIdentity");
  }
  if ("resourceBudgetPolicy" in value) {
    allowedKeys.push("resourceBudgetPolicy");
  }
  if ("maxTasksPerRun" in value) {
    allowedKeys.push("maxTasksPerRun");
  }
  if ("maxPhasesPerRun" in value) {
    allowedKeys.push("maxPhasesPerRun");
  }
  assertExactKeys(value, allowedKeys, label);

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
    "schemaVersion",
    "status",
    "commitWorkflowId",
    "authorName",
    "authorEmail",
    "committerName",
    "committerEmail",
    "phaseBoundary",
    "nextPhaseKey",
    "nextTaskKey",
    "completedPhaseKey",
    "currentPhaseKey",
    "phaseKey",
    "resourceBudget",
    "resourceBudgetState",
    "providerInvocationAttempts",
    "totalTokens",
    "tokenAccounting",
    "exhaustedDimensions",
    "accountingStatus",
    "consumed",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }

  if (
    !isReplayCompatibleOrchestrationPolicyVersion(
      value.orchestrationPolicyVersion,
    )
  ) {
    failDecode(
      `${label}.orchestrationPolicyVersion: unsupported (replay-compatible=${REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS.join("|")})`,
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

  const plan = decodeTrustedPlanSnapshot(value.plan, `${label}.plan`);
  const input: DevelopmentRunInput = {
    plan,
    executionBaseRevision: decodeTreeRevision(
      value.executionBaseRevision,
      `${label}.executionBaseRevision`,
    ),
    runTaskRequestCorrelationId: value.runTaskRequestCorrelationId,
    orchestrationPolicyVersion: value.orchestrationPolicyVersion,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
  };
  let withOptional: DevelopmentRunInput = input;
  if ("completionBaseline" in value) {
    withOptional = {
      ...withOptional,
      completionBaseline: decodeOptionalCompletionBaseline(
        value.completionBaseline,
        `${label}.completionBaseline`,
        plan,
      ),
    };
  }
  if ("requiredRuntimeIdentity" in value) {
    if (!isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)) {
      failDecode(
        `${label}.requiredRuntimeIdentity: must be canonical development-runtime-identity/1 digest`,
      );
    }
    withOptional = {
      ...withOptional,
      requiredRuntimeIdentity: value.requiredRuntimeIdentity,
    };
  }
  if ("resourceBudgetPolicy" in value) {
    withOptional = {
      ...withOptional,
      resourceBudgetPolicy:
        value.resourceBudgetPolicy === null
          ? null
          : decodeCampaignResourceBudgetPolicy(
              value.resourceBudgetPolicy,
              `${label}.resourceBudgetPolicy`,
            ),
    };
  }
  if ("maxTasksPerRun" in value) {
    try {
      withOptional = {
        ...withOptional,
        maxTasksPerRun: createCampaignTaskBatch(value.maxTasksPerRun)
          .maxTasksPerRun,
      };
    } catch (error) {
      failDecode(
        `${label}.maxTasksPerRun: ${error instanceof Error ? error.message : "invalid"}`,
      );
    }
  }
  if ("maxPhasesPerRun" in value) {
    try {
      withOptional = { ...withOptional, maxPhasesPerRun: createCampaignPhaseWindow(value.maxPhasesPerRun).maxPhasesPerRun };
    } catch (error) {
      failDecode(`${label}.maxPhasesPerRun: ${error instanceof Error ? error.message : "invalid"}`);
    }
  }
  return withOptional;
}

/**
 * Decode canonical TrustedTaskCompletion (exact keys; no commitRunId/time).
 */
export function decodeTrustedTaskCompletion(
  value: unknown,
  label = "TrustedTaskCompletion",
): TrustedTaskCompletion {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "planDigest",
      "taskKey",
      "definitionDigest",
      "acceptedRevision",
      "committedRevision",
      "sourceRunTaskWorkflowId",
      "sourceRunTaskFirstExecutionRunId",
      "commitWorkflowId",
    ],
    label,
  );
  for (const banned of [
    "commitRunId",
    "completedAtUtc",
    "runId",
    "currentRunId",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden non-authority field ${banned}`);
    }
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
  if (typeof value.commitWorkflowId !== "string") {
    failDecode(`${label}.commitWorkflowId: must be string`);
  }
  const expectedCommitId = buildCommitWorkflowId(
    value.sourceRunTaskFirstExecutionRunId,
  );
  if (value.commitWorkflowId !== expectedCommitId) {
    failDecode(
      `${label}.commitWorkflowId: must equal buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId)`,
    );
  }
  return {
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    taskKey: value.taskKey,
    definitionDigest: decodeTaskDefinitionDigest(
      value.definitionDigest,
      `${label}.definitionDigest`,
    ),
    acceptedRevision: decodeTreeRevision(
      value.acceptedRevision,
      `${label}.acceptedRevision`,
    ),
    committedRevision: decodeTreeRevision(
      value.committedRevision,
      `${label}.committedRevision`,
    ),
    sourceRunTaskWorkflowId: value.sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId: value.sourceRunTaskFirstExecutionRunId,
    commitWorkflowId: value.commitWorkflowId,
  };
}

/**
 * Decode Continue-As-New checkpoint. Rejects external-start / initial shapes.
 *
 * v1/v2: pre-TA026 (no requiredRuntimeIdentity — replay-compatible absence).
 * v3: TA026 — requiredRuntimeIdentity MUST be present and canonical; never
 * silently synthesized as null.
 */
export function decodeDevelopmentRunCheckpoint(
  value: unknown,
  label = "DevelopmentRunCheckpoint",
): DevelopmentRunCheckpoint {
  assertObject(value, label);
  const isV2 =
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2;
  const isV3 =
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3;
  const isV4 =
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4;
  const isV5 =
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5;
  const isV6 =
    value.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6;
  assertExactKeys(
    value,
    isV6 || isV5
      ? [
          "schemaVersion",
          "plan",
          "completed",
          "completionBaseline",
          "executionBaseRevision",
          "orchestrationPolicyVersion",
          "policyVersion",
          "status",
          "requiredRuntimeIdentity",
          "resourceBudget",
          "taskBatch",
          ...(isV6 ? ["phaseWindow"] : []),
        ]
      : isV4
      ? [
          "schemaVersion",
          "plan",
          "completed",
          "completionBaseline",
          "executionBaseRevision",
          "orchestrationPolicyVersion",
          "policyVersion",
          "status",
          "requiredRuntimeIdentity",
          "resourceBudget",
        ]
      : isV3
      ? [
          "schemaVersion",
          "plan",
          "completed",
          "completionBaseline",
          "executionBaseRevision",
          "orchestrationPolicyVersion",
          "policyVersion",
          "status",
          "requiredRuntimeIdentity",
        ]
      : isV2
        ? [
            "schemaVersion",
            "plan",
            "completed",
            "completionBaseline",
            "executionBaseRevision",
            "orchestrationPolicyVersion",
            "policyVersion",
            "status",
          ]
        : [
            "schemaVersion",
            "plan",
            "completed",
            "executionBaseRevision",
            "orchestrationPolicyVersion",
            "policyVersion",
            "status",
          ],
    label,
  );
  for (const banned of [
    "runTaskRequestCorrelationId",
    "taskKey",
    "activeTaskKey",
    "acceptedRevision",
    "targetRef",
    "commitMessage",
    "planId",
    "phaseBoundary",
    "nextPhaseKey",
    "nextTaskKey",
    "completedPhaseKey",
    "currentPhaseKey",
    "consumed",
    "providerInvocationAttempts",
    "totalTokens",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  if (
    value.schemaVersion !== DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION &&
    !isV2 &&
    !isV3 &&
    !isV4 &&
    !isV6 && !isV5
  ) {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (value.status !== "running") {
    failDecode(`${label}.status: must be running`);
  }
  if (
    !isReplayCompatibleOrchestrationPolicyVersion(
      value.orchestrationPolicyVersion,
    )
  ) {
    failDecode(`${label}.orchestrationPolicyVersion: unsupported`);
  }
  if (value.policyVersion !== SUPPORTED_AGENT_POLICY_VERSION) {
    failDecode(`${label}.policyVersion: unsupported`);
  }
  if (!Array.isArray(value.completed)) {
    failDecode(`${label}.completed: must be array`);
  }
  const plan = decodeTrustedPlanSnapshot(value.plan, `${label}.plan`);
  const completed = value.completed.map((entry, i) =>
    decodeTrustedTaskCompletion(entry, `${label}.completed[${i}]`),
  );
  for (const completion of completed) {
    try {
      assertSourceRunTaskWorkflowIdForPlan({
        sourceRunTaskWorkflowId: completion.sourceRunTaskWorkflowId,
        repositoryKey: plan.sourceRepositoryKey,
        taskKey: completion.taskKey,
        planDigest: plan.planDigest,
      });
    } catch {
      failDecode(
        `${label}: sourceRunTaskWorkflowId must be canonical for repository/task`,
      );
    }
  }
  const executionBaseRevision = decodeTreeRevision(
    value.executionBaseRevision,
    `${label}.executionBaseRevision`,
  );
  const orchestrationPolicyVersion = value.orchestrationPolicyVersion;
  let checkpoint: DevelopmentRunCheckpoint;
  if (isV6 || isV5) {
    if (!isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)) {
      failDecode(
        `${label}.requiredRuntimeIdentity: must be canonical development-runtime-identity/1 digest (TA026 authority cannot be erased)`,
      );
    }
    if (value.taskBatch !== null) {
      try { assertCampaignTaskBatchState(value.taskBatch, `${label}.taskBatch`); }
      catch (error) { failDecode(`${label}.taskBatch: ${error instanceof Error ? error.message : "invalid"}`); }
    }
    if (isV6) {
      try { assertCampaignPhaseWindowState(value.phaseWindow, `${label}.phaseWindow`); }
      catch (error) { failDecode(`${label}.phaseWindow: ${error instanceof Error ? error.message : "invalid"}`); }
    }
    checkpoint = isV6 ? {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6,
      plan,
      completed,
      completionBaseline: decodeOptionalCompletionBaseline(
        value.completionBaseline,
        `${label}.completionBaseline`,
        plan,
      ),
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
      requiredRuntimeIdentity: value.requiredRuntimeIdentity,
      resourceBudget:
        value.resourceBudget === null
          ? null
          : decodeCampaignResourceBudgetState(
              value.resourceBudget,
              `${label}.resourceBudget`,
            ),
      taskBatch: value.taskBatch!,
      phaseWindow: value.phaseWindow as import("../contracts/campaign-phase-window.js").CampaignPhaseWindowStateV1,
    } : {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5,
      plan,
      completed,
      completionBaseline: decodeOptionalCompletionBaseline(value.completionBaseline, `${label}.completionBaseline`, plan),
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
      requiredRuntimeIdentity: value.requiredRuntimeIdentity,
      resourceBudget: value.resourceBudget === null ? null : decodeCampaignResourceBudgetState(value.resourceBudget, `${label}.resourceBudget`),
      taskBatch: value.taskBatch!,
    };
  } else if (isV4) {
    if (!isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)) {
      failDecode(
        `${label}.requiredRuntimeIdentity: must be canonical development-runtime-identity/1 digest (TA026 authority cannot be erased)`,
      );
    }
    checkpoint = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
      plan,
      completed,
      completionBaseline: decodeOptionalCompletionBaseline(
        value.completionBaseline,
        `${label}.completionBaseline`,
        plan,
      ),
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
      requiredRuntimeIdentity: value.requiredRuntimeIdentity,
      resourceBudget:
        value.resourceBudget === null
          ? null
          : decodeCampaignResourceBudgetState(
              value.resourceBudget,
              `${label}.resourceBudget`,
            ),
    };
  } else if (isV3) {
    if (!isDevelopmentRuntimeIdentityDigest(value.requiredRuntimeIdentity)) {
      failDecode(
        `${label}.requiredRuntimeIdentity: must be canonical development-runtime-identity/1 digest (TA026 authority cannot be erased)`,
      );
    }
    checkpoint = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
      plan,
      completed,
      completionBaseline: decodeOptionalCompletionBaseline(
        value.completionBaseline,
        `${label}.completionBaseline`,
        plan,
      ),
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
      requiredRuntimeIdentity: value.requiredRuntimeIdentity,
    };
  } else if (isV2) {
    checkpoint = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
      plan,
      completed,
      completionBaseline: decodeOptionalCompletionBaseline(
        value.completionBaseline,
        `${label}.completionBaseline`,
        plan,
      ),
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
    };
  } else {
    checkpoint = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
      plan,
      completed,
      executionBaseRevision,
      orchestrationPolicyVersion,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
      status: "running",
    };
  }
  try {
    assertDevelopmentRunCheckpoint(checkpoint);
  } catch (error) {
    failDecode(
      `${label}: ${error instanceof Error ? error.message : "checkpoint invalid"}`,
    );
  }
  return checkpoint;
}

const DEVELOPMENT_RUN_STAGES = new Set([
  "STARTED",
  "PLAN_VERIFIED",
  "TASK_SELECTED",
  "DEFINITION_PROVING",
  "TASK_RUNNING",
  "COMMIT_RUNNING",
  "TASK_COMPLETED",
  "PAUSED",
]);

const DEVELOPMENT_RUN_PAUSE_REASONS = new Set<DevelopmentRunPauseReason>([
  "operator_requested",
  "run_task_blocked",
  "run_task_failed_retryable",
  "after_commit_before_next",
  "checkout_synchronization_required",
  "phase_boundary",
  "task_count_limit",
  "resource_accounting_unproven",
  "resource_budget_exhausted",
  "resource_budget_threshold_reached",
]);

/** TA019 status fields; absent on pre-TA019 Workflow code (replay). */
const DEVELOPMENT_RUN_STATUS_TA019_KEYS = [
  "campaignStatus",
  "baselineCompletedCount",
  "autonomousCompletedCount",
  "pauseReason",
  "resumeAllowed",
] as const;

/** TA028 bounded phase-edge context; absent on pre-TA028 query payloads. */
const DEVELOPMENT_RUN_STATUS_PHASE_BOUNDARY_KEY = "phaseBoundary" as const;

/** TA030 resource budget; absent on pre-TA030 query payloads. */
const DEVELOPMENT_RUN_STATUS_RESOURCE_BUDGET_KEY = "resourceBudget" as const;
const DEVELOPMENT_RUN_STATUS_TASK_BATCH_KEY = "taskBatch" as const;

function decodePhaseBoundary(
  value: unknown,
  label: string,
): DevelopmentRunPhaseBoundary {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["completedPhaseKey", "nextPhaseKey", "nextTaskKey"],
    label,
  );
  const completedPhaseKey = inspectTrustedPhaseKey(value.completedPhaseKey);
  if (completedPhaseKey === null) {
    failDecode(`${label}.completedPhaseKey: failed exact phaseKey grammar`);
  }
  const nextPhaseKey = inspectTrustedPhaseKey(value.nextPhaseKey);
  if (nextPhaseKey === null) {
    failDecode(`${label}.nextPhaseKey: failed exact phaseKey grammar`);
  }
  if (typeof value.nextTaskKey !== "string") {
    failDecode(`${label}.nextTaskKey: must be string`);
  }
  assertValidTaskKey(value.nextTaskKey);
  if (completedPhaseKey === nextPhaseKey) {
    failDecode(
      `${label}: completedPhaseKey and nextPhaseKey must differ at a phase boundary`,
    );
  }
  return {
    completedPhaseKey,
    nextPhaseKey,
    nextTaskKey: value.nextTaskKey,
  };
}

/**
 * Decode the open-run status query.
 *
 * Accepts both shapes: the TA016/TA017 status emitted by unpatched Workflow
 * code during replay of old histories, and the TA019-extended status. Missing
 * TA019 fields default to a running, baseline-empty, non-resumable campaign.
 */
export function decodeDevelopmentRunStatus(
  value: unknown,
  label = "DevelopmentRunStatus",
): DevelopmentRunStatus {
  assertObject(value, label);
  const baseKeys = [
    "stage",
    "planDigest",
    ...("sourcePlanLocator" in value ? ["sourcePlanLocator"] : []),
    "activeTaskKey",
    "sourceRunTaskWorkflowId",
    "sourceRunTaskFirstExecutionRunId",
    "completedCount",
    "executionBaseRevision",
    "commitWorkflowId",
  ];
  const presentTa019 = DEVELOPMENT_RUN_STATUS_TA019_KEYS.filter(
    (key) => key in value,
  );
  if (
    presentTa019.length !== 0 &&
    presentTa019.length !== DEVELOPMENT_RUN_STATUS_TA019_KEYS.length
  ) {
    failDecode(
      `${label}: TA019 status fields must be present as a complete set`,
    );
  }
  const hasTa019 = presentTa019.length === DEVELOPMENT_RUN_STATUS_TA019_KEYS.length;
  const hasPhaseBoundaryField =
    DEVELOPMENT_RUN_STATUS_PHASE_BOUNDARY_KEY in value;
  const hasResourceBudgetField =
    DEVELOPMENT_RUN_STATUS_RESOURCE_BUDGET_KEY in value;
  const hasTaskBatchField = DEVELOPMENT_RUN_STATUS_TASK_BATCH_KEY in value;
  if (hasPhaseBoundaryField && !hasTa019) {
    failDecode(
      `${label}: phaseBoundary requires TA019 status fields`,
    );
  }
  if (hasResourceBudgetField && !hasTa019) {
    failDecode(
      `${label}: resourceBudget requires TA019 status fields`,
    );
  }
  if (hasTaskBatchField && !hasTa019) {
    failDecode(`${label}: taskBatch requires TA019 status fields`);
  }
  const statusKeys = hasTa019
    ? [
        ...baseKeys,
        ...DEVELOPMENT_RUN_STATUS_TA019_KEYS,
        ...(hasPhaseBoundaryField
          ? [DEVELOPMENT_RUN_STATUS_PHASE_BOUNDARY_KEY]
          : []),
        ...(hasResourceBudgetField
          ? [DEVELOPMENT_RUN_STATUS_RESOURCE_BUDGET_KEY]
          : []),
        ...(hasTaskBatchField ? [DEVELOPMENT_RUN_STATUS_TASK_BATCH_KEY] : []),
      ]
    : baseKeys;
  assertExactKeys(value, statusKeys, label);
  const sourcePlanLocator = value.sourcePlanLocator;
  if ("sourcePlanLocator" in value && (typeof sourcePlanLocator !== "string" || sourcePlanLocator.length === 0)) {
    failDecode(`${label}.sourcePlanLocator: must be a non-empty string`);
  }
  if (typeof value.stage !== "string" || !DEVELOPMENT_RUN_STAGES.has(value.stage)) {
    failDecode(`${label}.stage: unknown`);
  }
  if (!hasTa019 && value.stage === "PAUSED") {
    failDecode(`${label}.stage: PAUSED requires TA019 status fields`);
  }
  if (
    typeof value.completedCount !== "number" ||
    !Number.isInteger(value.completedCount) ||
    value.completedCount < 0
  ) {
    failDecode(`${label}.completedCount: must be non-negative integer`);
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
  const commitWorkflowId =
    value.commitWorkflowId === null
      ? null
      : (() => {
          if (typeof value.commitWorkflowId !== "string") {
            failDecode(`${label}.commitWorkflowId: must be string or null`);
          }
          return value.commitWorkflowId;
        })();

  let campaignStatus: DevelopmentRunCampaignStatus = "running";
  let baselineCompletedCount = 0;
  let autonomousCompletedCount = value.completedCount;
  let pauseReason: DevelopmentRunPauseReason | null = null;
  let resumeAllowed = false;

  if (hasTa019) {
    if (value.campaignStatus !== "running" && value.campaignStatus !== "paused") {
      failDecode(`${label}.campaignStatus: must be running or paused`);
    }
    campaignStatus = value.campaignStatus;
    if (
      typeof value.baselineCompletedCount !== "number" ||
      !Number.isInteger(value.baselineCompletedCount) ||
      value.baselineCompletedCount < 0
    ) {
      failDecode(`${label}.baselineCompletedCount: must be non-negative integer`);
    }
    baselineCompletedCount = value.baselineCompletedCount;
    if (
      typeof value.autonomousCompletedCount !== "number" ||
      !Number.isInteger(value.autonomousCompletedCount) ||
      value.autonomousCompletedCount < 0
    ) {
      failDecode(
        `${label}.autonomousCompletedCount: must be non-negative integer`,
      );
    }
    if (value.autonomousCompletedCount !== value.completedCount) {
      failDecode(
        `${label}.autonomousCompletedCount: must equal completedCount`,
      );
    }
    autonomousCompletedCount = value.autonomousCompletedCount;
    if (value.pauseReason !== null) {
      if (
        typeof value.pauseReason !== "string" ||
        !DEVELOPMENT_RUN_PAUSE_REASONS.has(
          value.pauseReason as DevelopmentRunPauseReason,
        )
      ) {
        failDecode(`${label}.pauseReason: unknown`);
      }
      pauseReason = value.pauseReason as DevelopmentRunPauseReason;
    }
    if (typeof value.resumeAllowed !== "boolean") {
      failDecode(`${label}.resumeAllowed: must be boolean`);
    }
    resumeAllowed = value.resumeAllowed;
    if (campaignStatus === "paused" && pauseReason === null) {
      failDecode(`${label}.pauseReason: required while campaignStatus=paused`);
    }
    if (campaignStatus === "running" && pauseReason !== null) {
      failDecode(`${label}.pauseReason: must be null while campaignStatus=running`);
    }
  }

  let phaseBoundary: DevelopmentRunPhaseBoundary | null = null;
  if (hasPhaseBoundaryField) {
    if (value.phaseBoundary === null) {
      phaseBoundary = null;
    } else {
      phaseBoundary = decodePhaseBoundary(
        value.phaseBoundary,
        `${label}.phaseBoundary`,
      );
    }
  }
  if (pauseReason === "phase_boundary") {
    if (phaseBoundary === null) {
      failDecode(
        `${label}.phaseBoundary: required while pauseReason=phase_boundary`,
      );
    }
    if (activeTaskKey !== null) {
      failDecode(
        `${label}.activeTaskKey: must be null while pauseReason=phase_boundary`,
      );
    }
  } else if (phaseBoundary !== null) {
    failDecode(
      `${label}.phaseBoundary: must be null unless pauseReason=phase_boundary`,
    );
  }
  if (pauseReason === "task_count_limit" && activeTaskKey !== null) {
    failDecode(
      `${label}.activeTaskKey: must be null while pauseReason=task_count_limit`,
    );
  }

  if (
    (pauseReason === "resource_budget_exhausted" ||
      pauseReason === "resource_accounting_unproven" ||
      pauseReason === "resource_budget_threshold_reached") &&
    activeTaskKey !== null
  ) {
    failDecode(
      `${label}.activeTaskKey: must be null while pauseReason=${pauseReason}`,
    );
  }
  if (
    pauseReason === "resource_accounting_unproven" &&
    resumeAllowed
  ) {
    failDecode(
      `${label}.resumeAllowed: must be false while pauseReason=resource_accounting_unproven`,
    );
  }

  let resourceBudget: DevelopmentRunStatus["resourceBudget"] = null;
  if (hasResourceBudgetField) {
    resourceBudget =
      value.resourceBudget === null
        ? null
        : decodeDevelopmentRunResourceBudgetStatus(
            value.resourceBudget,
            `${label}.resourceBudget`,
          );
  }
  let taskBatch: DevelopmentRunStatus["taskBatch"] = null;
  if (hasTaskBatchField && value.taskBatch !== null) {
    try {
      assertDevelopmentRunTaskBatchStatus(value.taskBatch, `${label}.taskBatch`);
    } catch (error) {
      failDecode(
        `${label}.taskBatch: ${error instanceof Error ? error.message : "invalid"}`,
      );
    }
    taskBatch = value.taskBatch;
  }
  if (pauseReason === "task_count_limit") {
    if (taskBatch === null || taskBatch.remainingInRun !== 0) {
      failDecode(
        `${label}.taskBatch: exhausted batch required while pauseReason=task_count_limit`,
      );
    }
  }

  return {
    stage: value.stage as DevelopmentRunStatus["stage"],
    planDigest: decodeTaskPlanDigest(value.planDigest, `${label}.planDigest`),
    ...(typeof sourcePlanLocator === "string" ? { sourcePlanLocator } : {}),
    activeTaskKey,
    sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId,
    completedCount: value.completedCount,
    executionBaseRevision: decodeTreeRevision(
      value.executionBaseRevision,
      `${label}.executionBaseRevision`,
    ),
    commitWorkflowId,
    campaignStatus,
    baselineCompletedCount,
    autonomousCompletedCount,
    pauseReason,
    resumeAllowed,
    phaseBoundary,
    resourceBudget,
    taskBatch,
  };
}

const SUPERVISOR_FAILURE_KINDS = new Set<DevelopmentRunSupervisorFailureKind>([
  "no_eligible_task",
  "definition_proof_failed",
  "child_start_failed",
  "child_result_invalid",
  "child_identity_mismatch",
  "campaign_invariant_failed",
  "commit_child_start_failed",
  "commit_result_invalid",
  "commit_identity_mismatch",
  "continuation_rejected",
  "checkpoint_invalid",
  "none_eligible_partial",
  "campaign_payload_capacity_exceeded",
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

  if (value.outcome === "completed") {
    const completedKeys = [
      "schemaVersion",
      "outcome",
      "planDigest",
      "sourceRepositoryKey",
      "planSourceRevision",
      "sourcePlanLocator",
      "executionBaseRevision",
      "completed",
    ];
    if ("completionBaseline" in value) {
      completedKeys.push("completionBaseline");
    }
    assertExactKeys(value, completedKeys, label);
    if (typeof value.sourceRepositoryKey !== "string") {
      failDecode(`${label}.sourceRepositoryKey: must be string`);
    }
    assertValidRepositoryKey(value.sourceRepositoryKey);
    if (typeof value.sourcePlanLocator !== "string") {
      failDecode(`${label}.sourcePlanLocator: must be string`);
    }
    if (!Array.isArray(value.completed)) {
      failDecode(`${label}.completed: must be array`);
    }
    const completed = value.completed.map((entry, i) =>
      decodeTrustedTaskCompletion(entry, `${label}.completed[${i}]`),
    );
    const result: DevelopmentRunCampaignCompletedResult = {
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "completed",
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
      completed,
      ...("completionBaseline" in value
        ? {
            completionBaseline: decodeOptionalCompletionBaseline(
              value.completionBaseline,
              `${label}.completionBaseline`,
            ),
          }
        : {}),
    };
    return result;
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
    if (value.kind === "after_commit") {
      const afterCommitKeys = [
        "schemaVersion",
        "outcome",
        "kind",
        "planDigest",
        "sourceRepositoryKey",
        "planSourceRevision",
        "sourcePlanLocator",
        "executionBaseRevision",
        "completed",
      ];
      if ("completionBaseline" in value) {
        afterCommitKeys.push("completionBaseline");
      }
      assertExactKeys(value, afterCommitKeys, label);
      if (typeof value.sourceRepositoryKey !== "string") {
        failDecode(`${label}.sourceRepositoryKey: must be string`);
      }
      assertValidRepositoryKey(value.sourceRepositoryKey);
      if (typeof value.sourcePlanLocator !== "string") {
        failDecode(`${label}.sourcePlanLocator: must be string`);
      }
      if (!Array.isArray(value.completed) || value.completed.length === 0) {
        failDecode(`${label}.completed: must be non-empty array`);
      }
      const completed = value.completed.map((entry, i) =>
        decodeTrustedTaskCompletion(entry, `${label}.completed[${i}]`),
      );
      const result: DevelopmentRunCancelledAfterCommitResult = {
        schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
        outcome: "cancelled",
        kind: "after_commit",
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
        completed,
        ...("completionBaseline" in value
          ? {
              completionBaseline: decodeOptionalCompletionBaseline(
                value.completionBaseline,
                `${label}.completionBaseline`,
              ),
            }
          : {}),
      };
      return result;
    }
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
    if (value.kind === "commit") {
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
          "commitWorkflowId",
          "commitResult",
        ],
        label,
      );
      const identity = decodeAuthorityIdentityFields(value, label);
      if (typeof value.commitWorkflowId !== "string") {
        failDecode(`${label}.commitWorkflowId: must be string`);
      }
      const expectedCommitWorkflowId = buildCommitWorkflowId(
        identity.sourceRunTaskFirstExecutionRunId,
      );
      if (value.commitWorkflowId !== expectedCommitWorkflowId) {
        failDecode(
          `${label}.commitWorkflowId: must equal buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId)`,
        );
      }
      const commitResult = decodeCommitFailedResult(
        value.commitResult,
        `${label}.commitResult`,
      );
      if (commitResult.sourceWorkflowId !== identity.sourceRunTaskWorkflowId) {
        failDecode(
          `${label}.commitResult.sourceWorkflowId: must equal sourceRunTaskWorkflowId`,
        );
      }
      if (
        commitResult.sourceFirstExecutionRunId !==
        identity.sourceRunTaskFirstExecutionRunId
      ) {
        failDecode(
          `${label}.commitResult.sourceFirstExecutionRunId: must equal sourceRunTaskFirstExecutionRunId`,
        );
      }
      if (
        commitResult.taskKey !== undefined &&
        commitResult.taskKey !== identity.taskKey
      ) {
        failDecode(
          `${label}.commitResult.taskKey: when present must equal outer taskKey`,
        );
      }
      const result: DevelopmentRunCommitFailedResult = {
        schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
        outcome: "failed",
        kind: "commit",
        ...identity,
        commitWorkflowId: value.commitWorkflowId,
        commitResult,
      };
      return result;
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
        "commitWorkflowId",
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
      const commitWf = decodeOptionalString(
        value.commitWorkflowId,
        `${label}.commitWorkflowId`,
      );
      if (commitWf !== undefined) {
        (result as { commitWorkflowId?: string }).commitWorkflowId = commitWf;
      }
      return result;
    }
    failDecode(`${label}.kind: unknown failed kind`);
  }

  failDecode(`${label}.outcome: unknown`);
}
