import {
  ActivityFailure,
  ApplicationFailure,
  CancellationScope,
  CancelledFailure,
  condition,
  isCancellation,
  patched,
  setHandler,
  workflowInfo,
} from "@temporalio/workflow";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type {
  ArtifactRef,
  RunTaskInput,
  WorkspaceRef,
} from "../contracts/identifiers.js";
import {
  isReplayCompatibleOrchestrationPolicyVersion,
  resolveOrchestrationPolicy,
  type OrchestrationPolicyV1,
  type WorkflowFailureCode,
} from "../contracts/enums.js";
import type { RunTaskResult } from "../contracts/results.js";
import type { CorrectionTrigger } from "../contracts/review.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import type { TrustedTaskContext } from "../contracts/task-context.js";
import type { ValidatedCompletedImplementationReport } from "../contracts/validation.js";
import { decodeRunTaskWorkflowInput } from "../decode/input.js";
import {
  admitCorrection,
  canRetryExecutorRender,
  canRetryReviewerRender,
} from "../pure/correction-admission.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import {
  buildCancelledResult,
  buildCorrectionLimitBlockedResult,
  buildExternalBlockedResult,
  buildFailedResult,
  buildReadyForCommitResult,
  withRunTaskResourceUsage,
} from "../pure/terminal-results.js";
import { assertRunTaskWorkflowIdMatches } from "../pure/workflow-id.js";
import {
  closeWithOutcome,
  createInitialRunState,
  markCancellationRequested,
  recordArtifactRef,
  setStage,
  toArtifactRefs,
  toAttemptSummary,
  toCancelledResult,
  toRunStatus,
  withExecutorRenderAttempt,
  withReviewerRenderAttempt,
  type RunTaskWorkflowState,
} from "../pure/workflow-state.js";
import {
  executor,
  reportValidator,
  reviewer,
  validation,
  workspace,
  workspaceCleanup,
} from "./activity-proxies.js";
import {
  getArtifactRefs,
  getAttemptSummary,
  getCurrentStage,
  getRunStatus,
  requestCancellation,
} from "./definitions.js";
import {
  TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
  TA030_RESOURCE_USAGE_PATCH,
} from "../contracts/campaign-resource-budget.js";
import { assertNativeCurrentOrchestrationPolicy } from "./orchestration-policy-authority.js";
import type { ModelInvocationResourceUsageV1 } from "../contracts/resource-usage.js";
import type { RunTaskResourceUsageV1 } from "../contracts/resource-usage.js";
import {
  addRunTaskUsage,
  emptyRunTaskResourceUsage,
  unavailableInvocationUsage,
} from "../pure/resource-usage.js";

/** Stable Temporal patch id for TA011 full pipeline. */
export const TA011_FULL_PIPELINE_PATCH = "ta011-full-pipeline-v1";

type DraftOrBlocked = Extract<
  ExecutionStageResult,
  { kind: "draft_ready" | "blocked" }
>;

/**
 * Prove campaign-authorized input is a real Temporal child of the matching
 * DevelopmentRunWorkflow. Fail closed before any Activity / mutation.
 */
function assertCampaignTaskDefinitionAuthority(
  input: RunTaskInput,
): void {
  const authority = input.taskDefinitionAuthority;
  if (authority === undefined) {
    return;
  }

  const info = workflowInfo();
  const parent = info.parent;
  if (parent === undefined) {
    throw ApplicationFailure.nonRetryable(
      "campaign taskDefinitionAuthority requires a Temporal parent Workflow",
      "orchestration_invariant_failed",
    );
  }

  let expectedParentId: string;
  try {
    expectedParentId = buildDevelopmentRunWorkflowId(
      authority.sourceRepositoryKey,
      authority.planDigest,
    );
  } catch {
    throw ApplicationFailure.nonRetryable(
      "invalid campaign taskDefinitionAuthority identity",
      "orchestration_invariant_failed",
    );
  }

  if (parent.workflowId !== expectedParentId) {
    throw ApplicationFailure.nonRetryable(
      "campaign taskDefinitionAuthority parent workflowId mismatch",
      "orchestration_invariant_failed",
    );
  }
  if (authority.taskKey !== input.taskKey) {
    throw ApplicationFailure.nonRetryable(
      "campaign taskDefinitionAuthority taskKey mismatch",
      "orchestration_invariant_failed",
    );
  }
  if (authority.sourceRepositoryKey !== input.repositoryKey) {
    throw ApplicationFailure.nonRetryable(
      "campaign taskDefinitionAuthority repositoryKey mismatch",
      "orchestration_invariant_failed",
    );
  }
}

/**
 * Deterministic RunTaskWorkflow.
 *
 * Pre-TA011 histories (no patch marker) replay the TA004 cancellation-safe stub.
 * New executions take the TA011 full pipeline path.
 *
 * Campaign-authorized input (TA016) carries compact taskDefinitionAuthority and
 * is proven against Temporal parent metadata before any Activity runs.
 */
export async function RunTaskWorkflow(
  rawInput: RunTaskInput,
): Promise<RunTaskResult> {
  // History-backed current-policy discriminator. New executions record the
  // marker and require 1.1.0. Pre-TA030 replay lacks the marker and keeps
  // frozen 1.0.0. Must stay at this Workflow location.
  const currentPolicyAuthorityEnabled = patched(
    TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
  );

  const input = decodeRunTaskWorkflowInput(rawInput);
  assertNativeCurrentOrchestrationPolicy(
    currentPolicyAuthorityEnabled,
    input.orchestrationPolicyVersion,
  );
  const info = workflowInfo();

  try {
    assertRunTaskWorkflowIdMatches({
      workflowId: info.workflowId,
      repositoryKey: input.repositoryKey,
      taskKey: input.taskKey,
      ...(input.taskDefinitionAuthority !== undefined
        ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
        : {}),
    });
  } catch (error) {
    throw ApplicationFailure.nonRetryable(
      error instanceof Error
        ? error.message
        : "RunTask workflowId identity mismatch",
      "orchestration_invariant_failed",
    );
  }

  // Campaign authority proof MUST run before Activities / workspace mutation.
  assertCampaignTaskDefinitionAuthority(input);

  const executionScopeKey = deriveExecutionScopeKey({
    namespace: info.namespace,
    workflowId: info.workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });

  let state: RunTaskWorkflowState = createInitialRunState({
    executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });

  /** Cancelled by custom signal so in-flight Activities receive Temporal cancellation. */
  const pipelineScope = new CancellationScope();

  setHandler(getRunStatus, () => toRunStatus(state));
  setHandler(getCurrentStage, () => state.stage);
  setHandler(getArtifactRefs, () => toArtifactRefs(state));
  setHandler(getAttemptSummary, () => toAttemptSummary(state));
  setHandler(requestCancellation, () => {
    state = markCancellationRequested(state);
    pipelineScope.cancel();
  });

  if (!patched(TA011_FULL_PIPELINE_PATCH)) {
    return runLegacyCancellationStub(
      () => state,
      (next) => {
        state = next;
      },
    );
  }
  const resourceUsageEnabled = patched(TA030_RESOURCE_USAGE_PATCH);

  const policy = resolveAcceptedOrchestrationPolicy(
    input.orchestrationPolicyVersion,
  );
  let workspaceRef: WorkspaceRef | undefined;
  let committedTerminal: RunTaskResult | undefined;
  let resourceUsage = emptyRunTaskResourceUsage();
  const recordInvocation = (
    invocation?: ModelInvocationResourceUsageV1,
  ): void => {
    resourceUsage = addRunTaskUsage(
      resourceUsage,
      invocation ?? unavailableInvocationUsage(),
    );
  };
  const attachUsage = (result: RunTaskResult): RunTaskResult => {
    if (!resourceUsageEnabled) {
      return result;
    }
    return withRunTaskResourceUsage(result, resourceUsage);
  };

  try {
    committedTerminal = await pipelineScope.run(async () =>
      runFullPipeline({
        input,
        policy,
        getState: () => state,
        setState: (next) => {
          state = next;
        },
        setWorkspaceRef: (ref) => {
          workspaceRef = ref;
        },
        recordInvocation,
      }),
    );
  } catch (error) {
    if (committedTerminal !== undefined) {
      // Already committed terminal must not be overwritten by cancellation.
    } else if (
      isCancellation(error) ||
      error instanceof CancelledFailure ||
      state.cancellationRequested
    ) {
      committedTerminal = buildCancelledResult(identityFrom(state));
    } else {
      const code = extractBoundaryFailureCode(error);
      committedTerminal = buildFailedResult(
        identityFrom(state),
        code ?? "orchestration_invariant_failed",
      );
    }
  } finally {
    // Best-effort terminal hygiene. Cleanup failure must not replace an already
    // selected typed terminal (ReadyForCommit / ExternalBlocked / …).
    // Workspace cleanup and cancellation-auth cleanup are independent obligations:
    // failure of one must not prevent attempting the other.
    await CancellationScope.nonCancellable(async () => {
      if (workspaceRef !== undefined) {
        try {
          await workspaceCleanup.cleanupWorkspace({
            workspaceRef,
            executionScopeKey: state.executionScopeKey,
            requestCorrelationId: state.requestCorrelationId,
          });
        } catch {
          // Swallow after retries exhausted. Do not expose Activity errors/paths
          // into Workflow result/history, and do not overwrite committedTerminal.
        }
      }
      // Cancellation-owned run-local snapshot authorizations only.
      // ReadyForCommit retains accepted authorization through TA012.
      if (committedTerminal?.outcome === "cancelled") {
        try {
          await workspaceCleanup.cleanupCancellationSnapshotAuthorizations({
            executionScopeKey: state.executionScopeKey,
            requestCorrelationId: state.requestCorrelationId,
          });
        } catch {
          // Swallow after retries exhausted. Preserve CancelledResult.
        }
      }
    });
  }

  if (committedTerminal === undefined) {
    committedTerminal = buildFailedResult(
      identityFrom(state),
      "orchestration_invariant_failed",
    );
  }
  committedTerminal = attachUsage(committedTerminal);

  state = closeWithOutcome(
    state,
    committedTerminal.outcome,
    terminalStageFor(committedTerminal),
  );
  return committedTerminal;
}

async function runLegacyCancellationStub(
  getState: () => RunTaskWorkflowState,
  setState: (state: RunTaskWorkflowState) => void,
): Promise<RunTaskResult> {
  try {
    await condition(() => getState().cancellationRequested);
  } catch (error) {
    if (!isCancellation(error)) {
      throw error;
    }
    setState(markCancellationRequested(getState()));
  }

  const result = toCancelledResult(getState());
  setState(closeWithOutcome(getState(), "cancelled", "CANCELLED"));
  return result;
}

async function runFullPipeline(args: {
  input: RunTaskInput;
  policy: OrchestrationPolicyV1;
  getState: () => RunTaskWorkflowState;
  setState: (state: RunTaskWorkflowState) => void;
  setWorkspaceRef: (ref: WorkspaceRef) => void;
  recordInvocation: (usage?: ModelInvocationResourceUsageV1) => void;
}): Promise<RunTaskResult> {
  const { input, policy, getState, setState, setWorkspaceRef, recordInvocation } =
    args;

  setState(setStage(getState(), "CONTEXT_LOADED"));
  const taskContext = await workspace.loadTaskContext({
    repositoryKey: input.repositoryKey,
    taskKey: input.taskKey,
    executionScopeKey: getState().executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
    agentPolicyVersion: input.policyVersion,
    ...(input.taskDefinitionAuthority !== undefined
      ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
      : {}),
  });
  ensureNotCancelled(getState());

  setState(setStage(getState(), "WORKSPACE_READY"));
  const workspaceRef = await workspace.prepareWorkspace({
    repositoryKey: input.repositoryKey,
    baseRevision: input.baseRevision,
    executionScopeKey: getState().executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });
  setWorkspaceRef(workspaceRef);
  ensureNotCancelled(getState());

  let pendingCorrection: CorrectionTrigger | undefined;
  let hasReachedReview = false;

  for (;;) {
    ensureNotCancelled(getState());

    const execution = pendingCorrection
      ? await runModelWithRenderBudget({
          mode: "correction",
          trigger: pendingCorrection,
          workspaceRef,
          input,
          policy,
          getState,
          setState,
          recordInvocation,
        })
      : await runModelWithRenderBudget({
          mode: "executor",
          workspaceRef,
          input,
          policy,
          getState,
          setState,
          recordInvocation,
        });
    pendingCorrection = undefined;

    if (execution.kind === "failed") {
      return execution.result;
    }

    let source: ImplementationSourceProvenance;
    let executionDraft: ArtifactBinding | null = null;
    let workspaceChange: ArtifactBinding | null = null;

    if (execution.stage.kind === "blocked") {
      noteBinding(getState, setState, execution.stage.blockerEvidence);
      setState(setStage(getState(), "MEASURE_REVISION"));
      const measurement = await workspace.measureWorkspaceRevision({
        workspaceRef,
        executionScopeKey: getState().executionScopeKey,
        taskKey: input.taskKey,
        requestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: getState().logicalImplementationAttempt,
      });
      noteBinding(getState, setState, measurement.measurement);
      ensureNotCancelled(getState());
      source = {
        kind: "executor_blocked",
        blockerEvidence: execution.stage.blockerEvidence,
        externalBlockCodes: execution.stage.externalBlockCodes,
        workspaceMeasurement: measurement,
      };
    } else {
      setState(setStage(getState(), "EXECUTION_DRAFTED"));
      noteBinding(getState, setState, execution.stage.executionDraft);
      noteBinding(getState, setState, execution.stage.workspaceChange);
      executionDraft = execution.stage.executionDraft;
      workspaceChange = execution.stage.workspaceChange;

      setState(setStage(getState(), "VALIDATION_RUNNING"));
      const validationResult = await validation.runValidation({
        workspaceRef,
        executionScopeKey: getState().executionScopeKey,
        taskKey: input.taskKey,
        requestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: getState().logicalImplementationAttempt,
        executionDraft: execution.stage.executionDraft,
        workspaceChange: execution.stage.workspaceChange,
        taskNamedCommands: [...taskContext.taskNamedCommands],
      });
      noteBinding(getState, setState, validationResult.validationResult);
      ensureNotCancelled(getState());

      if (validationResult.kind === "failed_technical") {
        return buildFailedResult(
          identityFrom(getState()),
          "orchestration_invariant_failed",
          validationResult.validationResult,
        );
      }

      if (validationResult.kind === "failed_domain") {
        setState(setStage(getState(), "VALIDATION_FAILED"));
        const decision = tryAdmitCorrection(getState, setState, policy);
        if (decision.kind === "blocked") {
          return decision.result;
        }
        pendingCorrection = {
          kind: "validation_failed",
          validationResult: validationResult.validationResult,
          priorDraft: execution.stage.executionDraft,
        };
        continue;
      }

      setState(setStage(getState(), "VALIDATION_PASSED"));
      if (validationResult.kind === "blocked_external") {
        source = {
          kind: "validation",
          validationKind: "blocked_external",
          validationResult: validationResult.validationResult,
          treeRevision: validationResult.measuredTreeRevision,
          externalBlockCodes: validationResult.externalBlockCodes,
        };
      } else {
        source = {
          kind: "validation",
          validationKind: "passed",
          validationResult: validationResult.validationResult,
          treeRevision: validationResult.validatedTreeRevision,
        };
      }
    }

    const reviewOutcome = await assembleValidateAndReview({
      workspaceRef,
      input,
      taskContext,
      policy,
      source,
      executionDraft,
      workspaceChange,
      getState,
      setState,
      hasReachedReview,
      setHasReachedReview: (v) => {
        hasReachedReview = v;
      },
      recordInvocation,
    });

    if (reviewOutcome.kind === "continue_correction") {
      pendingCorrection = reviewOutcome.trigger;
      continue;
    }
    return reviewOutcome.result;
  }
}

async function runModelWithRenderBudget(args: {
  mode: "executor" | "correction";
  trigger?: CorrectionTrigger;
  workspaceRef: WorkspaceRef;
  input: RunTaskInput;
  policy: OrchestrationPolicyV1;
  getState: () => RunTaskWorkflowState;
  setState: (state: RunTaskWorkflowState) => void;
  recordInvocation: (usage?: ModelInvocationResourceUsageV1) => void;
}): Promise<
  | { kind: "ok"; stage: DraftOrBlocked }
  | { kind: "failed"; result: RunTaskResult }
> {
  const { mode, workspaceRef, input, policy, getState, setState, recordInvocation } =
    args;
  for (;;) {
    ensureNotCancelled(getState());
    setState(
      setStage(
        getState(),
        mode === "correction" ? "CORRECTION_RUNNING" : "EXECUTOR_RUNNING",
      ),
    );
    setState(
      withExecutorRenderAttempt(getState(), getState().executorRenderAttempt),
    );

    let stage: ExecutionStageResult;
    try {
      stage =
        mode === "correction"
          ? await executor.runCorrection({
              workspaceRef,
              executionScopeKey: getState().executionScopeKey,
              taskKey: input.taskKey,
              requestCorrelationId: input.requestCorrelationId,
              logicalImplementationAttempt:
                getState().logicalImplementationAttempt,
              renderAttempt: getState().executorRenderAttempt,
              agentPolicyVersion: input.policyVersion,
              ...(input.recoveryContext !== undefined
                ? { recoveryContext: input.recoveryContext }
                : {}),
              trigger: args.trigger!,
              ...(input.taskDefinitionAuthority !== undefined
                ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
                : {}),
            })
          : await executor.runExecutor({
              workspaceRef,
              executionScopeKey: getState().executionScopeKey,
              taskKey: input.taskKey,
              requestCorrelationId: input.requestCorrelationId,
              logicalImplementationAttempt:
                getState().logicalImplementationAttempt,
              renderAttempt: getState().executorRenderAttempt,
              agentPolicyVersion: input.policyVersion,
              ...(input.recoveryContext !== undefined
                ? { recoveryContext: input.recoveryContext }
                : {}),
              ...(input.taskDefinitionAuthority !== undefined
                ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
                : {}),
            });
    } catch (error) {
      recordInvocation(undefined);
      throw error;
    }
    recordInvocation(stage.resourceUsage);

    if (stage.kind === "render_invalid") {
      if (
        !canRetryExecutorRender({
          renderAttempt: getState().executorRenderAttempt,
          policy,
        })
      ) {
        return {
          kind: "failed",
          result: buildFailedResult(
            identityFrom(getState()),
            "execution_draft_invalid",
          ),
        };
      }
      setState(
        withExecutorRenderAttempt(
          getState(),
          getState().executorRenderAttempt + 1,
        ),
      );
      continue;
    }
    return { kind: "ok", stage };
  }
}

async function assembleValidateAndReview(args: {
  workspaceRef: WorkspaceRef;
  input: RunTaskInput;
  taskContext: TrustedTaskContext;
  policy: OrchestrationPolicyV1;
  source: ImplementationSourceProvenance;
  executionDraft: ArtifactBinding | null;
  workspaceChange: ArtifactBinding | null;
  getState: () => RunTaskWorkflowState;
  setState: (state: RunTaskWorkflowState) => void;
  hasReachedReview: boolean;
  setHasReachedReview: (v: boolean) => void;
  recordInvocation: (usage?: ModelInvocationResourceUsageV1) => void;
}): Promise<
  | { kind: "terminal"; result: RunTaskResult }
  | { kind: "continue_correction"; trigger: CorrectionTrigger }
> {
  const {
    workspaceRef,
    input,
    taskContext,
    policy,
    source,
    executionDraft,
    workspaceChange,
    getState,
    setState,
    hasReachedReview,
    setHasReachedReview,
    recordInvocation,
  } = args;

  setState(setStage(getState(), "IMPLEMENTATION_ASSEMBLING"));
  const candidate = await validation.assembleImplementationReport({
    executionScopeKey: getState().executionScopeKey,
    taskKey: input.taskKey,
    reportTaskId: taskContext.reportTaskId,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: getState().logicalImplementationAttempt,
    source,
    executionDraft,
    workspaceChange,
    observedPolicyVersion: input.policyVersion,
  });
  noteBinding(getState, setState, candidate.report);
  ensureNotCancelled(getState());

  setState(setStage(getState(), "IMPLEMENTATION_REPORT_VALIDATING"));
  const implValidated = await reportValidator.validateImplementationReport({
    candidate,
    expectedSource: source,
    expectedExecutionScopeKey: getState().executionScopeKey,
    expectedTreeRevision: treeRevisionFromSource(source),
    expectedTaskKey: input.taskKey,
    expectedReportTaskId: taskContext.reportTaskId,
    expectedRequestCorrelationId: input.requestCorrelationId,
    expectedLogicalImplementationAttempt:
      getState().logicalImplementationAttempt,
    expectedAgentPolicyVersion: input.policyVersion,
  });
  if (implValidated.kind === "rejected") {
    return {
      kind: "terminal",
      result: buildFailedResult(identityFrom(getState()), implValidated.code),
    };
  }

  const implementation = implValidated.implementation;
  setState(setStage(getState(), "IMPLEMENTATION_REPORTED"));

  if (hasReachedReview) {
    setState({
      ...getState(),
      logicalReviewAttempt: getState().logicalReviewAttempt + 1,
      reviewerRenderAttempt: 0,
      renderAttempt: 0,
    });
  } else {
    setHasReachedReview(true);
    setState(withReviewerRenderAttempt(getState(), 0));
  }

  setState(setStage(getState(), "REVIEW_SNAPSHOT_PREPARING"));
  const reviewSnapshotRef = await workspace.prepareReviewSnapshot({
    workspaceRef,
    treeRevision: implementation.validatedTreeRevision,
    implementationReport: implementation.report,
    executionScopeKey: getState().executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalReviewAttempt: getState().logicalReviewAttempt,
  });
  ensureNotCancelled(getState());

  for (;;) {
    ensureNotCancelled(getState());
    setState(
      withReviewerRenderAttempt(getState(), getState().reviewerRenderAttempt),
    );
    setState(setStage(getState(), "REVIEW_RUNNING"));
    let candidateReview: Awaited<ReturnType<typeof reviewer.runReviewer>>;
    try {
      candidateReview = await reviewer.runReviewer({
        implementation,
        reviewSnapshotRef,
        evidenceSet: implementation.reviewerEvidenceSet,
        executionScopeKey: getState().executionScopeKey,
        taskKey: input.taskKey,
        requestCorrelationId: input.requestCorrelationId,
        logicalReviewAttempt: getState().logicalReviewAttempt,
        renderAttempt: getState().reviewerRenderAttempt,
      });
    } catch (error) {
      recordInvocation(undefined);
      throw error;
    }
    recordInvocation(candidateReview.resourceUsage);
    noteBinding(getState, setState, candidateReview.review);

    setState(setStage(getState(), "REVIEW_RESULT_VALIDATING"));
    const reviewValidated = await reportValidator.validateReviewResult({
      candidate: candidateReview,
      expectedImplementationReport: implementation.report,
      expectedEvidenceSetDigest: implementation.reviewerEvidenceSet.digest,
      expectedReviewSnapshotRef: reviewSnapshotRef,
      expectedExecutionScopeKey: getState().executionScopeKey,
      expectedTreeRevision: implementation.validatedTreeRevision,
      expectedPolicyVersion: input.policyVersion,
      expectedTaskKey: input.taskKey,
      expectedReportTaskId: taskContext.reportTaskId,
      expectedRequestCorrelationId: input.requestCorrelationId,
      expectedLogicalReviewAttempt: getState().logicalReviewAttempt,
      expectedRenderAttempt: getState().reviewerRenderAttempt,
      ...(implementation.status === "blocked"
        ? {
            expectedExternalBlockCodes:
              implementation.declaredExternalBlockCodes,
          }
        : {}),
    });

    if (reviewValidated.kind === "rejected") {
      if (
        reviewValidated.code === "review_result_invalid" &&
        canRetryReviewerRender({
          renderAttempt: getState().reviewerRenderAttempt,
          policy,
        })
      ) {
        setState(
          withReviewerRenderAttempt(
            getState(),
            getState().reviewerRenderAttempt + 1,
          ),
        );
        continue;
      }
      return {
        kind: "terminal",
        result: buildFailedResult(
          identityFrom(getState()),
          reviewValidated.code,
        ),
      };
    }

    const review = reviewValidated.review;

    if (review.verdict === "accepted") {
      if (implementation.status !== "completed") {
        return {
          kind: "terminal",
          result: buildFailedResult(
            identityFrom(getState()),
            "orchestration_invariant_failed",
          ),
        };
      }
      setState(setStage(getState(), "ACCEPTED"));
      const ready = buildReadyForCommitResult({
        ...identityFrom(getState()),
        logicalImplementationAttempt: getState().logicalImplementationAttempt,
        logicalReviewAttempt: getState().logicalReviewAttempt,
        reviewerRenderAttempt: getState().reviewerRenderAttempt,
        implementation:
          implementation as ValidatedCompletedImplementationReport,
        review,
        currentReviewSnapshotRef: reviewSnapshotRef,
        currentWorkspaceRef: workspaceRef,
        orchestrationPolicy: policy,
        agentPolicyVersion: input.policyVersion,
      });
      if (ready.outcome === "ready_for_commit") {
        setState(setStage(getState(), "READY_FOR_COMMIT"));
      }
      return { kind: "terminal", result: ready };
    }

    if (review.verdict === "blocked") {
      if (implementation.status !== "blocked") {
        return {
          kind: "terminal",
          result: buildFailedResult(
            identityFrom(getState()),
            "review_result_invalid",
          ),
        };
      }
      const blocked = buildExternalBlockedResult({
        ...identityFrom(getState()),
        logicalImplementationAttempt: getState().logicalImplementationAttempt,
        logicalReviewAttempt: getState().logicalReviewAttempt,
        reviewerRenderAttempt: getState().reviewerRenderAttempt,
        implementation,
        review,
        currentReviewSnapshotRef: reviewSnapshotRef,
        currentWorkspaceRef: workspaceRef,
        orchestrationPolicy: policy,
        agentPolicyVersion: input.policyVersion,
      });
      return { kind: "terminal", result: blocked };
    }

    setState(setStage(getState(), "CHANGES_REQUIRED"));
    const decision = tryAdmitCorrection(getState, setState, policy);
    if (decision.kind === "blocked") {
      return { kind: "terminal", result: decision.result };
    }
    return {
      kind: "continue_correction",
      trigger: {
        kind: "changes_required",
        implementationReport: implementation.report,
        reviewResult: review.review,
      },
    };
  }
}

function tryAdmitCorrection(
  getState: () => RunTaskWorkflowState,
  setState: (state: RunTaskWorkflowState) => void,
  policy: OrchestrationPolicyV1,
):
  | { kind: "admitted" }
  | { kind: "blocked"; result: RunTaskResult } {
  const admission = admitCorrection({
    counters: {
      correctionAttempts: getState().correctionAttempts,
      logicalImplementationAttempt: getState().logicalImplementationAttempt,
      executorRenderAttempt: getState().executorRenderAttempt,
    },
    policy,
  });
  if (admission.kind === "limit_blocked") {
    setState({
      ...getState(),
      correctionAttempts: admission.attempts,
    });
    return {
      kind: "blocked",
      result: buildCorrectionLimitBlockedResult({
        ...identityFrom(getState()),
        correctionAttempts: admission.attempts,
      }),
    };
  }
  setState({
    ...getState(),
    correctionAttempts: admission.next.correctionAttempts,
    logicalImplementationAttempt: admission.next.logicalImplementationAttempt,
    executorRenderAttempt: admission.next.executorRenderAttempt,
    renderAttempt: admission.next.executorRenderAttempt,
  });
  return { kind: "admitted" };
}

function resolveAcceptedOrchestrationPolicy(
  version: RunTaskInput["orchestrationPolicyVersion"],
): OrchestrationPolicyV1 {
  if (!isReplayCompatibleOrchestrationPolicyVersion(version)) {
    throw ApplicationFailure.nonRetryable(
      "unsupported orchestration policy version",
      "orchestration_invariant_failed",
    );
  }
  return resolveOrchestrationPolicy(version);
}

function treeRevisionFromSource(source: ImplementationSourceProvenance) {
  if (source.kind === "validation") {
    return source.treeRevision;
  }
  return source.workspaceMeasurement.treeRevision;
}

function identityFrom(state: RunTaskWorkflowState) {
  return {
    executionScopeKey: state.executionScopeKey,
    taskKey: state.taskKey,
    requestCorrelationId: state.requestCorrelationId,
    correctionAttempts: state.correctionAttempts,
  };
}

function noteBinding(
  getState: () => RunTaskWorkflowState,
  setState: (state: RunTaskWorkflowState) => void,
  binding: ArtifactBinding,
): void {
  setState(recordArtifactRef(getState(), binding.ref as ArtifactRef));
}

function ensureNotCancelled(state: RunTaskWorkflowState): void {
  if (state.cancellationRequested) {
    throw new CancelledFailure("cancellation requested");
  }
}

function extractBoundaryFailureCode(
  error: unknown,
): WorkflowFailureCode | null {
  if (!(error instanceof ActivityFailure)) {
    return null;
  }
  const cause = error.cause;
  if (
    !(cause instanceof ApplicationFailure) ||
    typeof cause.type !== "string"
  ) {
    return null;
  }
  const allowed: readonly string[] = [
    "implementation_report_invalid",
    "review_result_invalid",
    "execution_draft_invalid",
    "artifact_digest_mismatch",
    "review_revision_mismatch",
    "orchestration_invariant_failed",
    "correlation_id_reused",
    "agent_policy_unavailable",
    "agent_policy_version_mismatch",
    "executor_attempt_interrupted",
  ];
  if (!allowed.includes(cause.type)) {
    return null;
  }
  return cause.type as WorkflowFailureCode;
}

function terminalStageFor(
  result: RunTaskResult,
): RunTaskWorkflowState["stage"] {
  switch (result.outcome) {
    case "ready_for_commit":
      return "READY_FOR_COMMIT";
    case "blocked":
      return "BLOCKED";
    case "cancelled":
      return "CANCELLED";
    case "failed":
      return "FAILED";
    default: {
      const _exhaustive: never = result;
      return _exhaustive;
    }
  }
}
