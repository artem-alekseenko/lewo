import {
  condition,
  isCancellation,
  setHandler,
  workflowInfo,
} from "@temporalio/workflow";
import type { RunTaskInput } from "../contracts/identifiers.js";
import type { RunTaskResult } from "../contracts/results.js";
import { decodeRunTaskInput } from "../decode/input.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { assertWorkflowIdMatchesKeys } from "../pure/workflow-id.js";
import {
  createStubRunState,
  markCancellationRequested,
  toArtifactRefs,
  toAttemptSummary,
  toCancelledResult,
  toRunStatus,
  type StubRunState,
} from "../pure/workflow-state.js";
import {
  getArtifactRefs,
  getAttemptSummary,
  getCurrentStage,
  getRunStatus,
  requestCancellation,
} from "./definitions.js";

/**
 * TA004 stub RunTaskWorkflow.
 *
 * Deterministic Workflow-only code: no filesystem, network, crypto (Node),
 * artifact reads, or digest computation of artifact bytes.
 * Derives ExecutionScopeKey via Workflow-safe pure hashing.
 */
export async function RunTaskWorkflow(
  rawInput: RunTaskInput,
): Promise<RunTaskResult> {
  const input = decodeRunTaskInput(rawInput);
  const info = workflowInfo();

  assertWorkflowIdMatchesKeys(
    info.workflowId,
    input.repositoryKey,
    input.taskKey,
  );

  const executionScopeKey = deriveExecutionScopeKey({
    namespace: info.namespace,
    workflowId: info.workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });

  let state: StubRunState = createStubRunState({
    executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });

  setHandler(getRunStatus, () => toRunStatus(state));
  setHandler(getCurrentStage, () => state.stage);
  setHandler(getArtifactRefs, () => toArtifactRefs(state));
  setHandler(getAttemptSummary, () => toAttemptSummary(state));
  setHandler(requestCancellation, () => {
    state = markCancellationRequested(state);
  });

  try {
    // Stub lifecycle: remain in STARTED until cancellation is requested.
    // No executor/validation/review pipeline in TA004.
    await condition(() => state.cancellationRequested);
  } catch (error) {
    if (!isCancellation(error)) {
      throw error;
    }
    // Native Temporal cancellation → typed CancelledResult.
    state = markCancellationRequested(state);
  }

  const result = toCancelledResult(state);
  state = {
    ...state,
    open: false,
    stage: "CANCELLED",
    outcome: "cancelled",
  };
  return result;
}
