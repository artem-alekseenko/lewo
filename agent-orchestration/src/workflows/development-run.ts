/**
 * DevelopmentRunWorkflow — TA016/TA017/TA019 campaign supervisor.
 *
 * TA016 (histories without TA017 patch):
 *   select → prove → RunTask → ReadyForExplicitCommit | non-success → close
 *
 * TA017 (patched `ta017-autonomous-loop-v1`):
 *   ReadyForCommit → CommitTaskWorkflow (irreversible settlement scope)
 *   → TrustedTaskCompletion → Continue-As-New (one completion per Run)
 *   or campaign completed / cancelled-after-commit
 *
 * TA019 (patched `ta019-resumable-campaign-v1`):
 *   - optional trusted completionBaseline (adopt path; never TrustedTaskCompletion)
 *   - operator pause/resume at safe boundaries
 *   - retry-safe blocked/failed → PAUSED (resumable) instead of campaign close
 *
 * TA028 (same TA019 resumable path; no new patch marker):
 *   After CommitTask + TrustedTaskCompletion + TA025 checkout proof + any
 *   latched operator pause, evaluate phase-boundary stop policy against the
 *   already-selected next eligible task. Same frozen phaseKey → Continue-As-New.
 *   Different phaseKey → PAUSED phase_boundary (zero next-phase RunTask until
 *   existing development:resume). Pre-TA028 snapshots without phaseKey continue
 *   (no manufactured phase proof). One RunTask still equals one product task.
 *
 * Cancellation semantics:
 * - Before autonomous commit settlement begins: campaign may close via the
 *   RunTask await path without starting CommitTask.
 * - Once ReadyForCommit is accepted and CommitTask settlement begins, the
 *   supervisor MUST NOT close until that exact CommitTask child is terminal.
 */

import {
  ApplicationFailure,
  CancellationScope,
  ChildWorkflowFailure,
  condition,
  continueAsNew,
  isCancellation,
  patched,
  setHandler,
  startChild,
  uuid4,
  workflowInfo,
} from "@temporalio/workflow";
import type { CommitTaskInput, CommitTaskResult } from "../contracts/commit.js";
import type {
  DevelopmentRunCheckpoint,
  DevelopmentRunInput,
  DevelopmentRunPauseReason,
  DevelopmentRunPhaseBoundary,
  DevelopmentRunResult,
  DevelopmentRunStage,
  DevelopmentRunStatus,
  TrustedDevelopmentCompletionBaselineV1,
  TrustedTaskCompletion,
  TrustedTaskExecutionAuthority,
} from "../contracts/development-run.js";
import type { CampaignTaskBatchStateV1 } from "../contracts/campaign-task-batch.js";
import type { DevelopmentRuntimeIdentityDigest } from "../contracts/development-runtime-identity.js";
import {
  TA017_AUTONOMOUS_LOOP_PATCH,
  TA019_RESUMABLE_CAMPAIGN_PATCH,
  TA020_CAMPAIGN_RUN_TASK_ID_PATCH,
  TA025_CHECKOUT_SYNC_PATCH,
  TA026_RUNTIME_IDENTITY_PATCH,
} from "../contracts/development-run.js";
import {
  TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
  TA030_RESOURCE_BUDGET_PATCH,
  type CampaignResourceBudgetStateV1,
  type DevelopmentRunResourceBudgetStatus,
} from "../contracts/campaign-resource-budget.js";
import { assertNativeCurrentOrchestrationPolicy } from "./orchestration-policy-authority.js";
import type { RunTaskInput, TreeRevision } from "../contracts/identifiers.js";
import { decodeTrustedTaskExecutionAuthority } from "../decode/development-run.js";
import {
  decodeCommitTaskResult,
  hasExplicitCheckoutSynchronization,
} from "../decode/commit.js";
import { decodeRunTaskResult } from "../decode/results.js";
import type { RunTaskResult } from "../contracts/results.js";
import { decodeSetDevelopmentRunBudgetCapInput } from "../decode/campaign-resource-budget.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import { verificationAuthorityFields } from "../plan/verification-authority.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { buildCommitWorkflowId } from "../pure/commit-workflow-id.js";
import {
  assertCommitTaskResultProvenance,
  CommitTaskResultProvenanceError,
} from "../pure/commit-task-result-provenance.js";
import { projectBaselineForEligibility } from "../pure/development-completion-baseline.js";
import {
  buildDevelopmentRunCheckpoint,
  checkpointCompletionBaseline,
  checkpointRequiredRuntimeIdentity,
  checkpointResourceBudget,
  checkpointTaskBatch,
  checkpointPhaseWindow,
  DevelopmentRunCheckpointError,
} from "../pure/development-run-checkpoint.js";
import {
  createCampaignTaskBatch,
  incrementCampaignTaskBatch,
  resetCampaignTaskBatch,
  toCampaignTaskBatchStatus,
} from "../pure/campaign-task-batch.js";
import type { CampaignPhaseWindowStateV1 } from "../contracts/campaign-phase-window.js";
import { createCampaignPhaseWindow, incrementCampaignPhaseWindow, resetCampaignPhaseWindow } from "../pure/campaign-phase-window.js";
import {
  DevelopmentRunPayloadCapacityError,
  proveDevelopmentRunCampaignPayloadCapacity,
} from "../pure/development-run-payload-capacity.js";
import {
  classifyDevelopmentRunInvocation,
  DevelopmentRunInvocationError,
} from "../pure/development-run-invocation.js";
import {
  applyAbsoluteBudgetCapUpdate,
  foldSettledRunTaskUsage,
  freezeInitialBudgetState,
  toResourceBudgetStatus,
  withAppliedCap,
} from "../pure/campaign-resource-budget.js";
import {
  CampaignContinuationPolicyError,
  evaluateCampaignContinuationPolicy,
} from "../pure/development-run-continuation-policy.js";
import {
  classifyBlockedForResume,
  classifyFailedForResume,
} from "../pure/development-run-resume-classification.js";
import {
  buildDevelopmentRunBlockedResult,
  buildDevelopmentRunCampaignCompletedResult,
  buildDevelopmentRunCancelledAfterCommitResult,
  buildDevelopmentRunCancelledResult,
  buildDevelopmentRunCommitFailedResult,
  buildDevelopmentRunSupervisorFailedResult,
  buildDevelopmentRunTaskFailedResult,
  buildReadyForExplicitCommitResult,
} from "../pure/development-run-terminal.js";
import {
  assertDevelopmentRunWorkflowIdMatches,
  buildDevelopmentRunWorkflowId,
} from "../pure/development-run-workflow-id.js";
import {
  buildTrustedTaskCompletion,
  projectCompletionForEligibility,
} from "../pure/trusted-task-completion.js";
import { buildWorkflowId } from "../pure/workflow-id.js";
import { buildDevelopmentRunTaskWorkflowId } from "../pure/development-run-task-workflow-id.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { plan, commitCheckout } from "./activity-proxies.js";
import {
  getDevelopmentRunStatus,
  requestDevelopmentRunPause,
  requestDevelopmentRunResume,
  setDevelopmentRunBudgetCap,
} from "./definitions.js";
import { CommitTaskWorkflow } from "./commit-task.js";
import { RunTaskWorkflow } from "./run-task.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import type {
  AgentPolicyVersion,
  OrchestrationPolicyVersion,
} from "../contracts/enums.js";
import type { TaskRecoveryContext } from "../contracts/identifiers.js";

interface DevelopmentRunState {
  stage: DevelopmentRunStage;
  planDigest: DevelopmentRunInput["plan"]["planDigest"];
  activeTaskKey: string | null;
  sourceRunTaskWorkflowId: string | null;
  sourceRunTaskFirstExecutionRunId: string | null;
  completedCount: number;
  executionBaseRevision: TreeRevision;
  commitWorkflowId: string | null;
  campaignStatus: "running" | "paused";
  baselineCompletedCount: number;
  autonomousCompletedCount: number;
  pauseReason: DevelopmentRunPauseReason | null;
  resumeAllowed: boolean;
  phaseBoundary: DevelopmentRunPhaseBoundary | null;
  resourceBudget: DevelopmentRunResourceBudgetStatus | null;
  taskBatch: ReturnType<typeof toCampaignTaskBatchStatus>;
}

interface CampaignContext {
  plan: TrustedPlanSnapshot;
  executionBaseRevision: TreeRevision;
  completed: readonly TrustedTaskCompletion[];
  completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: AgentPolicyVersion;
  runTaskRequestCorrelationId: string;
  autonomousCommitEnabled: boolean;
  resumableCampaignEnabled: boolean;
  /** TA025: pause when checkout sync fails after successful commit. */
  checkoutSyncEnabled: boolean;
  /** TA026: Activity-side live runtime identity assert when frozen input present. */
  runtimeIdentityBindingEnabled: boolean;
  requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest | null;
  /** When set, next attempt must select this exact taskKey (retry-safe resume). */
  forcedTaskKey: string | null;
  /** True after a closed prior RunTask for the forced task (ALLOW_DUPLICATE). */
  isTaskRetryAttempt: boolean;
  resourceBudgetEnabled: boolean;
  resourceBudget: CampaignResourceBudgetStateV1 | null;
  taskBatch: CampaignTaskBatchStateV1 | null;
  phaseWindow: CampaignPhaseWindowStateV1 | null;
  recoveryContext?: TaskRecoveryContext | undefined;
}

function baselineCount(
  baseline: TrustedDevelopmentCompletionBaselineV1 | null,
): number {
  return baseline?.tasks.length ?? 0;
}

function toStatus(state: DevelopmentRunState): DevelopmentRunStatus {
  return {
    stage: state.stage,
    planDigest: state.planDigest,
    activeTaskKey: state.activeTaskKey,
    sourceRunTaskWorkflowId: state.sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId: state.sourceRunTaskFirstExecutionRunId,
    completedCount: state.completedCount,
    executionBaseRevision: state.executionBaseRevision,
    commitWorkflowId: state.commitWorkflowId,
    campaignStatus: state.campaignStatus,
    baselineCompletedCount: state.baselineCompletedCount,
    autonomousCompletedCount: state.autonomousCompletedCount,
    pauseReason: state.pauseReason,
    resumeAllowed: state.resumeAllowed,
    phaseBoundary: state.phaseBoundary,
    resourceBudget: state.resourceBudget,
    taskBatch: state.taskBatch,
  };
}

function supervisorFail(
  ctx: CampaignContext,
  kind: Parameters<
    typeof buildDevelopmentRunSupervisorFailedResult
  >[0]["supervisorFailureKind"],
  extra?: {
    taskKey?: string;
    definitionDigest?: TrustedTaskExecutionAuthority["definitionDigest"];
    sourceRunTaskWorkflowId?: string;
    sourceRunTaskFirstExecutionRunId?: string;
    commitWorkflowId?: string;
  },
): DevelopmentRunResult {
  return buildDevelopmentRunSupervisorFailedResult({
    planDigest: ctx.plan.planDigest,
    sourceRepositoryKey: ctx.plan.sourceRepositoryKey,
    planSourceRevision: ctx.plan.planSourceRevision,
    sourcePlanLocator: ctx.plan.sourcePlanLocator,
    executionBaseRevision: ctx.executionBaseRevision,
    supervisorFailureKind: kind,
    ...extra,
  });
}

function eligibilityProjection(ctx: CampaignContext) {
  return [
    ...projectBaselineForEligibility(ctx.completionBaseline),
    ...ctx.completed.map(projectCompletionForEligibility),
  ];
}

function accountedTaskCount(ctx: CampaignContext): number {
  return baselineCount(ctx.completionBaseline) + ctx.completed.length;
}

function resourceBudgetStatusOf(
  budget: CampaignResourceBudgetStateV1 | null,
): DevelopmentRunResourceBudgetStatus | null {
  return budget === null ? null : toResourceBudgetStatus({ state: budget });
}

function isResourceBudgetPauseReason(
  reason: DevelopmentRunPauseReason | null,
): boolean {
  return (
    reason === "resource_budget_exhausted" ||
    reason === "resource_accounting_unproven" ||
    reason === "resource_budget_threshold_reached"
  );
}

function foldBudgetEnabledChildUsage(
  budget: CampaignResourceBudgetStateV1,
  childResult: RunTaskResult,
  workflowId: string,
  firstExecutionRunId: string,
):
  | { kind: "ok"; budget: CampaignResourceBudgetStateV1 }
  | { kind: "missing_required_usage" } {
  const folded = foldSettledRunTaskUsage({
    budget,
    childResourceUsage: childResult.resourceUsage,
    workflowId,
    firstExecutionRunId,
  });
  if (folded.kind === "missing_required_usage") {
    return folded;
  }
  return { kind: "ok", budget: folded.budget };
}

/**
 * Durable local campaign supervisor.
 */
export async function DevelopmentRunWorkflow(
  rawInput: unknown,
): Promise<DevelopmentRunResult> {
  // Record/observe version gates as the first Workflow commands so replay
  // placement is unambiguous (matches TA011 early-patch style).
  const autonomousCommitEnabled = patched(TA017_AUTONOMOUS_LOOP_PATCH);
  const resumableCampaignEnabled = patched(TA019_RESUMABLE_CAMPAIGN_PATCH);
  const checkoutSyncEnabled = patched(TA025_CHECKOUT_SYNC_PATCH);
  const runtimeIdentityBindingEnabled = patched(TA026_RUNTIME_IDENTITY_PATCH);
  const resourceBudgetEnabled = patched(TA030_RESOURCE_BUDGET_PATCH);
  // History-backed current-policy discriminator. New executions record the
  // marker and require 1.1.0. Pre-TA030 replay lacks the marker and keeps
  // frozen 1.0.0. Must stay with the other entry version gates.
  const currentPolicyAuthorityEnabled = patched(
    TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
  );

  const info = workflowInfo();
  let classified;
  try {
    classified = classifyDevelopmentRunInvocation({
      continuedFromExecutionRunId: info.continuedFromExecutionRunId,
      rawPayload: rawInput,
    });
  } catch (error) {
    const message =
      error instanceof DevelopmentRunInvocationError
        ? error.message
        : error instanceof Error
          ? error.message
          : "DevelopmentRun invocation classification failed";
    throw ApplicationFailure.nonRetryable(
      message,
      "orchestration_invariant_failed",
    );
  }

  if (classified.kind === "continuation") {
    const checkpoint: DevelopmentRunCheckpoint = classified.checkpoint;
    assertNativeCurrentOrchestrationPolicy(
      currentPolicyAuthorityEnabled,
      checkpoint.orchestrationPolicyVersion,
    );
    assertDevelopmentRunWorkflowIdMatches(
      info.workflowId,
      checkpoint.plan.sourceRepositoryKey,
      checkpoint.plan.planDigest,
    );
    const ctx: CampaignContext = {
      plan: checkpoint.plan,
      executionBaseRevision: checkpoint.executionBaseRevision,
      completed: checkpoint.completed,
      completionBaseline: checkpointCompletionBaseline(checkpoint),
      orchestrationPolicyVersion: checkpoint.orchestrationPolicyVersion,
      policyVersion: checkpoint.policyVersion,
      runTaskRequestCorrelationId: uuid4(),
      autonomousCommitEnabled,
      resumableCampaignEnabled,
      checkoutSyncEnabled,
      runtimeIdentityBindingEnabled,
      // TA026: preserve exact frozen identity from checkpoint v3.
      // Pre-TA026 v1/v2 checkpoints genuinely lack the field → null (replay).
      // Never synthesize null for a v3/malformed TA026 continuation (decode
      // already fail-closes missing/empty identity on v3).
      requiredRuntimeIdentity: checkpointRequiredRuntimeIdentity(checkpoint),
      forcedTaskKey: null,
      isTaskRetryAttempt: false,
      resourceBudgetEnabled,
      resourceBudget: resourceBudgetEnabled
        ? checkpointResourceBudget(checkpoint)
        : null,
      taskBatch: checkpointTaskBatch(checkpoint),
      phaseWindow: checkpointPhaseWindow(checkpoint),
      recoveryContext: undefined,
    };
    return runOneTaskCampaign(ctx);
  }

  const input: DevelopmentRunInput = classified.input;
  assertNativeCurrentOrchestrationPolicy(
    currentPolicyAuthorityEnabled,
    input.orchestrationPolicyVersion,
  );
  assertDevelopmentRunWorkflowIdMatches(
    info.workflowId,
    input.plan.sourceRepositoryKey,
    input.plan.planDigest,
  );
  buildDevelopmentRunWorkflowId(
    input.plan.sourceRepositoryKey,
    input.plan.planDigest,
  );

  const ctx: CampaignContext = {
    plan: input.plan,
    executionBaseRevision: input.executionBaseRevision,
    completed: [],
    completionBaseline: input.completionBaseline ?? null,
    orchestrationPolicyVersion: input.orchestrationPolicyVersion,
    policyVersion: input.policyVersion,
    runTaskRequestCorrelationId: input.runTaskRequestCorrelationId,
    autonomousCommitEnabled,
    resumableCampaignEnabled,
    checkoutSyncEnabled,
    runtimeIdentityBindingEnabled,
    requiredRuntimeIdentity: input.requiredRuntimeIdentity ?? null,
    forcedTaskKey: null,
    isTaskRetryAttempt: false,
    resourceBudgetEnabled,
    resourceBudget:
      resourceBudgetEnabled && input.resourceBudgetPolicy
        ? freezeInitialBudgetState(input.resourceBudgetPolicy)
        : null,
    taskBatch:
      input.maxTasksPerRun === undefined
        ? null
        : createCampaignTaskBatch(input.maxTasksPerRun),
    phaseWindow:
      input.maxPhasesPerRun === undefined
        ? null
        : createCampaignPhaseWindow(input.maxPhasesPerRun),
    recoveryContext: undefined,
  };
  return runOneTaskCampaign(ctx);
}

/**
 * One trusted task attempt per Workflow Run (v1 Continue-As-New policy),
 * with in-run pause / retry-safe resume loops under TA019.
 */
async function runOneTaskCampaign(
  ctx: CampaignContext,
): Promise<DevelopmentRunResult> {
  const { autonomousCommitEnabled, resumableCampaignEnabled } = ctx;

  let pauseRequested = false;
  let resumeRequested = false;
  let working: CampaignContext = ctx;

  let state: DevelopmentRunState = {
    stage: "STARTED",
    planDigest: ctx.plan.planDigest,
    activeTaskKey: null,
    sourceRunTaskWorkflowId: null,
    sourceRunTaskFirstExecutionRunId: null,
    completedCount: ctx.completed.length,
    executionBaseRevision: ctx.executionBaseRevision,
    commitWorkflowId: null,
    campaignStatus: "running",
    baselineCompletedCount: baselineCount(ctx.completionBaseline),
    autonomousCompletedCount: ctx.completed.length,
    pauseReason: null,
    resumeAllowed: false,
    phaseBoundary: null,
    resourceBudget: resourceBudgetStatusOf(ctx.resourceBudget),
    taskBatch: toCampaignTaskBatchStatus(ctx.taskBatch),
  };

  setHandler(getDevelopmentRunStatus, () => ({
    ...toStatus(state),
    sourcePlanLocator: working.plan.sourcePlanLocator,
  }));

  if (resumableCampaignEnabled) {
    setHandler(requestDevelopmentRunPause, () => {
      pauseRequested = true;
    });
    setHandler(requestDevelopmentRunResume, () => {
      if (state.campaignStatus === "paused" && state.resumeAllowed) {
        resumeRequested = true;
      }
    });
    setHandler(setDevelopmentRunBudgetCap, (raw) => {
      let decoded;
      try {
        decoded = decodeSetDevelopmentRunBudgetCapInput(raw);
      } catch (error) {
        throw ApplicationFailure.nonRetryable(
          error instanceof Error ? error.message : "invalid budget policy update",
          "invalid_payload",
        );
      }
      if (working.resourceBudget === null) {
        return {
          kind: "rejected" as const,
          code: "budget_policy_disabled" as const,
          message: "campaign has no frozen resource-budget policy",
        };
      }
      const applied = applyAbsoluteBudgetCapUpdate({
        state: working.resourceBudget,
        update: decoded,
      });
      if (applied.kind === "rejected") {
        return applied;
      }
      // Deterministic freeze immediately. If TASK_RUNNING, the current
      // RunTask is never cancelled; the updated policy is enforced at the
      // next settlement boundary before another product task starts.
      working = {
        ...working,
        resourceBudget: withAppliedCap(working.resourceBudget, applied),
      };
      const status = resourceBudgetStatusOf(working.resourceBudget);
      if (isResourceBudgetPauseReason(state.pauseReason)) {
        state = {
          ...state,
          resourceBudget: status,
          resumeAllowed: applied.resumeAllowed,
        };
      } else {
        state = { ...state, resourceBudget: status };
      }
      return applied;
    });
  }

  state = { ...state, stage: "PLAN_VERIFIED" };

  // INITIAL start only: prove every future checkpoint / completed[] result for
  // this plan fits explicit bounds BEFORE prove / RunTask / Commit / Git work.
  if (ctx.completed.length === 0) {
    try {
      proveDevelopmentRunCampaignPayloadCapacity(
        ctx.plan,
        ctx.completionBaseline,
      );
    } catch (error) {
      if (error instanceof DevelopmentRunPayloadCapacityError) {
        return supervisorFail(ctx, "campaign_payload_capacity_exceeded");
      }
      throw error;
    }
  }

  // TA026: bind frozen campaign identity to the live Worker generation before
  // any task selection / prove / Git work. Skip only when absent (pre-TA026
  // replay or legacy Continue-As-New without frozen identity). When present
  // (initial TA026 start or every TA026 continuation Run), assert before work.
  if (
    ctx.runtimeIdentityBindingEnabled &&
    ctx.requiredRuntimeIdentity !== null
  ) {
    try {
      await plan.assertDevelopmentRuntimeIdentity({
        expectedRuntimeIdentity: ctx.requiredRuntimeIdentity,
      });
    } catch (error) {
      if (isCancellation(error)) {
        throw error;
      }
      return supervisorFail(ctx, "campaign_invariant_failed");
    }
  }

  // Mutable working copy already initialized above for pause/update handlers.

  for (;;) {
    if (
      resumableCampaignEnabled &&
      pauseRequested &&
      state.campaignStatus === "running" &&
      state.activeTaskKey === null &&
      state.commitWorkflowId === null
    ) {
      await enterPaused({
        getState: () => state,
        reason: "operator_requested",
        forcedTaskKey: null,
        onResume: () => {
          resumeRequested = false;
          pauseRequested = false;
        },
        wait: () => condition(() => resumeRequested),
        setState: (next) => {
          state = next;
        },
      });
      pauseRequested = false;
      resumeRequested = false;
    }

    const selection = selectEligibleTask({
      plan: working.plan,
      completed: eligibilityProjection(working),
    });

    if (selection.kind === "none_eligible") {
      if (accountedTaskCount(working) === working.plan.tasks.length) {
        return buildDevelopmentRunCampaignCompletedResult({
          planDigest: working.plan.planDigest,
          sourceRepositoryKey: working.plan.sourceRepositoryKey,
          planSourceRevision: working.plan.planSourceRevision,
          sourcePlanLocator: working.plan.sourcePlanLocator,
          executionBaseRevision: working.executionBaseRevision,
          completed: working.completed,
          ...(resumableCampaignEnabled
            ? { completionBaseline: working.completionBaseline }
            : {}),
        });
      }
      return supervisorFail(
        working,
        working.completed.length === 0 &&
          baselineCount(working.completionBaseline) === 0
          ? "no_eligible_task"
          : "none_eligible_partial",
      );
    }

    const selected = selection.task;
    if (
      working.forcedTaskKey !== null &&
      selected.taskKey !== working.forcedTaskKey
    ) {
      return supervisorFail(working, "campaign_invariant_failed", {
        taskKey: working.forcedTaskKey,
      });
    }

    state = {
      ...state,
      stage: "TASK_SELECTED",
      activeTaskKey: selected.taskKey,
      campaignStatus: "running",
      pauseReason: null,
      resumeAllowed: false,
      phaseBoundary: null,
    };

    state = { ...state, stage: "DEFINITION_PROVING" };

    let authority: TrustedTaskExecutionAuthority;
    try {
      const rawAuthority = await plan.proveTrustedTaskDefinition({
        plan: working.plan,
        taskKey: selected.taskKey,
      });
      authority = decodeTrustedTaskExecutionAuthority(rawAuthority);
    } catch {
      return supervisorFail(working, "definition_proof_failed", {
        taskKey: selected.taskKey,
        definitionDigest: selected.definitionDigest,
      });
    }

    if (
      authority.taskKey !== selected.taskKey ||
      authority.definitionDigest !== selected.definitionDigest ||
      authority.planDigest !== working.plan.planDigest ||
      authority.sourceRepositoryKey !== working.plan.sourceRepositoryKey ||
      authority.planSourceRevision !== working.plan.planSourceRevision ||
      authority.sourcePlanLocator !== working.plan.sourcePlanLocator
    ) {
      return supervisorFail(working, "definition_proof_failed", {
        taskKey: selected.taskKey,
        definitionDigest: selected.definitionDigest,
      });
    }

    const childWorkflowId = patched(TA020_CAMPAIGN_RUN_TASK_ID_PATCH)
      ? buildDevelopmentRunTaskWorkflowId({
          repositoryKey: working.plan.sourceRepositoryKey,
          planDigest: working.plan.planDigest,
          taskKey: selected.taskKey,
        })
      : buildWorkflowId(
          working.plan.sourceRepositoryKey,
          selected.taskKey,
        );
    const childInput: RunTaskInput = {
      repositoryKey: working.plan.sourceRepositoryKey,
      taskKey: selected.taskKey,
      baseRevision: working.executionBaseRevision,
      requestCorrelationId: working.runTaskRequestCorrelationId,
      orchestrationPolicyVersion: working.orchestrationPolicyVersion,
      policyVersion: working.policyVersion,
      taskDefinitionAuthority: authority,
      ...verificationAuthorityFields(working.plan.verificationAuthority),
      ...(working.recoveryContext !== undefined
        ? { recoveryContext: working.recoveryContext }
        : {}),
    };

    // First attempt: REJECT_DUPLICATE. Retry-safe resume after a closed prior
    // RunTask: ALLOW_DUPLICATE (TA014-compatible reuse of the logical child ID).
    const childReusePolicy = working.isTaskRetryAttempt
      ? ("ALLOW_DUPLICATE" as const)
      : ("REJECT_DUPLICATE" as const);

    let childHandle: Awaited<ReturnType<typeof startChild>>;
    try {
      childHandle = await startChild(RunTaskWorkflow, {
        workflowId: childWorkflowId,
        taskQueue: TASK_QUEUES.orchestration,
        args: [childInput],
        workflowIdReusePolicy: childReusePolicy,
        parentClosePolicy: "REQUEST_CANCEL",
      });
    } catch {
      return supervisorFail(working, "child_start_failed", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
      });
    }

    const firstExecutionRunId = childHandle.firstExecutionRunId;
    if (
      typeof firstExecutionRunId !== "string" ||
      firstExecutionRunId.length === 0
    ) {
      return supervisorFail(working, "child_start_failed", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
      });
    }

    state = {
      ...state,
      stage: "TASK_RUNNING",
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    };

    const identity = {
      planDigest: working.plan.planDigest,
      sourceRepositoryKey: working.plan.sourceRepositoryKey,
      planSourceRevision: working.plan.planSourceRevision,
      sourcePlanLocator: working.plan.sourcePlanLocator,
      executionBaseRevision: working.executionBaseRevision,
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    };

    let rawChildResult: unknown;
    try {
      rawChildResult = await childHandle.result();
    } catch (error) {
      if (isCancellation(error) || error instanceof ChildWorkflowFailure) {
        return supervisorFail(working, "child_result_invalid", {
          taskKey: selected.taskKey,
          definitionDigest: authority.definitionDigest,
          sourceRunTaskWorkflowId: childHandle.workflowId,
          sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
        });
      }
      return supervisorFail(working, "child_result_invalid", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }

    let childResult;
    try {
      childResult = decodeRunTaskResult(rawChildResult);
    } catch {
      return supervisorFail(working, "child_result_invalid", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }

    if (
      childResult.taskKey !== selected.taskKey ||
      childResult.requestCorrelationId !== working.runTaskRequestCorrelationId
    ) {
      return supervisorFail(working, "child_identity_mismatch", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }

    const info = workflowInfo();
    const expectedScope = deriveExecutionScopeKey({
      namespace: info.namespace,
      workflowId: childWorkflowId,
      requestCorrelationId: working.runTaskRequestCorrelationId,
    });
    if (childResult.executionScopeKey !== expectedScope) {
      return supervisorFail(working, "child_identity_mismatch", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }

    // Child settled — fold trusted usage before pause / terminal branching.
    // Budget-enabled campaigns fail closed if resourceUsage is absent.
    if (working.resourceBudget !== null) {
      const folded = foldBudgetEnabledChildUsage(
        working.resourceBudget,
        childResult,
        childHandle.workflowId,
        firstExecutionRunId,
      );
      if (folded.kind === "missing_required_usage") {
        return supervisorFail(working, "campaign_invariant_failed", {
          taskKey: selected.taskKey,
          definitionDigest: authority.definitionDigest,
          sourceRunTaskWorkflowId: childHandle.workflowId,
          sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
        });
      }
      working = {
        ...working,
        resourceBudget: folded.budget,
      };
    }
    state = {
      ...state,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      resourceBudget: resourceBudgetStatusOf(working.resourceBudget),
      taskBatch: toCampaignTaskBatchStatus(working.taskBatch),
    };

    if (childResult.outcome === "blocked") {
      if (
        resumableCampaignEnabled &&
        classifyBlockedForResume(childResult) === "retry_safe"
      ) {
        await enterPaused({
        getState: () => state,
          reason: "run_task_blocked",
          forcedTaskKey: selected.taskKey,
          onResume: () => {
            resumeRequested = false;
            pauseRequested = false;
          },
          wait: () => condition(() => resumeRequested),
          setState: (next) => {
            state = next;
          },
        });
        working = {
          ...working,
          runTaskRequestCorrelationId: uuid4(),
          forcedTaskKey: selected.taskKey,
          isTaskRetryAttempt: true,
          recoveryContext: recoveryContextFromChildResult(
            childResult,
            "correction_limit",
          ),
        };
        pauseRequested = false;
        resumeRequested = false;
        continue;
      }
      return buildDevelopmentRunBlockedResult({
        identity,
        runTaskResult: childResult,
      });
    }
    if (childResult.outcome === "cancelled") {
      if (resumableCampaignEnabled && pauseRequested && childResult.continuationScope !== undefined) {
        await enterPaused({
          getState: () => state,
          reason: "run_task_failed_retryable",
          forcedTaskKey: selected.taskKey,
          onResume: () => {
            resumeRequested = false;
            pauseRequested = false;
          },
          wait: () => condition(() => resumeRequested),
          setState: (next) => { state = next; },
        });
        working = {
          ...working,
          runTaskRequestCorrelationId: uuid4(),
          forcedTaskKey: selected.taskKey,
          isTaskRetryAttempt: true,
          recoveryContext: recoveryContextFromChildResult(childResult, "retryable_failure"),
        };
        pauseRequested = false;
        resumeRequested = false;
        continue;
      }
      return buildDevelopmentRunCancelledResult({
        identity,
        runTaskResult: childResult,
      });
    }
    if (childResult.outcome === "failed") {
      // A claimed executor or reviewer process stopped before publishing an
      // outcome. The scope's immutable claim remains anti-duplicate evidence,
      // while a new child correlation creates a fresh scope for one bounded
      // recovery attempt.
      // Bound this automatic path: a second interruption pauses for operator
      // review instead of silently looping/provider-spawning forever.
      if (
        resumableCampaignEnabled &&
        (childResult.workflowFailureCode === "executor_attempt_interrupted" ||
          childResult.workflowFailureCode === "reviewer_attempt_interrupted") &&
        !working.isTaskRetryAttempt
      ) {
        working = {
          ...working,
          runTaskRequestCorrelationId: uuid4(),
          forcedTaskKey: selected.taskKey,
          isTaskRetryAttempt: true,
          recoveryContext: recoveryContextFromChildResult(
            childResult,
            "retryable_failure",
          ),
        };
        continue;
      }
      if (
        resumableCampaignEnabled &&
        classifyFailedForResume(childResult) === "retry_safe"
      ) {
        await enterPaused({
        getState: () => state,
          reason: "run_task_failed_retryable",
          forcedTaskKey: selected.taskKey,
          onResume: () => {
            resumeRequested = false;
            pauseRequested = false;
          },
          wait: () => condition(() => resumeRequested),
          setState: (next) => {
            state = next;
          },
        });
        working = {
          ...working,
          runTaskRequestCorrelationId: uuid4(),
          forcedTaskKey: selected.taskKey,
          isTaskRetryAttempt: true,
          recoveryContext: recoveryContextFromChildResult(
            childResult,
            "retryable_failure",
          ),
        };
        pauseRequested = false;
        resumeRequested = false;
        continue;
      }
      return buildDevelopmentRunTaskFailedResult({
        identity,
        runTaskResult: childResult,
      });
    }
    if (childResult.outcome !== "ready_for_commit") {
      return supervisorFail(working, "campaign_invariant_failed", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }

    // —— TA016 ↔ TA017 semantic fork ——
    if (!patched(TA017_AUTONOMOUS_LOOP_PATCH)) {
      return buildReadyForExplicitCommitResult({
        identity,
        readyForCommit: childResult,
      });
    }

    // TA017 irreversible commit settlement boundary.
    let cancelRequestedDuringSettlement = false;
    CancellationScope.current().cancelRequested.catch(() => {
      cancelRequestedDuringSettlement = true;
    });

    type SettlementOk = {
      readonly kind: "committed";
      readonly completion: TrustedTaskCompletion;
      readonly commitWorkflowId: string;
      /** Explicit `checkoutSynchronization.status === "failed"`. */
      readonly checkoutSynchronizationFailed: boolean;
      /**
       * Raw CommittedResult omitted checkoutSynchronization (legacy wire).
       * Under TA025 this is UNPROVEN — not equivalent to explicit not_required.
       */
      readonly checkoutSynchronizationUnproven: boolean;
      /** Exact successful CommitTask targetRef (settlement authority). */
      readonly commitTargetRef: string;
    };
    type SettlementFail = {
      readonly kind: "terminal";
      readonly result: DevelopmentRunResult;
    };

    const settlement: SettlementOk | SettlementFail =
      await CancellationScope.nonCancellable(async () => {
        const commitWorkflowId = buildCommitWorkflowId(firstExecutionRunId);
        const commitInput: CommitTaskInput = {
          sourceWorkflowId: childHandle.workflowId,
          sourceFirstExecutionRunId: firstExecutionRunId,
          readyForCommit: childResult,
          ...(patched("campaign-commit-task-definition-v1") ? { taskDefinitionAuthority: authority } : {}),
        };

        let commitHandle: Awaited<ReturnType<typeof startChild>>;
        try {
          commitHandle = await startChild(CommitTaskWorkflow, {
            workflowId: commitWorkflowId,
            taskQueue: TASK_QUEUES.orchestration,
            args: [commitInput],
            workflowIdReusePolicy: "REJECT_DUPLICATE",
            parentClosePolicy: "REQUEST_CANCEL",
          });
        } catch (error) {
          if (error instanceof ChildWorkflowFailure || isCancellation(error)) {
            return {
              kind: "terminal" as const,
              result: supervisorFail(working, "commit_result_invalid", {
                taskKey: selected.taskKey,
                definitionDigest: authority.definitionDigest,
                sourceRunTaskWorkflowId: childHandle.workflowId,
                sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
                commitWorkflowId,
              }),
            };
          }
          const name = error instanceof Error ? error.name : "";
          const message = error instanceof Error ? error.message : String(error);
          if (
            name.includes("Determinism") ||
            message.includes("Nondeterminism") ||
            message.includes("TMPRL1100")
          ) {
            throw error;
          }
          return {
            kind: "terminal" as const,
            result: supervisorFail(working, "commit_child_start_failed", {
              taskKey: selected.taskKey,
              definitionDigest: authority.definitionDigest,
              sourceRunTaskWorkflowId: childHandle.workflowId,
              sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
              commitWorkflowId,
            }),
          };
        }

        state = {
          ...state,
          stage: "COMMIT_RUNNING",
          commitWorkflowId: commitHandle.workflowId,
          activeTaskKey: selected.taskKey,
        };

        let rawCommitResult: unknown;
        try {
          rawCommitResult = await commitHandle.result();
        } catch {
          return {
            kind: "terminal" as const,
            result: supervisorFail(working, "commit_result_invalid", {
              taskKey: selected.taskKey,
              definitionDigest: authority.definitionDigest,
              sourceRunTaskWorkflowId: childHandle.workflowId,
              sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
              commitWorkflowId: commitHandle.workflowId,
            }),
          };
        }

        let commitResult: CommitTaskResult;
        try {
          commitResult = decodeCommitTaskResult(rawCommitResult);
        } catch {
          return {
            kind: "terminal" as const,
            result: supervisorFail(working, "commit_result_invalid", {
              taskKey: selected.taskKey,
              definitionDigest: authority.definitionDigest,
              sourceRunTaskWorkflowId: childHandle.workflowId,
              sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
              commitWorkflowId: commitHandle.workflowId,
            }),
          };
        }

        try {
          assertCommitTaskResultProvenance(commitResult, {
            sourceWorkflowId: childHandle.workflowId,
            sourceFirstExecutionRunId: firstExecutionRunId,
            actualCommitWorkflowId: commitHandle.workflowId,
            selectedTaskKey: selected.taskKey,
            requestCorrelationId: working.runTaskRequestCorrelationId,
            expectedExecutionScopeKey: expectedScope,
          });
        } catch (error) {
          if (error instanceof CommitTaskResultProvenanceError) {
            return {
              kind: "terminal" as const,
              result: supervisorFail(working, "commit_identity_mismatch", {
                taskKey: selected.taskKey,
                definitionDigest: authority.definitionDigest,
                sourceRunTaskWorkflowId: childHandle.workflowId,
                sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
                commitWorkflowId: commitHandle.workflowId,
              }),
            };
          }
          throw error;
        }

        if (commitResult.outcome === "failed") {
          return {
            kind: "terminal" as const,
            result: buildDevelopmentRunCommitFailedResult({
              identity,
              commitWorkflowId: commitHandle.workflowId,
              commitResult,
            }),
          };
        }

        let completion: TrustedTaskCompletion;
        try {
          completion = buildTrustedTaskCompletion({
            plan: working.plan,
            selectedTaskKey: selected.taskKey,
            selectedDefinitionDigest: authority.definitionDigest,
            readyForCommit: childResult,
            commitResult,
            sourceRunTaskWorkflowId: childHandle.workflowId,
            sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
            requestCorrelationId: working.runTaskRequestCorrelationId,
            executionBaseRevision: working.executionBaseRevision,
            expectedExecutionScopeKey: expectedScope,
          });
        } catch {
          return {
            kind: "terminal" as const,
            result: supervisorFail(working, "commit_identity_mismatch", {
              taskKey: selected.taskKey,
              definitionDigest: authority.definitionDigest,
              sourceRunTaskWorkflowId: childHandle.workflowId,
              sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
              commitWorkflowId: commitHandle.workflowId,
            }),
          };
        }

        if (completion.commitWorkflowId !== commitHandle.workflowId) {
          return {
            kind: "terminal" as const,
            result: supervisorFail(working, "commit_identity_mismatch", {
              taskKey: selected.taskKey,
              definitionDigest: authority.definitionDigest,
              sourceRunTaskWorkflowId: childHandle.workflowId,
              sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
              commitWorkflowId: commitHandle.workflowId,
            }),
          };
        }

        return {
          kind: "committed" as const,
          completion,
          commitWorkflowId: commitHandle.workflowId,
          checkoutSynchronizationFailed:
            commitResult.checkoutSynchronization.status === "failed",
          // Inspect RAW child result before compatibility synthesis erases
          // absent-vs-explicit-not_required (TA025 mixed-version safety).
          checkoutSynchronizationUnproven:
            !hasExplicitCheckoutSynchronization(rawCommitResult),
          commitTargetRef: commitResult.targetRef,
        };
      });

    if (settlement.kind === "terminal") {
      return settlement.result;
    }

    const { completion } = settlement;
    const nextCompleted: TrustedTaskCompletion[] = [
      ...working.completed,
      completion,
    ];
    const nextExecutionBaseRevision = completion.committedRevision;

    state = {
      ...state,
      stage: "TASK_COMPLETED",
      activeTaskKey: null,
      commitWorkflowId: null,
      completedCount: nextCompleted.length,
      autonomousCompletedCount: nextCompleted.length,
      executionBaseRevision: nextExecutionBaseRevision,
    };

    working = {
      ...working,
      completed: nextCompleted,
      executionBaseRevision: nextExecutionBaseRevision,
      forcedTaskKey: null,
      isTaskRetryAttempt: false,
      recoveryContext: undefined,
      taskBatch:
        working.taskBatch === null
          ? null
          : incrementCampaignTaskBatch(working.taskBatch),
    };
    state = {
      ...state,
      taskBatch: toCampaignTaskBatchStatus(working.taskBatch),
    };

    // Cancellation during irreversible settlement closes as cancelled-after-commit
    // (completion retained) and does NOT enter the TA025 checkout-sync pause loop.
    // Intentional TA017 ordering: cancel-after-commit wins over
    // checkout_synchronization_required when both apply.
    if (cancelRequestedDuringSettlement) {
      return buildDevelopmentRunCancelledAfterCommitResult({
        planDigest: working.plan.planDigest,
        sourceRepositoryKey: working.plan.sourceRepositoryKey,
        planSourceRevision: working.plan.planSourceRevision,
        sourcePlanLocator: working.plan.sourcePlanLocator,
        executionBaseRevision: nextExecutionBaseRevision,
        completed: nextCompleted,
        ...(resumableCampaignEnabled
          ? { completionBaseline: working.completionBaseline }
          : {}),
      });
    }

    // TA025: successful commit/ref retained, but checked-out target sync not
    // proven — pause before next task. Resume requires coherence proof bound to
    // original CommitTask targetRef + plan repositoryKey (not Worker ambient).
    // Explicit failed OR legacy ABSENT checkoutSynchronization (unproven) both
    // pause. Explicit synchronized|not_required may advance.
    if (
      working.checkoutSyncEnabled &&
      resumableCampaignEnabled &&
      (settlement.checkoutSynchronizationFailed ||
        settlement.checkoutSynchronizationUnproven)
    ) {
      let checkoutCoherent = false;
      while (!checkoutCoherent) {
        await enterPaused({
        getState: () => state,
          reason: "checkout_synchronization_required",
          forcedTaskKey: null,
          onResume: () => {
            resumeRequested = false;
            pauseRequested = false;
          },
          wait: () => condition(() => resumeRequested),
          setState: (next) => {
            state = next;
          },
        });
        pauseRequested = false;
        resumeRequested = false;

        const proof = await commitCheckout.proveCheckedOutTargetCoherent({
          sourceRepositoryKey: working.plan.sourceRepositoryKey,
          targetRef: settlement.commitTargetRef,
          expectedCommitRevision: completion.committedRevision,
        });
        checkoutCoherent = proof.coherent === true;
      }
    }

    // Operator pause after successful settlement — before next task / CAN.
    if (resumableCampaignEnabled && pauseRequested) {
      await enterPaused({
        getState: () => state,
        reason: "after_commit_before_next",
        forcedTaskKey: null,
        onResume: () => {
          resumeRequested = false;
          pauseRequested = false;
        },
        wait: () => condition(() => resumeRequested),
        setState: (next) => {
          state = next;
        },
      });
      pauseRequested = false;
      resumeRequested = false;
    }

    const nextSelection = selectEligibleTask({
      plan: working.plan,
      completed: eligibilityProjection(working),
    });

    if (nextSelection.kind === "none_eligible") {
      if (accountedTaskCount(working) === working.plan.tasks.length) {
        return buildDevelopmentRunCampaignCompletedResult({
          planDigest: working.plan.planDigest,
          sourceRepositoryKey: working.plan.sourceRepositoryKey,
          planSourceRevision: working.plan.planSourceRevision,
          sourcePlanLocator: working.plan.sourcePlanLocator,
          executionBaseRevision: nextExecutionBaseRevision,
          completed: nextCompleted,
          ...(resumableCampaignEnabled
            ? { completionBaseline: working.completionBaseline }
            : {}),
        });
      }
      return supervisorFail(
        working,
        "none_eligible_partial",
        {
          taskKey: selected.taskKey,
          definitionDigest: authority.definitionDigest,
          sourceRunTaskWorkflowId: childHandle.workflowId,
          sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
          commitWorkflowId: settlement.commitWorkflowId,
        },
      );
    }

    // TA028 + TA030 + task window: unified post-settlement continuation.
    // Re-evaluate after a resource pause resume so a remaining phase_boundary
    // can still stop before Continue-As-New (two-gate budget then phase).
    if (resumableCampaignEnabled) {
      for (;;) {
        let continuation;
        try {
          const budgetState = working.resourceBudget;
          continuation = evaluateCampaignContinuationPolicy({
            currentTask: selected,
            nextTask: nextSelection.task,
            resourceBudgetPolicy: budgetState?.currentPolicy ?? null,
            ...(budgetState !== null
              ? { resourceUsage: budgetState.usage }
              : {}),
            taskBatch: working.taskBatch,
            phaseWindow: working.phaseWindow,
          });
        } catch (error) {
          if (error instanceof CampaignContinuationPolicyError) {
            return supervisorFail(
              working,
              "campaign_invariant_failed",
              {
                taskKey: selected.taskKey,
                definitionDigest: authority.definitionDigest,
                sourceRunTaskWorkflowId: childHandle.workflowId,
                sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
                commitWorkflowId: settlement.commitWorkflowId,
              },
            );
          }
          throw error;
        }
        if (continuation.kind === "continue") {
          if (continuation.phaseBoundary !== undefined && working.phaseWindow !== null) {
            working = { ...working, phaseWindow: incrementCampaignPhaseWindow(working.phaseWindow) };
          }
          break;
        }
        const resourcePause = isResourceBudgetPauseReason(continuation.reason);
        await enterPaused({
          getState: () => state,
          reason: continuation.reason,
          forcedTaskKey: null,
          phaseBoundary:
            continuation.reason === "phase_boundary"
              ? continuation.phaseBoundary
              : null,
          resumeAllowed: resourcePause ? false : true,
          onResume: () => {
            resumeRequested = false;
            pauseRequested = false;
          },
          wait: () => condition(() => resumeRequested),
          setState: (next) => {
            state = next;
          },
        });
        pauseRequested = false;
        resumeRequested = false;
        if (
          continuation.reason === "phase_boundary" ||
          continuation.reason === "task_count_limit"
        ) {
          if (working.taskBatch !== null) {
            working = {
              ...working,
              taskBatch: resetCampaignTaskBatch(working.taskBatch),
            };
            state = {
              ...state,
              taskBatch: toCampaignTaskBatchStatus(working.taskBatch),
            };
          }
          if (working.phaseWindow !== null && continuation.reason === "phase_boundary") {
            working = { ...working, phaseWindow: resetCampaignPhaseWindow(working.phaseWindow) };
          }
          break;
        }
      }
    }

    // Tasks remain — Continue-As-New at safe between-task boundary.
    let checkpoint;
    try {
      const frozenIdentity = working.requiredRuntimeIdentity;
      const carryIdentity = frozenIdentity !== null;
      const carryBudget =
        working.resourceBudgetEnabled &&
        working.resourceBudget !== null &&
        carryIdentity;
      const carryTaskBatch = working.taskBatch !== null && carryIdentity;
      const carryPhaseWindow = working.phaseWindow !== null && carryIdentity;
      if (working.resourceBudget !== null && !carryBudget) {
        return supervisorFail(
          working,
          "campaign_invariant_failed",
          {
            taskKey: selected.taskKey,
            definitionDigest: authority.definitionDigest,
            sourceRunTaskWorkflowId: childHandle.workflowId,
            sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
            commitWorkflowId: settlement.commitWorkflowId,
          },
        );
      }
      if (working.taskBatch !== null && !carryTaskBatch) {
        return supervisorFail(
          working,
          "campaign_invariant_failed",
          {
            taskKey: selected.taskKey,
            definitionDigest: authority.definitionDigest,
            sourceRunTaskWorkflowId: childHandle.workflowId,
            sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
            commitWorkflowId: settlement.commitWorkflowId,
          },
        );
      }
      if (working.phaseWindow !== null && !carryPhaseWindow) {
        return supervisorFail(working, "campaign_invariant_failed", {
          taskKey: selected.taskKey,
          definitionDigest: authority.definitionDigest,
          sourceRunTaskWorkflowId: childHandle.workflowId,
          sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
          commitWorkflowId: settlement.commitWorkflowId,
        });
      }
      checkpoint = buildDevelopmentRunCheckpoint({
        plan: working.plan,
        completed: nextCompleted,
        executionBaseRevision: nextExecutionBaseRevision,
        orchestrationPolicyVersion: working.orchestrationPolicyVersion,
        policyVersion: working.policyVersion,
        // Explicit null|baseline ⇒ schema v2 under TA019; omit for pre-TA019.
        // TA026 v3 always requires explicit completionBaseline (including null).
        ...(resumableCampaignEnabled || carryIdentity
          ? { completionBaseline: working.completionBaseline }
          : {}),
        // TA026: carry the exact frozen campaign identity into checkpoint v3.
        // Never recompute. Omit when absent so legacy v1/v2 shape is preserved.
        ...(carryIdentity
          ? { requiredRuntimeIdentity: frozenIdentity }
          : {}),
        ...(carryTaskBatch || carryPhaseWindow
          ? {
              ...(carryBudget ? { resourceBudget: working.resourceBudget } : {}),
              ...(carryTaskBatch ? { taskBatch: working.taskBatch! } : {}),
              ...(carryPhaseWindow ? { phaseWindow: working.phaseWindow! } : {}),
            }
          : carryBudget
            ? { resourceBudget: working.resourceBudget }
            : {}),
      });
    } catch (error) {
      if (
        error instanceof DevelopmentRunCheckpointError ||
        error instanceof DevelopmentRunPayloadCapacityError
      ) {
        return supervisorFail(
          working,
          "campaign_invariant_failed",
          {
            taskKey: selected.taskKey,
            definitionDigest: authority.definitionDigest,
            sourceRunTaskWorkflowId: childHandle.workflowId,
            sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
            commitWorkflowId: settlement.commitWorkflowId,
          },
        );
      }
      throw error;
    }

    await continueAsNew<typeof DevelopmentRunWorkflow>(checkpoint);
    return supervisorFail(working, "campaign_invariant_failed");
  }
}

function recoveryContextFromChildResult(
  result: RunTaskResult,
  reason: TaskRecoveryContext["reason"],
): TaskRecoveryContext {
  return {
    schemaVersion: "task-recovery-context/1",
    reason,
    previousExecutionScopeKey: result.executionScopeKey,
    previousRequestCorrelationId: result.requestCorrelationId,
    previousCorrectionAttempts: result.attempts,
    previousProviderInvocationAttempts:
      result.resourceUsage?.providerInvocationAttempts ?? null,
    ...("continuationScope" in result && result.continuationScope !== undefined
      ? { continuationScope: result.continuationScope }
      : {}),
  };
}

async function enterPaused(args: {
  reason: DevelopmentRunPauseReason;
  forcedTaskKey: string | null;
  phaseBoundary?: DevelopmentRunPhaseBoundary | null;
  resumeAllowed?: boolean;
  wait: () => Promise<unknown>;
  onResume: () => void;
  getState: () => DevelopmentRunState;
  setState: (next: DevelopmentRunState) => void;
}): Promise<void> {
  const current = args.getState();
  const phaseBoundary =
    args.reason === "phase_boundary" ? (args.phaseBoundary ?? null) : null;
  args.setState({
    ...current,
    stage: "PAUSED",
    campaignStatus: "paused",
    pauseReason: args.reason,
    resumeAllowed: args.resumeAllowed ?? true,
    activeTaskKey: args.forcedTaskKey,
    commitWorkflowId: null,
    phaseBoundary,
  });
  await args.wait();
  args.onResume();
  const latest = args.getState();
  args.setState({
    ...latest,
    stage: "PLAN_VERIFIED",
    campaignStatus: "running",
    pauseReason: null,
    resumeAllowed: false,
    activeTaskKey: null,
    commitWorkflowId: null,
    phaseBoundary: null,
  });
}

/** Exported for typed ApplicationFailure references in tests / docs. */
export type DevelopmentRunApplicationFailure = ApplicationFailure;
