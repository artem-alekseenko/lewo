import type { AgentPolicyVersion } from "../contracts/enums.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../contracts/enums.js";
import type { ImportContinuationDraftInput, RunExecutorInput } from "../contracts/executor.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";
import { decodeTaskRecoveryContext } from "./input.js";
import {
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "./artifacts.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeExecutionStageResult, decodeTreeRevision } from "./stages.js";

export function decodeImportContinuationDraftInput(value: unknown): ImportContinuationDraftInput {
  const label = "ImportContinuationDraftInput";
  assertObject(value, label);
  const required = ["workspaceRef", "executionScopeKey", "requestCorrelationId", "sourceExecutionScopeKey", "sourceTreeRevision", "executionDraft", "workspaceChange"];
  for (const key of required) if (!(key in value)) failDecode(`${label}: missing ${key}`);
  for (const key of Object.keys(value)) if (!required.includes(key)) failDecode(`${label}: unknown ${key}`);
  if (typeof value.requestCorrelationId !== "string") failDecode(`${label}: invalid correlation`);
  assertValidUuidV4(value.requestCorrelationId);
  return {
    workspaceRef: decodeNormativeWorkspaceRef(value.workspaceRef, `${label}.workspaceRef`),
    executionScopeKey: decodeExecutionScopeKey(value.executionScopeKey, `${label}.executionScopeKey`),
    requestCorrelationId: value.requestCorrelationId,
    sourceExecutionScopeKey: decodeExecutionScopeKey(value.sourceExecutionScopeKey, `${label}.sourceExecutionScopeKey`),
    sourceTreeRevision: decodeTreeRevision(value.sourceTreeRevision, `${label}.sourceTreeRevision`),
    executionDraft: decodeArtifactBinding(value.executionDraft, `${label}.executionDraft`),
    workspaceChange: decodeArtifactBinding(value.workspaceChange, `${label}.workspaceChange`),
  };
}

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

function decodeAgentPolicyVersion(
  value: unknown,
  label: string,
): AgentPolicyVersion {
  if (value !== SUPPORTED_AGENT_POLICY_VERSION) {
    failDecode(
      `${label}: unsupported AgentPolicyVersion (supported=${SUPPORTED_AGENT_POLICY_VERSION})`,
    );
  }
  return SUPPORTED_AGENT_POLICY_VERSION;
}

const RUN_EXECUTOR_REQUIRED_KEYS = [
  "workspaceRef",
  "executionScopeKey",
  "taskKey",
  "requestCorrelationId",
  "logicalImplementationAttempt",
  "renderAttempt",
  "agentPolicyVersion",
] as const;

export function decodeRunExecutorInput(
  value: unknown,
  label = "RunExecutorInput",
): RunExecutorInput {
  assertObject(value, label);
  const allowed = new Set<string>([
    ...RUN_EXECUTOR_REQUIRED_KEYS,
    "taskDefinitionAuthority",
    "recoveryContext",
  ]);
  for (const key of Object.keys(value)) {
    if (!allowed.has(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of RUN_EXECUTOR_REQUIRED_KEYS) {
    if (!(key in value)) {
      failDecode(`${label}: missing field ${key}`);
    }
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);

  // Reject raw filesystem path smuggling and caller-injected model authority.
  for (const banned of [
    "workspacePath",
    "cwd",
    "absolutePath",
    "path",
    "model",
    "provider",
    "backend",
    "reasoningEffort",
    "invocationModel",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: must not contain authority field ${banned}`);
    }
  }

  const decoded: RunExecutorInput = {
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
    renderAttempt: decodeLogicalAttempt(
      value.renderAttempt,
      `${label}.renderAttempt`,
    ),
    agentPolicyVersion: decodeAgentPolicyVersion(
      value.agentPolicyVersion,
      `${label}.agentPolicyVersion`,
    ),
  };

  if (
    "taskDefinitionAuthority" in value &&
    value.taskDefinitionAuthority !== undefined
  ) {
    decoded.taskDefinitionAuthority = decodeTrustedTaskExecutionAuthority(
      value.taskDefinitionAuthority,
      `${label}.taskDefinitionAuthority`,
    );
  }
  if ("recoveryContext" in value && value.recoveryContext !== undefined) {
    decoded.recoveryContext = decodeTaskRecoveryContext(
      value.recoveryContext,
      `${label}.recoveryContext`,
    );
  }

  return decoded;
}

export function decodeCachedExecutionStageResult(
  value: unknown,
  label = "cached ExecutionStageResult",
): ExecutionStageResult {
  return decodeExecutionStageResult(value, label);
}
