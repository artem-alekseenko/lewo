/**
 * DevelopmentRunWorkflow — TA016/TA017 campaign supervisor.
 *
 * TA016 (histories without patch marker):
 *   select → prove → RunTask → ReadyForExplicitCommit | non-success → close
 *
 * TA017 (patched `ta017-autonomous-loop-v1`):
 *   ReadyForCommit → CommitTaskWorkflow (irreversible settlement scope)
 *   → TrustedTaskCompletion → Continue-As-New (one completion per Run)
 *   or campaign completed / cancelled-after-commit
 *
 * Cancellation semantics:
 * - Before autonomous commit settlement begins: campaign may close via the
 *   RunTask await path (child_result_invalid / child cancelled / …) without
 *   starting CommitTask.
 * - Once ReadyForCommit is accepted and CommitTask settlement begins, the
 *   supervisor MUST NOT close until that exact CommitTask child is terminal.
 *   Parent cancellation is observed but cannot abandon settlement.
 */

import {
  ApplicationFailure,
  CancellationScope,
  ChildWorkflowFailure,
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
  DevelopmentRunResult,
  DevelopmentRunStage,
  DevelopmentRunStatus,
  TrustedTaskCompletion,
  TrustedTaskExecutionAuthority,
} from "../contracts/development-run.js";
import {
  TA017_AUTONOMOUS_LOOP_PATCH,
} from "../contracts/development-run.js";
import type { RunTaskInput, TreeRevision } from "../contracts/identifiers.js";
import { decodeTrustedTaskExecutionAuthority } from "../decode/development-run.js";
import { decodeCommitTaskResult } from "../decode/commit.js";
import { decodeRunTaskResult } from "../decode/results.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { buildCommitWorkflowId } from "../pure/commit-workflow-id.js";
import {
  assertCommitTaskResultProvenance,
  CommitTaskResultProvenanceError,
} from "../pure/commit-task-result-provenance.js";
import {
  buildDevelopmentRunCheckpoint,
  DevelopmentRunCheckpointError,
} from "../pure/development-run-checkpoint.js";
import {
  DevelopmentRunPayloadCapacityError,
  proveDevelopmentRunCampaignPayloadCapacity,
} from "../pure/development-run-payload-capacity.js";
import {
  classifyDevelopmentRunInvocation,
  DevelopmentRunInvocationError,
} from "../pure/development-run-invocation.js";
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
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { plan } from "./activity-proxies.js";
import { getDevelopmentRunStatus } from "./definitions.js";
import { CommitTaskWorkflow } from "./commit-task.js";
import { RunTaskWorkflow } from "./run-task.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import type {
  AgentPolicyVersion,
  OrchestrationPolicyVersion,
} from "../contracts/enums.js";

interface DevelopmentRunState {
  stage: DevelopmentRunStage;
  planDigest: DevelopmentRunInput["plan"]["planDigest"];
  activeTaskKey: string | null;
  sourceRunTaskWorkflowId: string | null;
  sourceRunTaskFirstExecutionRunId: string | null;
  completedCount: number;
  executionBaseRevision: TreeRevision;
  commitWorkflowId: string | null;
}

interface CampaignContext {
  plan: TrustedPlanSnapshot;
  executionBaseRevision: TreeRevision;
  completed: readonly TrustedTaskCompletion[];
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: AgentPolicyVersion;
  /** Correlation for this Run's single RunTask child. */
  runTaskRequestCorrelationId: string;
  /** Result of patched(TA017_AUTONOMOUS_LOOP_PATCH) at Workflow entry. */
  autonomousCommitEnabled: boolean;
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

/**
 * Durable local campaign supervisor.
 */
export async function DevelopmentRunWorkflow(
  rawInput: unknown,
): Promise<DevelopmentRunResult> {
  // Record/observe the TA017 version gate as the first Workflow command so
  // replay placement is unambiguous (matches TA011 early-patch style).
  const autonomousCommitEnabled = patched(TA017_AUTONOMOUS_LOOP_PATCH);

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
    assertDevelopmentRunWorkflowIdMatches(
      info.workflowId,
      checkpoint.plan.sourceRepositoryKey,
      checkpoint.plan.planDigest,
    );
    const ctx: CampaignContext = {
      plan: checkpoint.plan,
      executionBaseRevision: checkpoint.executionBaseRevision,
      completed: checkpoint.completed,
      orchestrationPolicyVersion: checkpoint.orchestrationPolicyVersion,
      policyVersion: checkpoint.policyVersion,
      runTaskRequestCorrelationId: uuid4(),
      autonomousCommitEnabled,
    };
    return runOneTaskCampaign(ctx);
  }

  const input: DevelopmentRunInput = classified.input;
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
    orchestrationPolicyVersion: input.orchestrationPolicyVersion,
    policyVersion: input.policyVersion,
    runTaskRequestCorrelationId: input.runTaskRequestCorrelationId,
    autonomousCommitEnabled,
  };
  return runOneTaskCampaign(ctx);
}

/**
 * One trusted task attempt per Workflow Run (v1 Continue-As-New policy).
 */
async function runOneTaskCampaign(
  ctx: CampaignContext,
): Promise<DevelopmentRunResult> {
  const { autonomousCommitEnabled } = ctx;

  let state: DevelopmentRunState = {
    stage: "STARTED",
    planDigest: ctx.plan.planDigest,
    activeTaskKey: null,
    sourceRunTaskWorkflowId: null,
    sourceRunTaskFirstExecutionRunId: null,
    completedCount: ctx.completed.length,
    executionBaseRevision: ctx.executionBaseRevision,
    commitWorkflowId: null,
  };

  setHandler(getDevelopmentRunStatus, () => toStatus(state));

  state = { ...state, stage: "PLAN_VERIFIED" };

  // INITIAL start only: prove every future checkpoint / completed[] result for
  // this plan fits explicit bounds BEFORE prove / RunTask / Commit / Git work.
  // Continuation checkpoints remain size-validated at decode + CAN build.
  if (ctx.completed.length === 0) {
    try {
      proveDevelopmentRunCampaignPayloadCapacity(ctx.plan);
    } catch (error) {
      if (error instanceof DevelopmentRunPayloadCapacityError) {
        return supervisorFail(ctx, "campaign_payload_capacity_exceeded");
      }
      throw error;
    }
  }

  const eligibilityCompleted = ctx.completed.map(projectCompletionForEligibility);
  const selection = selectEligibleTask({
    plan: ctx.plan,
    completed: eligibilityCompleted,
  });

  if (selection.kind === "none_eligible") {
    if (ctx.completed.length === ctx.plan.tasks.length) {
      return buildDevelopmentRunCampaignCompletedResult({
        planDigest: ctx.plan.planDigest,
        sourceRepositoryKey: ctx.plan.sourceRepositoryKey,
        planSourceRevision: ctx.plan.planSourceRevision,
        sourcePlanLocator: ctx.plan.sourcePlanLocator,
        executionBaseRevision: ctx.executionBaseRevision,
        completed: ctx.completed,
      });
    }
    return supervisorFail(
      ctx,
      ctx.completed.length === 0 ? "no_eligible_task" : "none_eligible_partial",
    );
  }

  const selected = selection.task;
  state = {
    ...state,
    stage: "TASK_SELECTED",
    activeTaskKey: selected.taskKey,
  };

  state = { ...state, stage: "DEFINITION_PROVING" };

  let authority: TrustedTaskExecutionAuthority;
  try {
    const rawAuthority = await plan.proveTrustedTaskDefinition({
      plan: ctx.plan,
      taskKey: selected.taskKey,
    });
    authority = decodeTrustedTaskExecutionAuthority(rawAuthority);
  } catch {
    return supervisorFail(ctx, "definition_proof_failed", {
      taskKey: selected.taskKey,
      definitionDigest: selected.definitionDigest,
    });
  }

  if (
    authority.taskKey !== selected.taskKey ||
    authority.definitionDigest !== selected.definitionDigest ||
    authority.planDigest !== ctx.plan.planDigest ||
    authority.sourceRepositoryKey !== ctx.plan.sourceRepositoryKey ||
    authority.planSourceRevision !== ctx.plan.planSourceRevision ||
    authority.sourcePlanLocator !== ctx.plan.sourcePlanLocator
  ) {
    return supervisorFail(ctx, "definition_proof_failed", {
      taskKey: selected.taskKey,
      definitionDigest: selected.definitionDigest,
    });
  }

  const childWorkflowId = buildWorkflowId(
    ctx.plan.sourceRepositoryKey,
    selected.taskKey,
  );
  const childInput: RunTaskInput = {
    repositoryKey: ctx.plan.sourceRepositoryKey,
    taskKey: selected.taskKey,
    baseRevision: ctx.executionBaseRevision,
    requestCorrelationId: ctx.runTaskRequestCorrelationId,
    orchestrationPolicyVersion: ctx.orchestrationPolicyVersion,
    policyVersion: ctx.policyVersion,
    taskDefinitionAuthority: authority,
  };

  let childHandle: Awaited<ReturnType<typeof startChild>>;
  try {
    childHandle = await startChild(RunTaskWorkflow, {
      workflowId: childWorkflowId,
      taskQueue: TASK_QUEUES.orchestration,
      args: [childInput],
      workflowIdReusePolicy: "REJECT_DUPLICATE",
      parentClosePolicy: "REQUEST_CANCEL",
    });
  } catch {
    return supervisorFail(ctx, "child_start_failed", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
    });
  }

  const firstExecutionRunId = childHandle.firstExecutionRunId;
  if (
    typeof firstExecutionRunId !== "string" ||
    firstExecutionRunId.length === 0
  ) {
    return supervisorFail(ctx, "child_start_failed", {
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
    planDigest: ctx.plan.planDigest,
    sourceRepositoryKey: ctx.plan.sourceRepositoryKey,
    planSourceRevision: ctx.plan.planSourceRevision,
    sourcePlanLocator: ctx.plan.sourcePlanLocator,
    executionBaseRevision: ctx.executionBaseRevision,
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
      return supervisorFail(ctx, "child_result_invalid", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }
    return supervisorFail(ctx, "child_result_invalid", {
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
    return supervisorFail(ctx, "child_result_invalid", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  if (
    childResult.taskKey !== selected.taskKey ||
    childResult.requestCorrelationId !== ctx.runTaskRequestCorrelationId
  ) {
    return supervisorFail(ctx, "child_identity_mismatch", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  // Derive scope from the canonical child workflowId (not handle state) so
  // replay matches the live ExecutionScopeKey binding.
  const info = workflowInfo();
  const expectedScope = deriveExecutionScopeKey({
    namespace: info.namespace,
    workflowId: childWorkflowId,
    requestCorrelationId: ctx.runTaskRequestCorrelationId,
  });
  if (childResult.executionScopeKey !== expectedScope) {
    return supervisorFail(ctx, "child_identity_mismatch", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  if (childResult.outcome === "blocked") {
    return buildDevelopmentRunBlockedResult({
      identity,
      runTaskResult: childResult,
    });
  }
  if (childResult.outcome === "cancelled") {
    return buildDevelopmentRunCancelledResult({
      identity,
      runTaskResult: childResult,
    });
  }
  if (childResult.outcome === "failed") {
    return buildDevelopmentRunTaskFailedResult({
      identity,
      runTaskResult: childResult,
    });
  }
  if (childResult.outcome !== "ready_for_commit") {
    return supervisorFail(ctx, "campaign_invariant_failed", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  // Version gate: re-observe the same patch ID at the Ready fork (safe to call
  // patched() multiple times). Entry-time observation records the marker;
  // Ready-fork observation must agree for the commit vs ReadyForExplicit path.
  // —— TA016 ↔ TA017 semantic fork ——
  if (!patched(TA017_AUTONOMOUS_LOOP_PATCH)) {
    return buildReadyForExplicitCommitResult({
      identity,
      readyForCommit: childResult,
    });
  }

  // TA017 irreversible commit settlement boundary.
  // Observe outer cancellation but never abandon an in-flight CommitTask.
  let cancelRequestedDuringSettlement = false;
  CancellationScope.current().cancelRequested.catch(() => {
    cancelRequestedDuringSettlement = true;
  });

  type SettlementOk = {
    readonly kind: "committed";
    readonly completion: TrustedTaskCompletion;
    readonly commitWorkflowId: string;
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
            result: supervisorFail(ctx, "commit_result_invalid", {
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
          result: supervisorFail(ctx, "commit_child_start_failed", {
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
      };

      let rawCommitResult: unknown;
      try {
        rawCommitResult = await commitHandle.result();
      } catch {
        return {
          kind: "terminal" as const,
          result: supervisorFail(ctx, "commit_result_invalid", {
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
          result: supervisorFail(ctx, "commit_result_invalid", {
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
          requestCorrelationId: ctx.runTaskRequestCorrelationId,
          expectedExecutionScopeKey: expectedScope,
        });
      } catch (error) {
        if (error instanceof CommitTaskResultProvenanceError) {
          return {
            kind: "terminal" as const,
            result: supervisorFail(ctx, "commit_identity_mismatch", {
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
          plan: ctx.plan,
          selectedTaskKey: selected.taskKey,
          selectedDefinitionDigest: authority.definitionDigest,
          readyForCommit: childResult,
          commitResult,
          sourceRunTaskWorkflowId: childHandle.workflowId,
          sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
          requestCorrelationId: ctx.runTaskRequestCorrelationId,
          executionBaseRevision: ctx.executionBaseRevision,
          expectedExecutionScopeKey: expectedScope,
        });
      } catch {
        return {
          kind: "terminal" as const,
          result: supervisorFail(ctx, "commit_identity_mismatch", {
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
          result: supervisorFail(ctx, "commit_identity_mismatch", {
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
      };
    });

  if (settlement.kind === "terminal") {
    // Typed commit failure / supervisor fail-closed after settlement finished.
    // Cancellation during settlement must not invent a "no commit" claim.
    return settlement.result;
  }

  const { completion } = settlement;
  const nextCompleted: TrustedTaskCompletion[] = [...ctx.completed, completion];
  const nextExecutionBaseRevision = completion.committedRevision;

  state = {
    ...state,
    stage: "TASK_COMPLETED",
    activeTaskKey: null,
    commitWorkflowId: null,
    completedCount: nextCompleted.length,
    executionBaseRevision: nextExecutionBaseRevision,
  };

  // Cancellation after successful settlement: retain completion, close as
  // cancelled-after-commit. Never Continue-As-New; never start next RunTask.
  if (cancelRequestedDuringSettlement) {
    return buildDevelopmentRunCancelledAfterCommitResult({
      planDigest: ctx.plan.planDigest,
      sourceRepositoryKey: ctx.plan.sourceRepositoryKey,
      planSourceRevision: ctx.plan.planSourceRevision,
      sourcePlanLocator: ctx.plan.sourcePlanLocator,
      executionBaseRevision: nextExecutionBaseRevision,
      completed: nextCompleted,
    });
  }

  const nextSelection = selectEligibleTask({
    plan: ctx.plan,
    completed: nextCompleted.map(projectCompletionForEligibility),
  });

  if (nextSelection.kind === "none_eligible") {
    if (nextCompleted.length === ctx.plan.tasks.length) {
      return buildDevelopmentRunCampaignCompletedResult({
        planDigest: ctx.plan.planDigest,
        sourceRepositoryKey: ctx.plan.sourceRepositoryKey,
        planSourceRevision: ctx.plan.planSourceRevision,
        sourcePlanLocator: ctx.plan.sourcePlanLocator,
        executionBaseRevision: nextExecutionBaseRevision,
        completed: nextCompleted,
      });
    }
    return supervisorFail(
      {
        ...ctx,
        executionBaseRevision: nextExecutionBaseRevision,
        completed: nextCompleted,
      },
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

  // Tasks remain — Continue-As-New at safe between-task boundary.
  // Size was proven at initial start; failure here is an impossible invariant.
  let checkpoint;
  try {
    checkpoint = buildDevelopmentRunCheckpoint({
      plan: ctx.plan,
      completed: nextCompleted,
      executionBaseRevision: nextExecutionBaseRevision,
      orchestrationPolicyVersion: ctx.orchestrationPolicyVersion,
      policyVersion: ctx.policyVersion,
    });
  } catch (error) {
    if (
      error instanceof DevelopmentRunCheckpointError ||
      error instanceof DevelopmentRunPayloadCapacityError
    ) {
      return supervisorFail(
        {
          ...ctx,
          executionBaseRevision: nextExecutionBaseRevision,
          completed: nextCompleted,
        },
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
  // continueAsNew never returns; satisfy TypeScript.
  return supervisorFail(ctx, "campaign_invariant_failed");
}

/** Exported for typed ApplicationFailure references in tests / docs. */
export type DevelopmentRunApplicationFailure = ApplicationFailure;
