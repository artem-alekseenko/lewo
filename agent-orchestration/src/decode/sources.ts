import type {
  BlockedExternalValidationImplementationSource,
  ExecutorBlockedImplementationSource,
  ImplementationSourceProvenance,
  PassedValidationImplementationSource,
  WorkspaceRevisionMeasurement,
} from "../contracts/sources.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
  decodeWorkspaceRef,
} from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";

function decodeLogicalAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    value < 0 ||
    !Number.isFinite(value)
  ) {
    failDecode(`${label}: must be a non-negative integer`);
  }
  return value;
}

export function decodeWorkspaceRevisionMeasurement(
  value: unknown,
  label = "WorkspaceRevisionMeasurement",
): WorkspaceRevisionMeasurement {
  assertObject(value, label);
  return {
    measurement: decodeArtifactBinding(
      value.measurement,
      `${label}.measurement`,
    ),
    workspaceRef: decodeWorkspaceRef(value.workspaceRef, `${label}.workspaceRef`),
    treeRevision: decodeTreeRevision(value.treeRevision, `${label}.treeRevision`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey:
      typeof value.taskKey === "string"
        ? value.taskKey
        : failDecode(`${label}.taskKey: must be string`),
    requestCorrelationId:
      typeof value.requestCorrelationId === "string"
        ? value.requestCorrelationId
        : failDecode(`${label}.requestCorrelationId: must be string`),
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
  };
}

export function decodePassedValidationImplementationSource(
  value: unknown,
  label = "PassedValidationImplementationSource",
): PassedValidationImplementationSource {
  assertObject(value, label);
  if (value.kind !== "validation" || value.validationKind !== "passed") {
    failDecode(`${label}: expected kind=validation validationKind=passed`);
  }
  if ("externalBlockCodes" in value && value.externalBlockCodes !== undefined) {
    failDecode(`${label}: completed validation source must not carry codes`);
  }
  return {
    kind: "validation",
    validationKind: "passed",
    validationResult: decodeArtifactBinding(
      value.validationResult,
      `${label}.validationResult`,
    ),
    treeRevision: decodeTreeRevision(value.treeRevision, `${label}.treeRevision`),
  };
}

export function decodeBlockedExternalValidationImplementationSource(
  value: unknown,
  label = "BlockedExternalValidationImplementationSource",
): BlockedExternalValidationImplementationSource {
  assertObject(value, label);
  if (
    value.kind !== "validation" ||
    value.validationKind !== "blocked_external"
  ) {
    failDecode(
      `${label}: expected kind=validation validationKind=blocked_external`,
    );
  }
  return {
    kind: "validation",
    validationKind: "blocked_external",
    validationResult: decodeArtifactBinding(
      value.validationResult,
      `${label}.validationResult`,
    ),
    treeRevision: decodeTreeRevision(value.treeRevision, `${label}.treeRevision`),
    externalBlockCodes: decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      `${label}.externalBlockCodes`,
    ),
  };
}

export function decodeExecutorBlockedImplementationSource(
  value: unknown,
  label = "ExecutorBlockedImplementationSource",
): ExecutorBlockedImplementationSource {
  assertObject(value, label);
  if (value.kind !== "executor_blocked") {
    failDecode(`${label}: expected kind=executor_blocked`);
  }
  return {
    kind: "executor_blocked",
    blockerEvidence: decodeArtifactBinding(
      value.blockerEvidence,
      `${label}.blockerEvidence`,
    ),
    externalBlockCodes: decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      `${label}.externalBlockCodes`,
    ),
    workspaceMeasurement: decodeWorkspaceRevisionMeasurement(
      value.workspaceMeasurement,
      `${label}.workspaceMeasurement`,
    ),
  };
}

export function decodeImplementationSourceProvenance(
  value: unknown,
  label = "ImplementationSourceProvenance",
): ImplementationSourceProvenance {
  assertObject(value, label);
  if (value.kind === "executor_blocked") {
    return decodeExecutorBlockedImplementationSource(value, label);
  }
  if (value.kind === "validation") {
    if (value.validationKind === "passed") {
      return decodePassedValidationImplementationSource(value, label);
    }
    if (value.validationKind === "blocked_external") {
      return decodeBlockedExternalValidationImplementationSource(value, label);
    }
  }
  failDecode(`${label}: unknown source discriminator`);
}
