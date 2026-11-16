import type {
  AssembleImplementationReportInput,
  ImportContinuationValidationInput,
  RunValidationInput,
} from "../contracts/validation-activity.js";
import type { ValidationStageResult } from "../contracts/stages.js";
import type { ImplementationReportCandidateEnvelope } from "../contracts/candidates.js";
import {
  assertValidTaskKey,
  assertValidUuidV4,
  decodeAgentReportTaskId,
} from "../pure/keys.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "./artifacts.js";
import { decodeImplementationSourceProvenance } from "./sources.js";
import { decodeTreeRevision, decodeValidationStageResult } from "./stages.js";
import { decodeImplementationReportCandidateEnvelope } from "./candidates.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTaskNamedCommands } from "./task-named-commands.js";
import {
  isOrdinaryChecksVerificationAuthority,
  type OrdinaryChecksVerificationAuthority,
} from "../plan/verification-authority.js";

export function decodeImportContinuationValidationInput(value: unknown): ImportContinuationValidationInput {
  const label = "ImportContinuationValidationInput";
  assertObject(value, label);
  const continuationKeys = [
    "workspaceRef", "executionScopeKey", "requestCorrelationId",
    "sourceExecutionScopeKey", "draftTreeRevision", "validatedTreeRevision",
    "sourceValidationResult", "executionDraft", "workspaceChange", "taskNamedCommands",
  ];
  if ("verificationAuthority" in value) {
    continuationKeys.push("verificationAuthority");
  }
  assertExactKeys(value, continuationKeys, label);
  if (typeof value.requestCorrelationId !== "string") failDecode(`${label}: invalid correlation`);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeNormativeWorkspaceRef(value.workspaceRef),
    executionScopeKey: decodeExecutionScopeKey(value.executionScopeKey),
    requestCorrelationId: value.requestCorrelationId,
    sourceExecutionScopeKey: decodeExecutionScopeKey(value.sourceExecutionScopeKey),
    draftTreeRevision: decodeTreeRevision(value.draftTreeRevision),
    validatedTreeRevision: decodeTreeRevision(value.validatedTreeRevision),
    sourceValidationResult: decodeArtifactBinding(value.sourceValidationResult),
    executionDraft: decodeArtifactBinding(value.executionDraft),
    workspaceChange: decodeArtifactBinding(value.workspaceChange),
    taskNamedCommands: decodeTaskNamedCommands(value.taskNamedCommands, `${label}.taskNamedCommands`),
    ...decodeOptionalVerificationAuthority(value, label),
  };
}

const BANNED_PATH_FIELDS = [
  "workspacePath",
  "cwd",
  "absolutePath",
  "path",
  "storageRoot",
  "repositoryRoot",
  "executable",
  "env",
] as const;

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

function rejectBannedAuthorityFields(
  value: Record<string, unknown>,
  label: string,
): void {
  for (const banned of BANNED_PATH_FIELDS) {
    if (banned in value) {
      failDecode(
        `${label}: must not contain authority-bearing field ${banned}`,
      );
    }
  }
}

export function decodeRunValidationInput(
  value: unknown,
  label = "RunValidationInput",
): RunValidationInput {
  assertObject(value, label);
  const validationKeys = [
    "workspaceRef",
    "executionScopeKey",
    "taskKey",
    "requestCorrelationId",
    "logicalImplementationAttempt",
    "executionDraft",
    "workspaceChange",
    "taskNamedCommands",
  ];
  if ("verificationAuthority" in value) {
    validationKeys.push("verificationAuthority");
  }
  assertExactKeys(value, validationKeys, label);
  rejectBannedAuthorityFields(value, label);

  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);

  return {
    workspaceRef: decodeNormativeWorkspaceRef(
      value.workspaceRef,
      `${label}.workspaceRef`,
    ),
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
    executionDraft: decodeArtifactBinding(
      value.executionDraft,
      `${label}.executionDraft`,
    ),
    workspaceChange: decodeArtifactBinding(
      value.workspaceChange,
      `${label}.workspaceChange`,
    ),
    taskNamedCommands: decodeTaskNamedCommands(
      value.taskNamedCommands,
      `${label}.taskNamedCommands`,
    ),
    ...decodeOptionalVerificationAuthority(value, label),
  };
}

function decodeOptionalVerificationAuthority(
  value: Record<string, unknown>,
  label: string,
): { verificationAuthority: OrdinaryChecksVerificationAuthority } | Record<string, never> {
  if (!("verificationAuthority" in value)) {
    return {};
  }
  const authority =
    typeof value.verificationAuthority === "string"
      ? value.verificationAuthority
      : undefined;
  if (!isOrdinaryChecksVerificationAuthority(authority)) {
    failDecode(`${label}.verificationAuthority: unsupported`);
  }
  return { verificationAuthority: authority };
}

function decodeOptionalArtifactBinding(
  value: unknown,
  label: string,
): ReturnType<typeof decodeArtifactBinding> | null {
  if (value === null) {
    return null;
  }
  return decodeArtifactBinding(value, label);
}

export function decodeAssembleImplementationReportInput(
  value: unknown,
  label = "AssembleImplementationReportInput",
): AssembleImplementationReportInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "executionScopeKey",
      "taskKey",
      "reportTaskId",
      "requestCorrelationId",
      "logicalImplementationAttempt",
      "source",
      "executionDraft",
      "workspaceChange",
      "observedPolicyVersion",
    ],
    label,
  );
  rejectBannedAuthorityFields(value, label);

  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  if (typeof value.observedPolicyVersion !== "string") {
    failDecode(`${label}.observedPolicyVersion: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  const reportTaskId = decodeAgentReportTaskId(
    value.reportTaskId,
    `${label}.reportTaskId`,
  );
  assertValidUuidV4(value.requestCorrelationId);

  const source = decodeImplementationSourceProvenance(
    value.source,
    `${label}.source`,
  );
  const executionDraft = decodeOptionalArtifactBinding(
    value.executionDraft,
    `${label}.executionDraft`,
  );
  const workspaceChange = decodeOptionalArtifactBinding(
    value.workspaceChange,
    `${label}.workspaceChange`,
  );

  // Source/status combination constraints at the Activity boundary.
  if (source.kind === "executor_blocked") {
    if (executionDraft !== null || workspaceChange !== null) {
      failDecode(
        `${label}: executor_blocked source must not carry executionDraft/workspaceChange`,
      );
    }
  } else {
    if (executionDraft === null || workspaceChange === null) {
      failDecode(
        `${label}: validation source requires executionDraft and workspaceChange bindings`,
      );
    }
  }

  return {
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    reportTaskId,
    requestCorrelationId: value.requestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
    source,
    executionDraft,
    workspaceChange,
    observedPolicyVersion: value.observedPolicyVersion,
  };
}

export function decodeCachedValidationStageResult(
  value: unknown,
  label = "cached ValidationStageResult",
): ValidationStageResult {
  return decodeValidationStageResult(value, label);
}

export function decodeCachedImplementationReportCandidateEnvelope(
  value: unknown,
  label = "cached ImplementationReportCandidateEnvelope",
): ImplementationReportCandidateEnvelope {
  return decodeImplementationReportCandidateEnvelope(value, label);
}
