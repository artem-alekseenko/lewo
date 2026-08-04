import { activityInfo } from "@temporalio/activity";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { failBoundary } from "../storage/errors.js";

export interface TrustedActivityScope {
  namespace: string;
  workflowId: string;
  requestCorrelationId: string;
  executionScopeKey: ExecutionScopeKey;
}

/**
 * Production Temporal Activity context authority.
 * Uses pinned @temporalio/activity ActivityInfo:
 * - namespace
 * - workflowExecution.workflowId
 * - caller-provided requestCorrelationId (start identity, not Temporal Run ID)
 *
 * Does NOT accept namespace/workflowId/runId as caller authority in Activity input.
 * Does NOT persist/log taskToken/base64TaskToken.
 */
export function requireTrustedActivityScope(input: {
  requestCorrelationId: string;
  claimedExecutionScopeKey: ExecutionScopeKey;
}): TrustedActivityScope {
  let info: ReturnType<typeof activityInfo>;
  try {
    info = activityInfo();
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "Activity requires Temporal Activity context",
    );
  }

  const workflowId = info.workflowExecution?.workflowId;
  if (
    workflowId === undefined ||
    workflowId.length === 0 ||
    info.namespace.length === 0
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "Activity requires scheduling Workflow identity",
    );
  }

  const expected = deriveExecutionScopeKey({
    namespace: info.namespace,
    workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });
  const claimed = decodeExecutionScopeKey(input.claimedExecutionScopeKey);
  if (expected !== claimed) {
    failBoundary(
      "orchestration_invariant_failed",
      "executionScopeKey mismatch versus Temporal Activity context",
    );
  }

  return {
    namespace: info.namespace,
    workflowId,
    requestCorrelationId: input.requestCorrelationId,
    executionScopeKey: expected,
  };
}

/**
 * Test helper: verify claimed scope against an injected trusted context
 * (same algorithm as production; no Temporal import required by callers).
 */
export function verifyClaimedExecutionScopeKey(input: {
  namespace: string;
  workflowId: string;
  requestCorrelationId: string;
  claimedExecutionScopeKey: ExecutionScopeKey;
}): ExecutionScopeKey {
  const expected = deriveExecutionScopeKey({
    namespace: input.namespace,
    workflowId: input.workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });
  const claimed = decodeExecutionScopeKey(input.claimedExecutionScopeKey);
  if (expected !== claimed) {
    failBoundary(
      "orchestration_invariant_failed",
      "executionScopeKey mismatch versus Temporal Activity context",
    );
  }
  return expected;
}
