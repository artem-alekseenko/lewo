import type {
  LoadTaskContextInput,
  TrustedTaskContext,
} from "../contracts/task-context.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  type AgentPolicyVersion,
} from "../contracts/enums.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
  decodeAgentReportTaskId,
} from "../pure/keys.js";
import { decodeExecutionScopeKey } from "./artifacts.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTaskNamedCommands } from "./task-named-commands.js";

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

export function decodeLoadTaskContextInput(
  value: unknown,
  label = "LoadTaskContextInput",
): LoadTaskContextInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "repositoryKey",
      "taskKey",
      "executionScopeKey",
      "requestCorrelationId",
      "agentPolicyVersion",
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

  for (const banned of ["workspacePath", "cwd", "absolutePath", "path"] as const) {
    if (banned in value) {
      failDecode(`${label}: must not contain filesystem path field ${banned}`);
    }
  }

  return {
    repositoryKey: value.repositoryKey,
    taskKey: value.taskKey,
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    requestCorrelationId: value.requestCorrelationId,
    agentPolicyVersion: decodeAgentPolicyVersion(
      value.agentPolicyVersion,
      `${label}.agentPolicyVersion`,
    ),
  };
}

export function decodeTrustedTaskContext(
  value: unknown,
  label = "TrustedTaskContext",
): TrustedTaskContext {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "reportTaskId",
      "taskNamedCommands",
      "repositoryKey",
      "taskKey",
      "agentPolicyVersion",
    ],
    label,
  );
  if (typeof value.repositoryKey !== "string") {
    failDecode(`${label}.repositoryKey: must be string`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  assertValidRepositoryKey(value.repositoryKey);
  assertValidTaskKey(value.taskKey);
  return {
    reportTaskId: decodeAgentReportTaskId(
      value.reportTaskId,
      `${label}.reportTaskId`,
    ),
    taskNamedCommands: decodeTaskNamedCommands(
      value.taskNamedCommands,
      `${label}.taskNamedCommands`,
    ),
    repositoryKey: value.repositoryKey,
    taskKey: value.taskKey,
    agentPolicyVersion: decodeAgentPolicyVersion(
      value.agentPolicyVersion,
      `${label}.agentPolicyVersion`,
    ),
  };
}
