import {
  ActivityFailure,
  ApplicationFailure,
  CancellationScope,
  CancelledFailure,
  TimeoutFailure,
  condition,
  isCancellation,
  patched,
  setHandler,
  workflowInfo,
} from "@temporalio/workflow";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type {
  ArtifactRef,
  ExecutionScopeKey,
  RunTaskInput,
  TaskContinuationScope,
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
import type { SnapshotObjectRef } from "../contracts/review.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import type { TrustedTaskContext } from "../contracts/task-context.js";
import type { ValidatedCompletedImplementationReport } from "../contracts/validation.js";
import { decodeRunTaskWorkflowInput } from "../decode/input.js";
import { verificationAuthorityFields } from "../plan/verification-authority.js";
import {
  admitCorrection,
  canRetryExecutorRender,
  canRetryReviewerRender,
} from "../pure/correction-admission.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { canReuseTaskContinuationScope } from "../pure/task-continuation-scope.js";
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
  validationRun,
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
export const TASK_CONTINUATION_PATCH = "task-continuation-v1";
const VALIDATION_SINGLE_ATTEMPT_PATCH = "validation-single-attempt-v1";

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
  const continuationEnabled = patched(TASK_CONTINUATION_PATCH);

  const policy = resolveAcceptedOrchestrationPolicy(
    input.orchestrationPolicyVersion,
  );
  let workspaceRef: WorkspaceRef | undefined;
  let committedTerminal: RunTaskResult | undefined;
  let lastDraft: { executionDraft: ArtifactBinding; workspaceChange: ArtifactBinding; snapshot: SnapshotObjectRef } | undefined;
  let lastValidation: { result: ArtifactBinding; treeRevision: string } | undefined;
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
        setLastDraft: (draft) => { lastDraft = draft; },
        setLastValidation: (validation) => { lastValidation = validation; },
        continuationEnabled,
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
      const cancellationAuthCleanupRequired = committedTerminal?.outcome === "cancelled";
      if (workspaceRef !== undefined) {
        let snapshotCaptured = false;
        if (continuationEnabled && committedTerminal !== undefined && committedTerminal.outcome !== "ready_for_commit" &&
            input.taskDefinitionAuthority !== undefined) {
          try {
            const snapshot = await workspace.captureTaskContinuation({
              workspaceRef,
              executionScopeKey: state.executionScopeKey,
              requestCorrelationId: state.requestCorrelationId,
              checkpointId: "terminal",
            });
            const continuationScope: TaskContinuationScope = {
              schemaVersion: "task-continuation-scope/1",
              sourceExecutionScopeKey: state.executionScopeKey,
              sourceBaseRevision: input.baseRevision,
              taskKey: input.taskKey,
              sourceTreeRevision: snapshot.treeRevision,
              sourceDefinitionDigest: input.taskDefinitionAuthority.definitionDigest,
              agentPolicyVersion: input.policyVersion,
              snapshot,
              ...(lastDraft !== undefined ? {
                draftSnapshot: lastDraft.snapshot,
                executionDraft: lastDraft.executionDraft,
                workspaceChange: lastDraft.workspaceChange,
              } : {}),
              ...(lastDraft !== undefined && lastValidation?.treeRevision === snapshot.treeRevision ? {
                validatedSnapshot: snapshot,
                validationResult: lastValidation.result,
              } : {}),
            };
            committedTerminal = { ...committedTerminal, continuationScope };
            snapshotCaptured = true;
          } catch {
            // Never invite another model invocation with no durable handoff.
            // Preserve the owned worktree for operator recovery.
            committedTerminal = buildFailedResult(
              identityFrom(state),
              "orchestration_invariant_failed",
            );
          }
        }
        try {
          if (!continuationEnabled || committedTerminal?.outcome === "ready_for_commit" ||
              input.taskDefinitionAuthority === undefined || snapshotCaptured) {
            await workspaceCleanup.cleanupWorkspace({
              workspaceRef,
              executionScopeKey: state.executionScopeKey,
              requestCorrelationId: state.requestCorrelationId,
            });
          }
        } catch {
          // Swallow after retries exhausted. Do not expose Activity errors/paths
          // into Workflow result/history, and do not overwrite committedTerminal.
        }
      }
      // Cancellation-owned run-local snapshot authorizations only.
      // ReadyForCommit retains accepted authorization through TA012.
      if (cancellationAuthCleanupRequired) {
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
  setLastDraft: (draft: { executionDraft: ArtifactBinding; workspaceChange: ArtifactBinding; snapshot: SnapshotObjectRef } | undefined) => void;
  setLastValidation: (validation: { result: ArtifactBinding; treeRevision: string } | undefined) => void;
  continuationEnabled: boolean;
  recordInvocation: (usage?: ModelInvocationResourceUsageV1) => void;
}): Promise<RunTaskResult> {
  const { input, policy, getState, setState, setWorkspaceRef, setLastDraft, setLastValidation, continuationEnabled, recordInvocation } =
    args;

  setState(setStage(getState(), "CONTEXT_LOADED"));
  const frozenVerificationAuthority = verificationAuthorityFields(
    input.verificationAuthority,
  );
  const taskContext = await workspace.loadTaskContext({
    repositoryKey: input.repositoryKey,
    taskKey: input.taskKey,
    executionScopeKey: getState().executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
    agentPolicyVersion: input.policyVersion,
    ...(input.taskDefinitionAuthority !== undefined
      ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
      : {}),
    ...frozenVerificationAuthority,
  });
  ensureNotCancelled(getState());

  setState(setStage(getState(), "WORKSPACE_READY"));
  // History-backed opt-in keeps pre-feature-scoping activity inputs replayable.
  const trackingAuthority = patched("feature-scoped-completion-tracking-v1") &&
    input.taskDefinitionAuthority !== undefined
    ? { taskDefinitionAuthority: input.taskDefinitionAuthority } : {};
  const workspaceRef = await workspace.prepareWorkspace({
    ...trackingAuthority,
    repositoryKey: input.repositoryKey,
    baseRevision: input.baseRevision,
    executionScopeKey: getState().executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });
  setWorkspaceRef(workspaceRef);
  ensureNotCancelled(getState());

  const prior = input.recoveryContext?.continuationScope;
  let restoredDraft: DraftOrBlocked | undefined;
  let restoredValidation: { snapshot: SnapshotObjectRef; result: ArtifactBinding; sourceScope: ExecutionScopeKey } | undefined;
  if (continuationEnabled && prior !== undefined) {
    if (input.taskDefinitionAuthority === undefined ||
        !canReuseTaskContinuationScope({
          scope: prior,
          previousExecutionScopeKey: input.recoveryContext!.previousExecutionScopeKey,
          baseRevision: input.baseRevision,
          taskKey: input.taskKey,
          definitionDigest: input.taskDefinitionAuthority.definitionDigest,
          agentPolicyVersion: input.policyVersion,
        })) {
      throw ApplicationFailure.nonRetryable("continuation authority mismatch", "orchestration_invariant_failed");
    }
    const resumeSnapshot = prior.draftSnapshot ?? prior.snapshot;
    const restored = await workspace.restoreTaskContinuation({
      workspaceRef,
      executionScopeKey: getState().executionScopeKey,
      requestCorrelationId: input.requestCorrelationId,
      sourceBaseRevision: prior.sourceBaseRevision,
      snapshot: resumeSnapshot,
    });
    if (restored.restoredTreeRevision !== resumeSnapshot.treeRevision) {
      throw ApplicationFailure.nonRetryable("continuation tree mismatch", "orchestration_invariant_failed");
    }
    if (prior.executionDraft !== undefined && prior.workspaceChange !== undefined) {
      const imported = await executor.importContinuationDraft({
        workspaceRef,
        executionScopeKey: getState().executionScopeKey,
        requestCorrelationId: input.requestCorrelationId,
        sourceExecutionScopeKey: prior.sourceExecutionScopeKey,
        sourceTreeRevision: resumeSnapshot.treeRevision,
        executionDraft: prior.executionDraft,
        workspaceChange: prior.workspaceChange,
      });
      if (imported.kind !== "draft_ready") {
        throw ApplicationFailure.nonRetryable("continuation draft import failed", "orchestration_invariant_failed");
      }
      restoredDraft = imported;
      if (prior.validatedSnapshot !== undefined && prior.validationResult !== undefined) {
        restoredValidation = {
          snapshot: prior.validatedSnapshot,
          result: prior.validationResult,
          sourceScope: prior.sourceExecutionScopeKey,
        };
      }
    }
  }

  let pendingCorrection: CorrectionTrigger | undefined;
  let hasReachedReview = false;
  let priorReviewResult: ArtifactBinding | undefined;

  for (;;) {
    ensureNotCancelled(getState());

    if (pendingCorrection !== undefined) {
      setLastDraft(undefined);
      setLastValidation(undefined);
    }

    const execution = restoredDraft !== undefined && pendingCorrection === undefined
      ? { kind: "ok" as const, stage: restoredDraft }
      : pendingCorrection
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
    restoredDraft = undefined;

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
        ...trackingAuthority,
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
      let draftTreeRevision: string | undefined;
      if (continuationEnabled && input.taskDefinitionAuthority !== undefined) {
        const checkpoint = await workspace.captureTaskContinuation({
          workspaceRef,
          executionScopeKey: getState().executionScopeKey,
          requestCorrelationId: input.requestCorrelationId,
          checkpointId: "post-executor",
        });
        setLastDraft({
          executionDraft,
          workspaceChange,
          snapshot: checkpoint,
        });
        draftTreeRevision = checkpoint.treeRevision;
      }

      setState(setStage(getState(), "VALIDATION_RUNNING"));
      const validationInput = {
        workspaceRef,
        executionScopeKey: getState().executionScopeKey,
        taskKey: input.taskKey,
        requestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: getState().logicalImplementationAttempt,
        executionDraft: execution.stage.executionDraft,
        workspaceChange: execution.stage.workspaceChange,
        taskNamedCommands: [...taskContext.taskNamedCommands],
        ...frozenVerificationAuthority,
      };
      let validationResult;
      if (restoredValidation !== undefined) {
        if (draftTreeRevision === undefined) {
          throw ApplicationFailure.nonRetryable("continuation checkpoint missing", "orchestration_invariant_failed");
        }
        validationResult = await validation.importContinuationValidation({
          workspaceRef,
          executionScopeKey: getState().executionScopeKey,
          requestCorrelationId: input.requestCorrelationId,
          sourceExecutionScopeKey: restoredValidation.sourceScope,
          draftTreeRevision,
          validatedTreeRevision: restoredValidation.snapshot.treeRevision,
          sourceValidationResult: restoredValidation.result,
          executionDraft: execution.stage.executionDraft,
          workspaceChange: execution.stage.workspaceChange,
          taskNamedCommands: [...taskContext.taskNamedCommands],
          ...frozenVerificationAuthority,
        });
        const restored = await workspace.restoreTaskContinuation({
          workspaceRef,
          executionScopeKey: getState().executionScopeKey,
          requestCorrelationId: input.requestCorrelationId,
          sourceBaseRevision: input.baseRevision,
          snapshot: restoredValidation.snapshot,
        });
        if (restored.restoredTreeRevision !== restoredValidation.snapshot.treeRevision) {
          throw ApplicationFailure.nonRetryable("validated continuation tree mismatch", "orchestration_invariant_failed");
        }
        restoredValidation = undefined;
      } else {
        const singleAttempt = patched(VALIDATION_SINGLE_ATTEMPT_PATCH);
        try {
          validationResult = await (singleAttempt ? validationRun : validation).runValidation(validationInput);
        } catch (error) {
          if (singleAttempt && error instanceof ActivityFailure && error.cause instanceof TimeoutFailure) {
            return buildFailedResult(identityFrom(getState()), "task_environment_unavailable");
          }
          throw error;
        }
      }
      noteBinding(getState, setState, validationResult.validationResult);
      if (validationResult.kind === "passed") {
        setLastValidation({
          result: validationResult.validationResult,
          treeRevision: validationResult.validatedTreeRevision,
        });
      }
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
          setLastDraft(undefined);
          setLastValidation(undefined);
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
      priorReviewResult,
    });

    if (reviewOutcome.kind === "continue_correction") {
      pendingCorrection = reviewOutcome.trigger;
      if (reviewOutcome.trigger.kind === "changes_required") {
        priorReviewResult = reviewOutcome.trigger.reviewResult;
      }
      continue;
    }
    if (reviewOutcome.result.outcome === "blocked" && reviewOutcome.result.kind === "correction_limit") {
      setLastDraft(undefined);
      setLastValidation(undefined);
    }
    if (reviewOutcome.result.outcome === "failed" &&
        reviewOutcome.result.workflowFailureCode === "implementation_report_invalid") {
      // Reassembling the same invalid report from the same draft cannot heal it.
      setLastDraft(undefined);
      setLastValidation(undefined);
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
  priorReviewResult: ArtifactBinding | undefined;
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
    priorReviewResult,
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
        ...(getState().correctionAttempts >= policy.maxCorrectionAttempts
          ? { finalReviewRound: true as const }
          : {}),
        ...(priorReviewResult !== undefined ? { priorReviewResult } : {}),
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
    "task_environment_unavailable",
    "executor_attempt_interrupted",
    "reviewer_attempt_interrupted",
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
