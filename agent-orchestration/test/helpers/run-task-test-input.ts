import type { StartWorkflowRequest } from "../../src/client/start.js";

export const SUPPORTED_POLICY = {
  orchestrationPolicyVersion: "1.0.0",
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
