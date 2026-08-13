/**
 * DevelopmentRunWorkflow — TA016 campaign supervisor.
 *
 * Selects one eligible task from TrustedPlanSnapshot, proves exact definition
 * via trusted Activity, starts exactly one RunTaskWorkflow child, maps typed
 * terminal, and closes. No commit. No next-task advancement.
 */

import {
  ApplicationFailure,
  ChildWorkflowFailure,
  isCancellation,
  setHandler,
  startChild,
  workflowInfo,
} from "@temporalio/workflow";
import type {
  DevelopmentRunInput,
  DevelopmentRunResult,
  DevelopmentRunStage,
  DevelopmentRunStatus,
  TrustedTaskExecutionAuthority,
} from "../contracts/development-run.js";
import type { RunTaskInput } from "../contracts/identifiers.js";
import { decodeDevelopmentRunInput } from "../decode/development-run.js";
import { decodeTrustedTaskExecutionAuthority } from "../decode/development-run.js";
import { decodeRunTaskResult } from "../decode/results.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import {
  buildDevelopmentRunBlockedResult,
  buildDevelopmentRunCancelledResult,
  buildDevelopmentRunSupervisorFailedResult,
  buildDevelopmentRunTaskFailedResult,
  buildReadyForExplicitCommitResult,
} from "../pure/development-run-terminal.js";
import {
  assertDevelopmentRunWorkflowIdMatches,
  buildDevelopmentRunWorkflowId,
} from "../pure/development-run-workflow-id.js";
import { buildWorkflowId } from "../pure/workflow-id.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { plan } from "./activity-proxies.js";
import { getDevelopmentRunStatus } from "./definitions.js";
import { RunTaskWorkflow } from "./run-task.js";

interface DevelopmentRunState {
  stage: DevelopmentRunStage;
  planDigest: DevelopmentRunInput["plan"]["planDigest"];
  activeTaskKey: string | null;
  sourceRunTaskWorkflowId: string | null;
  sourceRunTaskFirstExecutionRunId: string | null;
}

function toStatus(state: DevelopmentRunState): DevelopmentRunStatus {
  return {
    stage: state.stage,
    planDigest: state.planDigest,
    activeTaskKey: state.activeTaskKey,
    sourceRunTaskWorkflowId: state.sourceRunTaskWorkflowId,
    sourceRunTaskFirstExecutionRunId: state.sourceRunTaskFirstExecutionRunId,
  };
}

function supervisorFail(
  input: DevelopmentRunInput,
  kind: Parameters<
    typeof buildDevelopmentRunSupervisorFailedResult
  >[0]["supervisorFailureKind"],
  extra?: {
    taskKey?: string;
    definitionDigest?: TrustedTaskExecutionAuthority["definitionDigest"];
    sourceRunTaskWorkflowId?: string;
    sourceRunTaskFirstExecutionRunId?: string;
  },
): DevelopmentRunResult {
  return buildDevelopmentRunSupervisorFailedResult({
    planDigest: input.plan.planDigest,
    sourceRepositoryKey: input.plan.sourceRepositoryKey,
    planSourceRevision: input.plan.planSourceRevision,
    sourcePlanLocator: input.plan.sourcePlanLocator,
    executionBaseRevision: input.executionBaseRevision,
    supervisorFailureKind: kind,
    ...extra,
  });
}

/**
 * Durable local campaign: one TrustedPlanSnapshot → one RunTaskWorkflow.
 */
export async function DevelopmentRunWorkflow(
  rawInput: DevelopmentRunInput,
): Promise<DevelopmentRunResult> {
  const input = decodeDevelopmentRunInput(rawInput);
  const info = workflowInfo();

  assertDevelopmentRunWorkflowIdMatches(
    info.workflowId,
    input.plan.sourceRepositoryKey,
    input.plan.planDigest,
  );

  // Expected campaign ID (also used for forged-authority parent checks in child).
  buildDevelopmentRunWorkflowId(
    input.plan.sourceRepositoryKey,
    input.plan.planDigest,
  );

  let state: DevelopmentRunState = {
    stage: "STARTED",
    planDigest: input.plan.planDigest,
    activeTaskKey: null,
    sourceRunTaskWorkflowId: null,
    sourceRunTaskFirstExecutionRunId: null,
  };

  setHandler(getDevelopmentRunStatus, () => toStatus(state));

  // decodeDevelopmentRunInput already verified planDigest integrity.
  state = { ...state, stage: "PLAN_VERIFIED" };

  const selection = selectEligibleTask({
    plan: input.plan,
    completed: [],
  });
  if (selection.kind === "none_eligible") {
    return supervisorFail(input, "no_eligible_task");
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
      plan: input.plan,
      taskKey: selected.taskKey,
    });
    authority = decodeTrustedTaskExecutionAuthority(rawAuthority);
  } catch {
    return supervisorFail(input, "definition_proof_failed", {
      taskKey: selected.taskKey,
      definitionDigest: selected.definitionDigest,
    });
  }

  if (
    authority.taskKey !== selected.taskKey ||
    authority.definitionDigest !== selected.definitionDigest ||
    authority.planDigest !== input.plan.planDigest ||
    authority.sourceRepositoryKey !== input.plan.sourceRepositoryKey ||
    authority.planSourceRevision !== input.plan.planSourceRevision ||
    authority.sourcePlanLocator !== input.plan.sourcePlanLocator
  ) {
    return supervisorFail(input, "definition_proof_failed", {
      taskKey: selected.taskKey,
      definitionDigest: selected.definitionDigest,
    });
  }

  const childWorkflowId = buildWorkflowId(
    input.plan.sourceRepositoryKey,
    selected.taskKey,
  );
  const childInput: RunTaskInput = {
    repositoryKey: input.plan.sourceRepositoryKey,
    taskKey: selected.taskKey,
    baseRevision: input.executionBaseRevision,
    requestCorrelationId: input.runTaskRequestCorrelationId,
    orchestrationPolicyVersion: input.orchestrationPolicyVersion,
    policyVersion: input.policyVersion,
    taskDefinitionAuthority: authority,
  };

  let childHandle: Awaited<ReturnType<typeof startChild>>;
  try {
    childHandle = await startChild(RunTaskWorkflow, {
      workflowId: childWorkflowId,
      taskQueue: TASK_QUEUES.orchestration,
      args: [childInput],
      workflowIdReusePolicy: "REJECT_DUPLICATE",
      // Supervisor owns the child: unexpected parent close must request
      // cancellation so RunTaskWorkflow runs its cancellation-safe cleanup
      // (not ABANDON orphan, not TERMINATE bypass).
      parentClosePolicy: "REQUEST_CANCEL",
    });
  } catch {
    return supervisorFail(input, "child_start_failed", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
    });
  }

  const firstExecutionRunId = childHandle.firstExecutionRunId;
  if (
    typeof firstExecutionRunId !== "string" ||
    firstExecutionRunId.length === 0
  ) {
    return supervisorFail(input, "child_start_failed", {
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
    planDigest: input.plan.planDigest,
    sourceRepositoryKey: input.plan.sourceRepositoryKey,
    planSourceRevision: input.plan.planSourceRevision,
    sourcePlanLocator: input.plan.sourcePlanLocator,
    executionBaseRevision: input.executionBaseRevision,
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
      // Prefer typed child CancelledResult when present; otherwise supervisor.
      // ChildWorkflowFailure without a typed result → supervisor failure.
      return supervisorFail(input, "child_result_invalid", {
        taskKey: selected.taskKey,
        definitionDigest: authority.definitionDigest,
        sourceRunTaskWorkflowId: childHandle.workflowId,
        sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      });
    }
    return supervisorFail(input, "child_result_invalid", {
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
    return supervisorFail(input, "child_result_invalid", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  const expectedScope = deriveExecutionScopeKey({
    namespace: info.namespace,
    workflowId: childHandle.workflowId,
    requestCorrelationId: input.runTaskRequestCorrelationId,
  });

  if (
    childResult.taskKey !== selected.taskKey ||
    childResult.requestCorrelationId !== input.runTaskRequestCorrelationId ||
    childResult.executionScopeKey !== expectedScope
  ) {
    return supervisorFail(input, "child_identity_mismatch", {
      taskKey: selected.taskKey,
      definitionDigest: authority.definitionDigest,
      sourceRunTaskWorkflowId: childHandle.workflowId,
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
    });
  }

  if (childResult.outcome === "ready_for_commit") {
    return buildReadyForExplicitCommitResult({
      identity,
      readyForCommit: childResult,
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

  // Exhaustiveness — should be unreachable after decode.
  return supervisorFail(input, "campaign_invariant_failed", {
    taskKey: selected.taskKey,
    definitionDigest: authority.definitionDigest,
    sourceRunTaskWorkflowId: childHandle.workflowId,
    sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
  });
}

/** Exported for typed ApplicationFailure references in tests / docs. */
export type DevelopmentRunApplicationFailure = ApplicationFailure;
