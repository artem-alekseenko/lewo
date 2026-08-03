import type { RunTaskInput } from "../contracts/identifiers.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  type AgentPolicyVersion,
  type OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import { StartRejectionError } from "../contracts/start-rejection.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";

/**
 * Decode and validate RunTaskInput at the trusted Workflow / client boundary.
 * Rejects caller-controlled executionScopeKey and numeric budget overrides.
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
  for (const banned of [
    "maxCorrectionAttempts",
    "maxExecutorRenderAttempts",
    "maxReviewRenderAttempts",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: numeric budget override ${banned} is forbidden`);
    }
  }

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

  return {
    repositoryKey: value.repositoryKey,
    taskKey: value.taskKey,
    baseRevision: decodeTreeRevision(value.baseRevision, `${label}.baseRevision`),
    requestCorrelationId: value.requestCorrelationId,
    orchestrationPolicyVersion:
      SUPPORTED_ORCHESTRATION_POLICY_VERSION as OrchestrationPolicyVersion,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
  };
}
