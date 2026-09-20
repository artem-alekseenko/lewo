import type { StartWorkflowRequest } from "../../src/client/start.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";

export const SUPPORTED_POLICY = {
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: "1.0.0",
} as const;

export function buildStartRequest(
  overrides: Partial<StartWorkflowRequest> &
    Pick<StartWorkflowRequest, "repositoryKey" | "taskKey" | "requestCorrelationId">,
): StartWorkflowRequest {
  return {
    baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ...SUPPORTED_POLICY,
    ...overrides,
  };
}
