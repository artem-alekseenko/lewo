import type { RunTaskInput } from "../contracts/identifiers.js";
import {
  REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS,
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  isCurrentOrchestrationPolicyVersion,
  isReplayCompatibleOrchestrationPolicyVersion,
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
 * New-start authority: operator-controlled execution must select the current
 * orchestration policy. Historical 1.0.0 is not selectable here.
 */
export function assertCurrentOrchestrationPolicyVersion(
  version: unknown,
): asserts version is OrchestrationPolicyVersion {
  if (!isCurrentOrchestrationPolicyVersion(version)) {
    throw new StartRejectionError(
      "unknown_orchestration_policy_version",
      `supported=${SUPPORTED_ORCHESTRATION_POLICY_VERSION} got=${String(version)}`,
    );
  }
}

/**
 * Decode and validate ordinary / direct RunTaskInput (workflow:start, authorizeRerun).
 * Rejects caller-controlled executionScopeKey, budget overrides, and
 * taskDefinitionAuthority (campaign-only; TA016).
 *
 * New-start OrchestrationPolicyVersion must equal the current supported
 * version. Unknown / legacy versions reject with typed StartRejectionError
 * before any Temporal start RPC. Replay of already-recorded input uses
 * {@link decodeRunTaskWorkflowInput}.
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

  return decodeRunTaskInputCore(value, label, {
    allowAuthority: false,
    policyAuthority: "current-start",
  });
}

/**
 * Decode RunTaskWorkflow boundary input: legacy direct OR campaign-authorized.
 * When taskDefinitionAuthority is present it is structurally decoded; parent
 * proof remains a Workflow-side Temporal invariant.
 *
 * Structural decode remains replay-compatible (`1.0.0 | 1.1.0`). Native
 * Workflow histories overlay `ta030-current-orchestration-policy-v1` and
 * reject a brand-new 1.0.0 execution. A fresh Temporal start is not replay.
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

  return decodeRunTaskInputCore(value, label, {
    allowAuthority: true,
    policyAuthority: "replay",
  });
}

function decodeRunTaskInputCore(
  value: Record<string, unknown>,
  label: string,
  options: {
    allowAuthority: boolean;
    policyAuthority: "current-start" | "replay";
  },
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

  if (options.policyAuthority === "current-start") {
    assertCurrentOrchestrationPolicyVersion(value.orchestrationPolicyVersion);
  } else if (
    !isReplayCompatibleOrchestrationPolicyVersion(
      value.orchestrationPolicyVersion,
    )
  ) {
    throw new StartRejectionError(
      "unknown_orchestration_policy_version",
      `supported=${REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS.join("|")} got=${value.orchestrationPolicyVersion}`,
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
    orchestrationPolicyVersion: value.orchestrationPolicyVersion,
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
