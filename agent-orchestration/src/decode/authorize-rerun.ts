import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  type AgentPolicyVersion,
  type OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import { StartRejectionError } from "../contracts/start-rejection.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
} from "../pure/keys.js";

/**
 * Caller-facing authorizeRerun request after structural decode.
 * Trusted code generates requestCorrelationId and baseRevision — never caller.
 */
export interface AuthorizeRerunRequest {
  repositoryKey: string;
  taskKey: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: AgentPolicyVersion;
}

const AUTHORIZE_RERUN_ALLOWED_KEYS = [
  "repositoryKey",
  "taskKey",
  "orchestrationPolicyVersion",
  "policyVersion",
] as const;

const AUTHORIZE_RERUN_FORBIDDEN_KEYS = [
  "requestCorrelationId",
  "baseRevision",
  "targetRef",
  "executionScopeKey",
  "runId",
  "firstExecutionRunId",
  "workflowId",
  "repositoryRoot",
  "acceptedRevision",
  "maxCorrectionAttempts",
  "maxExecutorRenderAttempts",
  "maxReviewRenderAttempts",
] as const;

/**
 * Strict decoder for authorizeRerun raw CLI/API input.
 * Rejects unknown keys and any caller attempt to supply correlation / base /
 * target-ref / run identity authority.
 */
export function decodeAuthorizeRerunRequest(
  value: unknown,
  label = "AuthorizeRerunRequest",
): AuthorizeRerunRequest {
  assertObject(value, label);

  for (const banned of AUTHORIZE_RERUN_FORBIDDEN_KEYS) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  assertExactKeys(value, AUTHORIZE_RERUN_ALLOWED_KEYS, label);

  if (typeof value.repositoryKey !== "string") {
    failDecode(`${label}.repositoryKey: must be string`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.orchestrationPolicyVersion !== "string") {
    failDecode(`${label}.orchestrationPolicyVersion: must be string`);
  }
  if (typeof value.policyVersion !== "string" || value.policyVersion.length === 0) {
    failDecode(`${label}.policyVersion: must be non-empty string`);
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

  return {
    repositoryKey: value.repositoryKey,
    taskKey: value.taskKey,
    orchestrationPolicyVersion:
      SUPPORTED_ORCHESTRATION_POLICY_VERSION as OrchestrationPolicyVersion,
    policyVersion: SUPPORTED_AGENT_POLICY_VERSION as AgentPolicyVersion,
  };
}
