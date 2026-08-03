import type {
  ArtifactRefsQueryResult,
  AttemptSummaryQueryResult,
  RunStatusQueryResult,
} from "../contracts/queries.js";
import type { ExecutionScopeKey, OrchestrationStage } from "../contracts/identifiers.js";
import type { RunTaskResult } from "../contracts/results.js";

export interface StubRunState {
  stage: OrchestrationStage;
  open: boolean;
  outcome: RunTaskResult["outcome"] | null;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  renderAttempt: number;
  correctionAttempts: number;
  cancellationRequested: boolean;
}

export function createStubRunState(input: {
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
}): StubRunState {
  return {
    stage: "STARTED",
    open: true,
    outcome: null,
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: 0,
    logicalReviewAttempt: 0,
    renderAttempt: 0,
    correctionAttempts: 0,
    cancellationRequested: false,
  };
}

export function toRunStatus(state: StubRunState): RunStatusQueryResult {
  return {
    open: state.open,
    stage: state.stage,
    outcome: state.outcome,
  };
}

export function toAttemptSummary(state: StubRunState): AttemptSummaryQueryResult {
  return {
    logicalImplementationAttempt: state.logicalImplementationAttempt,
    logicalReviewAttempt: state.logicalReviewAttempt,
    renderAttempt: state.renderAttempt,
    correctionAttempts: state.correctionAttempts,
  };
}

/** Observational only — stub has no authoritative artifacts. */
export function toArtifactRefs(_state: StubRunState): ArtifactRefsQueryResult {
  return [];
}

export function markCancellationRequested(state: StubRunState): StubRunState {
  return {
    ...state,
    cancellationRequested: true,
  };
}

export function toCancelledResult(state: StubRunState): Extract<
  RunTaskResult,
  { outcome: "cancelled" }
> {
  return {
    outcome: "cancelled",
    executionScopeKey: state.executionScopeKey,
    taskKey: state.taskKey,
    requestCorrelationId: state.requestCorrelationId,
    attempts: state.correctionAttempts,
  };
}
