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
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";
import { decodeExecutionScopeKey } from "./artifacts.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTaskNamedCommands } from "./task-named-commands.js";
import { isOrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";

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
  const requiredKeys = [
    "repositoryKey",
    "taskKey",
    "executionScopeKey",
    "requestCorrelationId",
    "agentPolicyVersion",
  ];
  const allowedKeys = [...requiredKeys];
  if ("taskDefinitionAuthority" in value) {
    allowedKeys.push("taskDefinitionAuthority");
  }
  if ("verificationAuthority" in value) {
    allowedKeys.push("verificationAuthority");
  }
  assertExactKeys(value, allowedKeys, label);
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

  for (const banned of [
    "workspacePath",
    "cwd",
    "absolutePath",
    "path",
    "reportTaskId",
    "sourceTaskId",
    "definitionDigest",
    "planSourceRevision",
    "taskNamedCommands",
    "canonicalUtf8",
    "instruction",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: must not contain forbidden field ${banned}`);
    }
  }

  const decoded: LoadTaskContextInput = {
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

  if ("taskDefinitionAuthority" in value) {
    const authority = decodeTrustedTaskExecutionAuthority(
      value.taskDefinitionAuthority,
      `${label}.taskDefinitionAuthority`,
    );
    if (authority.taskKey !== decoded.taskKey) {
      failDecode(`${label}.taskDefinitionAuthority.taskKey: must match taskKey`);
    }
    if (authority.sourceRepositoryKey !== decoded.repositoryKey) {
      failDecode(
        `${label}.taskDefinitionAuthority.sourceRepositoryKey: must match repositoryKey`,
      );
    }
    decoded.taskDefinitionAuthority = authority;
  }

  if ("verificationAuthority" in value) {
    const authority =
      typeof value.verificationAuthority === "string"
        ? value.verificationAuthority
        : undefined;
    if (!isOrdinaryChecksVerificationAuthority(authority)) {
      failDecode(`${label}.verificationAuthority: unsupported`);
    }
    decoded.verificationAuthority = authority;
  }

  return decoded;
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
