import type { PrepareReviewSnapshotInput } from "../contracts/review.js";
import type {
  CaptureTaskContinuationInput,
  CleanupCancellationSnapshotAuthorizationsInput,
  CleanupWorkspaceInput,
  MeasureWorkspaceRevisionInput,
  PrepareWorkspaceInput,
  RestoreTaskContinuationInput,
  WorkspaceRevisionMeasurementPayloadV1,
} from "../contracts/workspace.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import type { WorkspaceRevisionMeasurement } from "../contracts/sources.js";
import type { ReviewSnapshotRef } from "../contracts/review.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import {
  decodeArtifactBinding,
  decodeExactArtifactBinding,
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
  decodeWorkspaceRef,
} from "./artifacts.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeReviewSnapshotRef, decodeSnapshotObjectRef } from "./review.js";
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";

function trackingAuthority(value: Record<string, unknown>, label: string) {
  if (!("taskDefinitionAuthority" in value)) return {};
  const authority = decodeTrustedTaskExecutionAuthority(value.taskDefinitionAuthority);
  if (authority.taskKey !== value.taskKey ||
      ("repositoryKey" in value && authority.sourceRepositoryKey !== value.repositoryKey)) {
    failDecode(`${label}: completion authority identity mismatch`);
  }
  return { taskDefinitionAuthority: authority };
}

export function decodeCaptureTaskContinuationInput(value: unknown): CaptureTaskContinuationInput {
  const label = "CaptureTaskContinuationInput";
  assertObject(value, label);
  assertExactKeys(value, ["workspaceRef", "executionScopeKey", "requestCorrelationId", "checkpointId"], label);
  if (typeof value.requestCorrelationId !== "string") failDecode(`${label}.requestCorrelationId: invalid`);
  assertValidUuidV4(value.requestCorrelationId);
  if (value.checkpointId !== "post-executor" && value.checkpointId !== "terminal") {
    failDecode(`${label}.checkpointId: invalid`);
  }
  return {
    workspaceRef: decodeNormativeWorkspaceRef(value.workspaceRef),
    executionScopeKey: decodeExecutionScopeKey(value.executionScopeKey),
    requestCorrelationId: value.requestCorrelationId,
    checkpointId: value.checkpointId,
  };
}

export function decodeRestoreTaskContinuationInput(value: unknown): RestoreTaskContinuationInput {
  const label = "RestoreTaskContinuationInput";
  assertObject(value, label);
  assertExactKeys(value, ["workspaceRef", "executionScopeKey", "requestCorrelationId", "sourceBaseRevision", "snapshot"], label);
  if (typeof value.requestCorrelationId !== "string") failDecode(`${label}.requestCorrelationId: invalid`);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeNormativeWorkspaceRef(value.workspaceRef),
    executionScopeKey: decodeExecutionScopeKey(value.executionScopeKey),
    requestCorrelationId: value.requestCorrelationId,
    sourceBaseRevision: decodeTreeRevision(value.sourceBaseRevision),
    snapshot: decodeSnapshotObjectRef(value.snapshot),
  };
}
import { decodeTreeRevision } from "./stages.js";

function decodeLogicalAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative safe integer`);
  }
  return value;
}

/**
 * TA007 strict WorkspaceRevisionMeasurement decoder (exact fields + key grammar).
 * Does not weaken the Activity/cache boundary when older TA004 helpers are looser.
 */
export function decodeStrictWorkspaceRevisionMeasurement(
  value: unknown,
  label = "WorkspaceRevisionMeasurement",
): WorkspaceRevisionMeasurement {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "measurement",
      "workspaceRef",
      "treeRevision",
      "executionScopeKey",
      "taskKey",
      "requestCorrelationId",
      "logicalImplementationAttempt",
    ],
    label,
  );
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    measurement: decodeExactArtifactBinding(
      value.measurement,
      `${label}.measurement`,
    ),
    workspaceRef: decodeNormativeWorkspaceRef(
      value.workspaceRef,
      `${label}.workspaceRef`,
    ),
    treeRevision: decodeTreeRevision(value.treeRevision, `${label}.treeRevision`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
  };
}

export function decodeWorkspaceRevisionMeasurementPayloadV1(
  value: unknown,
  label = "WorkspaceRevisionMeasurementPayloadV1",
): WorkspaceRevisionMeasurementPayloadV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "workspaceRef",
      "treeRevision",
      "executionScopeKey",
      "taskKey",
      "requestCorrelationId",
      "logicalImplementationAttempt",
    ],
    label,
  );
  if (value.schemaVersion !== "workspace-revision-measurement/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    schemaVersion: "workspace-revision-measurement/1",
    workspaceRef: decodeNormativeWorkspaceRef(
      value.workspaceRef,
      `${label}.workspaceRef`,
    ),
    treeRevision: decodeTreeRevision(value.treeRevision, `${label}.treeRevision`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
  };
}

function decodeBaseRevision(value: unknown, label: string): string {
  // baseRevision is a Git commit id (same hex grammar as TreeRevision tokens).
  return decodeTreeRevision(value, label);
}

export function decodePrepareWorkspaceInput(
  value: unknown,
  label = "PrepareWorkspaceInput",
): PrepareWorkspaceInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "repositoryKey",
      ...("taskDefinitionAuthority" in value ? ["taskDefinitionAuthority"] : []),
      "baseRevision",
      "executionScopeKey",
      "taskKey",
      "requestCorrelationId",
    ],
    label,
  );
  if (typeof value.repositoryKey !== "string") {
    failDecode(`${label}.repositoryKey: must be string`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidRepositoryKey(value.repositoryKey);
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    repositoryKey: value.repositoryKey,
    ...trackingAuthority(value, label),
    baseRevision: decodeBaseRevision(value.baseRevision, `${label}.baseRevision`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
  };
}

export function decodeMeasureWorkspaceRevisionInput(
  value: unknown,
  label = "MeasureWorkspaceRevisionInput",
): MeasureWorkspaceRevisionInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "workspaceRef",
      ...("taskDefinitionAuthority" in value ? ["taskDefinitionAuthority"] : []),
      "executionScopeKey",
      "taskKey",
      "requestCorrelationId",
      "logicalImplementationAttempt",
    ],
    label,
  );
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeWorkspaceRef(value.workspaceRef, `${label}.workspaceRef`),
    ...trackingAuthority(value, label),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
  };
}

export function decodePrepareReviewSnapshotInput(
  value: unknown,
  label = "PrepareReviewSnapshotInput",
): PrepareReviewSnapshotInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "workspaceRef",
      "treeRevision",
      "implementationReport",
      "executionScopeKey",
      "taskKey",
      "requestCorrelationId",
      "logicalReviewAttempt",
    ],
    label,
  );
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeWorkspaceRef(value.workspaceRef, `${label}.workspaceRef`),
    treeRevision: decodeTreeRevision(
      value.treeRevision,
      `${label}.treeRevision`,
    ),
    implementationReport: decodeArtifactBinding(
      value.implementationReport,
      `${label}.implementationReport`,
    ),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalReviewAttempt: decodeLogicalAttempt(
      value.logicalReviewAttempt,
      `${label}.logicalReviewAttempt`,
    ),
  };
}

export function decodeCleanupWorkspaceInput(
  value: unknown,
  label = "CleanupWorkspaceInput",
): CleanupWorkspaceInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["workspaceRef", "executionScopeKey", "requestCorrelationId"],
    label,
  );
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeWorkspaceRef(value.workspaceRef, `${label}.workspaceRef`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    requestCorrelationId: value.requestCorrelationId,
  };
}

export function decodeCleanupCancellationSnapshotAuthorizationsInput(
  value: unknown,
  label = "CleanupCancellationSnapshotAuthorizationsInput",
): CleanupCancellationSnapshotAuthorizationsInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["executionScopeKey", "requestCorrelationId"],
    label,
  );
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidUuidV4(value.requestCorrelationId);
  return {
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    requestCorrelationId: value.requestCorrelationId,
  };
}

export function decodeCachedWorkspaceRef(
  value: unknown,
  label = "cached prepareWorkspace output",
): WorkspaceRef {
  return decodeNormativeWorkspaceRef(value, label);
}

export function decodeCachedWorkspaceRevisionMeasurement(
  value: unknown,
  label = "cached measureWorkspaceRevision output",
): WorkspaceRevisionMeasurement {
  return decodeStrictWorkspaceRevisionMeasurement(value, label);
}

export function decodeCachedReviewSnapshotRef(
  value: unknown,
  label = "cached prepareReviewSnapshot output",
): ReviewSnapshotRef {
  return decodeReviewSnapshotRef(value, label);
}

export function decodeCachedCleanupOutput(
  value: unknown,
  label = "cached cleanupWorkspace output",
): { cleaned: true } {
  assertObject(value, label);
  assertExactKeys(value, ["cleaned"], label);
  if (value.cleaned !== true) {
    failDecode(`${label}.cleaned: must be true`);
  }
  return { cleaned: true };
}

export function decodeCachedCancellationSnapshotCleanupOutput(
  value: unknown,
  label = "cached cleanupCancellationSnapshotAuthorizations output",
): { cleaned: true } {
  return decodeCachedCleanupOutput(value, label);
}
