import type { RunCorrectionInput } from "../contracts/executor.js";
import type { CorrectionTrigger } from "../contracts/review.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../contracts/enums.js";
import type { AgentPolicyVersion } from "../contracts/enums.js";
import {
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "./artifacts.js";
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";
import { decodeTaskRecoveryContext } from "./input.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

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

export function decodeCorrectionTrigger(
  value: unknown,
  label = "CorrectionTrigger",
): CorrectionTrigger {
  assertObject(value, label);
  if (value.kind === "validation_failed") {
    assertExactKeys(
      value,
      ["kind", "validationResult", "priorDraft"],
      label,
    );
    return {
      kind: "validation_failed",
      validationResult: decodeArtifactBinding(
        value.validationResult,
        `${label}.validationResult`,
      ),
      priorDraft: decodeArtifactBinding(
        value.priorDraft,
        `${label}.priorDraft`,
      ),
    };
  }
  if (value.kind === "changes_required") {
    assertExactKeys(
      value,
      ["kind", "implementationReport", "reviewResult"],
      label,
    );
    return {
      kind: "changes_required",
      implementationReport: decodeArtifactBinding(
        value.implementationReport,
        `${label}.implementationReport`,
      ),
      reviewResult: decodeArtifactBinding(
        value.reviewResult,
        `${label}.reviewResult`,
      ),
    };
  }
  failDecode(`${label}: unknown CorrectionTrigger kind`);
}

export function decodeRunCorrectionInput(
  value: unknown,
  label = "RunCorrectionInput",
): RunCorrectionInput {
  assertObject(value, label);
  const required = [
    "workspaceRef",
    "executionScopeKey",
    "taskKey",
    "requestCorrelationId",
    "logicalImplementationAttempt",
    "renderAttempt",
    "agentPolicyVersion",
    "trigger",
  ] as const;
  const allowed = new Set<string>([
    ...required,
    "taskDefinitionAuthority",
    "recoveryContext",
  ]);
  for (const key of Object.keys(value)) {
    if (!allowed.has(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of required) {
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

  for (const banned of ["workspacePath", "cwd", "absolutePath", "path"] as const) {
    if (banned in value) {
      failDecode(`${label}: must not contain filesystem path field ${banned}`);
    }
  }

  const decoded: RunCorrectionInput = {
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
    trigger: decodeCorrectionTrigger(value.trigger, `${label}.trigger`),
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
