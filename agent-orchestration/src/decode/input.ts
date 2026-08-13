import type { RunTaskInput } from "../contracts/identifiers.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  type AgentPolicyVersion,
  type OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import { StartRejectionError } from "../contracts/start-rejection.js";
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";

/**
 * Decode and validate ordinary / direct RunTaskInput (workflow:start, authorizeRerun).
 * Rejects caller-controlled executionScopeKey, budget overrides, and
 * taskDefinitionAuthority (campaign-only; TA016).
 *
 * Unknown OrchestrationPolicyVersion / AgentPolicyVersion reject with typed
 * StartRejectionError (StartRejectionCode) before any Temporal start RPC.
 */
export function decodeRunTaskInput(
  value: unknown,
  label = "RunTaskInput",
): RunTaskInput {
  assertObject(value, label);

  if ("executionScopeKey" in value) {
    failDecode(
      `${label}: executionScopeKey must not be caller-controlled on RunTaskInput`,
    );
  }
  if ("taskDefinitionAuthority" in value) {
    failDecode(
      `${label}: taskDefinitionAuthority is forbidden on ordinary RunTask start`,
    );
  }
  for (const banned of [
    "maxCorrectionAttempts",
    "maxExecutorRenderAttempts",
    "maxReviewRenderAttempts",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: numeric budget override ${banned} is forbidden`);
    }
  }

  return decodeRunTaskInputCore(value, label, { allowAuthority: false });
}

/**
 * Decode RunTaskWorkflow boundary input: legacy direct OR campaign-authorized.
 * When taskDefinitionAuthority is present it is structurally decoded; parent
 * proof remains a Workflow-side Temporal invariant.
 */
export function decodeRunTaskWorkflowInput(
  value: unknown,
  label = "RunTaskInput",
): RunTaskInput {
  assertObject(value, label);

  if ("executionScopeKey" in value) {
    failDecode(
      `${label}: executionScopeKey must not be caller-controlled on RunTaskInput`,
    );
  }
  for (const banned of [
    "maxCorrectionAttempts",
    "maxExecutorRenderAttempts",
    "maxReviewRenderAttempts",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: numeric budget override ${banned} is forbidden`);
    }
  }

  return decodeRunTaskInputCore(value, label, { allowAuthority: true });
}

function decodeRunTaskInputCore(
  value: Record<string, unknown>,
  label: string,
  options: { allowAuthority: boolean },
): RunTaskInput {
  if (typeof value.repositoryKey !== "string") {
    failDecode(`${label}.repositoryKey: must be string`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  if (typeof value.policyVersion !== "string" || value.policyVersion.length === 0) {
    failDecode(`${label}.policyVersion: must be non-empty string`);
  }
  if (typeof value.orchestrationPolicyVersion !== "string") {
    failDecode(`${label}.orchestrationPolicyVersion: must be string`);
  }

  if (
    value.orchestrationPolicyVersion !== SUPPORTED_ORCHESTRATION_POLICY_VERSION
  ) {
    throw new StartRejectionError(
      "unknown_orchestration_policy_version",
      `supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION} got=${value.orchestrationPolicyVersion}`,
    );
  }

  if (value.policyVersion !== SUPPORTED_AGENT_POLICY_VERSION) {
    throw new StartRejectionError(
      "unknown_agent_policy_version",
      `supported=${SUPPORTED_AGENT_POLICY_VERSION} got=${value.policyVersion}`,
    );
  }

  assertValidRepositoryKey(value.repositoryKey);
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);

  const base: RunTaskInput = {
    repositoryKey: value.repositoryKey,
    taskKey: value.taskKey,
    baseRevision: decodeTreeRevision(value.baseRevision, `${label}.baseRevision`),
    requestCorrelationId: value.requestCorrelationId,
    orchestrationPolicyVersion:
      SUPPORTED_ORCHESTRATION_POLICY_VERSION as OrchestrationPolicyVersion,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
  };

  if (
    options.allowAuthority &&
    "taskDefinitionAuthority" in value &&
    value.taskDefinitionAuthority !== undefined
  ) {
    return {
      ...base,
      taskDefinitionAuthority: decodeTrustedTaskExecutionAuthority(
        value.taskDefinitionAuthority,
        `${label}.taskDefinitionAuthority`,
      ),
    };
  }

  return base;
}
