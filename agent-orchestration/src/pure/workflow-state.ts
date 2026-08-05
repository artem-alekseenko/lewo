import type {
  ArtifactRefsQueryResult,
  AttemptSummaryQueryResult,
  RunStatusQueryResult,
} from "../contracts/queries.js";
import type {
  ArtifactRef,
  ExecutionScopeKey,
  OrchestrationStage,
} from "../contracts/identifiers.js";
import type { RunTaskResult } from "../contracts/results.js";

/**
 * Deterministic open-run observational state for queries.
 * Never used as transition authority for accepted/blocked branches.
 */
export interface RunTaskWorkflowState {
  stage: OrchestrationStage;
  open: boolean;
  outcome: RunTaskResult["outcome"] | null;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  /** Active render attempt exposed by attemptSummary (executor or reviewer). */
  renderAttempt: number;
  executorRenderAttempt: number;
  reviewerRenderAttempt: number;
  correctionAttempts: number;
  cancellationRequested: boolean;
  /** Observational ArtifactRef list — deterministic append-only, no duplicates. */
  artifactRefs: ArtifactRef[];
}

/** @deprecated Use RunTaskWorkflowState — kept for TA004 stub naming compatibility. */
export type StubRunState = RunTaskWorkflowState;

export function createStubRunState(input: {
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
}): RunTaskWorkflowState {
  return createInitialRunState(input);
}

export function createInitialRunState(input: {
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
}): RunTaskWorkflowState {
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
    executorRenderAttempt: 0,
    reviewerRenderAttempt: 0,
    correctionAttempts: 0,
    cancellationRequested: false,
    artifactRefs: [],
  };
}

export function toRunStatus(state: RunTaskWorkflowState): RunStatusQueryResult {
  return {
    open: state.open,
    stage: state.stage,
    outcome: state.outcome,
  };
}

export function toAttemptSummary(
  state: RunTaskWorkflowState,
): AttemptSummaryQueryResult {
  return {
    logicalImplementationAttempt: state.logicalImplementationAttempt,
    logicalReviewAttempt: state.logicalReviewAttempt,
    renderAttempt: state.renderAttempt,
    correctionAttempts: state.correctionAttempts,
  };
}

export function toArtifactRefs(
  state: RunTaskWorkflowState,
): ArtifactRefsQueryResult {
  return state.artifactRefs;
}

export function markCancellationRequested(
  state: RunTaskWorkflowState,
): RunTaskWorkflowState {
  return {
    ...state,
    cancellationRequested: true,
  };
}

export function setStage(
  state: RunTaskWorkflowState,
  stage: OrchestrationStage,
): RunTaskWorkflowState {
  return { ...state, stage };
}

export function withExecutorRenderAttempt(
  state: RunTaskWorkflowState,
  executorRenderAttempt: number,
): RunTaskWorkflowState {
  return {
    ...state,
    executorRenderAttempt,
    renderAttempt: executorRenderAttempt,
  };
}

export function withReviewerRenderAttempt(
  state: RunTaskWorkflowState,
  reviewerRenderAttempt: number,
): RunTaskWorkflowState {
  return {
    ...state,
    reviewerRenderAttempt,
    renderAttempt: reviewerRenderAttempt,
  };
}

export function recordArtifactRef(
  state: RunTaskWorkflowState,
  ref: ArtifactRef,
): RunTaskWorkflowState {
  if (state.artifactRefs.includes(ref)) {
    return state;
  }
  return {
    ...state,
    artifactRefs: [...state.artifactRefs, ref],
  };
}

export function closeWithOutcome(
  state: RunTaskWorkflowState,
  outcome: RunTaskResult["outcome"],
  stage: OrchestrationStage,
): RunTaskWorkflowState {
  return {
    ...state,
    open: false,
    outcome,
    stage,
  };
}

export function toCancelledResult(state: RunTaskWorkflowState): Extract<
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
