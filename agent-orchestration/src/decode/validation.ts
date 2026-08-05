import type {
  ValidatedBlockedImplementationReport,
  ValidatedCompletedImplementationReport,
  ValidatedImplementationProvenance,
  ValidatedImplementationReport,
} from "../contracts/validation.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  type AgentPolicyVersion,
  type ExternalWorkflowBlockCode,
} from "../contracts/enums.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
} from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeAgentReportTaskId } from "../pure/keys.js";
import { decodeReviewerEvidenceSet } from "./review.js";
import {
  decodeBlockedExternalValidationImplementationSource,
  decodeExecutorBlockedImplementationSource,
  decodePassedValidationImplementationSource,
} from "./sources.js";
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

function externalBlockCodesEqual(
  left: readonly ExternalWorkflowBlockCode[],
  right: readonly ExternalWorkflowBlockCode[],
): boolean {
  if (left.length !== right.length) {
    return false;
  }
  for (let i = 0; i < left.length; i += 1) {
    if (left[i] !== right[i]) {
      return false;
    }
  }
  return true;
}

function decodeValidatedImplementationProvenanceBase(
  value: Record<string, unknown>,
  label: string,
): Omit<ValidatedImplementationProvenance, "source"> & {
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
} {
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  if (value.policyVersion !== SUPPORTED_AGENT_POLICY_VERSION) {
    failDecode(
      `${label}.policyVersion: unsupported AgentPolicyVersion (supported=${SUPPORTED_AGENT_POLICY_VERSION})`,
    );
  }
  if (typeof value.schemaVersion !== "string" || value.schemaVersion.length === 0) {
    failDecode(`${label}.schemaVersion: must be non-empty string`);
  }
  return {
    report: decodeArtifactBinding(value.report, `${label}.report`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    reportTaskId: decodeAgentReportTaskId(
      value.reportTaskId,
      `${label}.reportTaskId`,
    ),
    requestCorrelationId: value.requestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
    validatedTreeRevision: decodeTreeRevision(
      value.validatedTreeRevision,
      `${label}.validatedTreeRevision`,
    ),
    reviewerEvidenceSet: decodeReviewerEvidenceSet(
      value.reviewerEvidenceSet,
      `${label}.reviewerEvidenceSet`,
    ),
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    schemaVersion: value.schemaVersion,
  };
}

function sourceTreeRevision(source: {
  kind: string;
  treeRevision?: string;
  workspaceMeasurement?: { treeRevision: string };
}): string {
  if (source.kind === "executor_blocked") {
    return source.workspaceMeasurement!.treeRevision;
  }
  return source.treeRevision!;
}

export function decodeValidatedCompletedImplementationReport(
  value: unknown,
  label = "ValidatedCompletedImplementationReport",
): ValidatedCompletedImplementationReport {
  assertObject(value, label);
  if (value.status !== "completed") {
    failDecode(`${label}: status must be completed`);
  }
  if (
    "declaredExternalBlockCodes" in value &&
    value.declaredExternalBlockCodes !== undefined
  ) {
    failDecode(
      `${label}: completed report must not declare externalBlockCodes`,
    );
  }

  const base = decodeValidatedImplementationProvenanceBase(value, label);
  const source = decodePassedValidationImplementationSource(
    value.source,
    `${label}.source`,
  );

  if (base.validatedTreeRevision !== source.treeRevision) {
    failDecode(
      `${label}: validatedTreeRevision must equal source.treeRevision`,
    );
  }

  return {
    status: "completed",
    ...base,
    source,
  };
}

export function decodeValidatedBlockedImplementationReport(
  value: unknown,
  label = "ValidatedBlockedImplementationReport",
): ValidatedBlockedImplementationReport {
  assertObject(value, label);
  if (value.status !== "blocked") {
    failDecode(`${label}: status must be blocked`);
  }

  const base = decodeValidatedImplementationProvenanceBase(value, label);
  const declaredExternalBlockCodes = decodeNonEmptyExternalBlockCodes(
    value.declaredExternalBlockCodes,
    `${label}.declaredExternalBlockCodes`,
  );

  assertObject(value.source, `${label}.source`);
  if (
    value.source.kind === "validation" &&
    value.source.validationKind === "passed"
  ) {
    failDecode(
      `${label}: blocked report cannot use validation/passed source`,
    );
  }

  let source;
  if (value.source.kind === "executor_blocked") {
    source = decodeExecutorBlockedImplementationSource(
      value.source,
      `${label}.source`,
    );
  } else if (
    value.source.kind === "validation" &&
    value.source.validationKind === "blocked_external"
  ) {
    source = decodeBlockedExternalValidationImplementationSource(
      value.source,
      `${label}.source`,
    );
  } else {
    failDecode(`${label}.source: blocked report requires blocked source`);
  }

  if (
    !externalBlockCodesEqual(
      source.externalBlockCodes,
      declaredExternalBlockCodes,
    )
  ) {
    failDecode(
      `${label}: source.externalBlockCodes must equal declaredExternalBlockCodes`,
    );
  }

  if (base.validatedTreeRevision !== sourceTreeRevision(source)) {
    failDecode(
      `${label}: validatedTreeRevision must equal source tree revision`,
    );
  }

  return {
    status: "blocked",
    ...base,
    source,
    declaredExternalBlockCodes,
  };
}

export function decodeValidatedImplementationReport(
  value: unknown,
  label = "ValidatedImplementationReport",
): ValidatedImplementationReport {
  assertObject(value, label);
  if (value.status === "completed") {
    return decodeValidatedCompletedImplementationReport(value, label);
  }
  if (value.status === "blocked") {
    return decodeValidatedBlockedImplementationReport(value, label);
  }
  failDecode(`${label}: unknown status discriminator`);
}
