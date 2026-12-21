import { ApplicationFailure } from "@temporalio/common";
import { resolveOrchestrationPolicy, SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import type { RunCorrectionInput } from "../../src/contracts/executor.js";
import type { RunExecutorInput } from "../../src/contracts/executor.js";
import type { WorkspaceRef } from "../../src/contracts/identifiers.js";
import type {
  PrepareReviewSnapshotInput,
  ReviewCandidateEnvelope,
  RunReviewerInput,
  ValidateReviewResultInput,
} from "../../src/contracts/review.js";
import type {
  ValidateImplementationReportActivityResult,
  ValidateReviewResultActivityResult,
} from "../../src/contracts/report-validator-activity.js";
import type { TrustedTaskContext } from "../../src/contracts/task-context.js";
import type { LoadTaskContextInput } from "../../src/contracts/task-context.js";
import type {
  AssembleImplementationReportInput,
  RunValidationInput,
} from "../../src/contracts/validation-activity.js";
import type { ImplementationReportCandidateEnvelope } from "../../src/contracts/candidates.js";
import type { ValidateImplementationReportInput } from "../../src/contracts/candidates.js";
import type { ExecutionStageResult } from "../../src/contracts/stages.js";
import type { ValidationStageResult } from "../../src/contracts/stages.js";
import type { WorkspaceRevisionMeasurement } from "../../src/contracts/sources.js";
import type {
  CaptureTaskContinuationInput,
  CleanupCancellationSnapshotAuthorizationsInput,
  CleanupWorkspaceInput,
  MeasureWorkspaceRevisionInput,
  PrepareWorkspaceInput,
  RestoreTaskContinuationInput,
} from "../../src/contracts/workspace.js";
import { brandCandidateAgentPolicyVersion } from "../../src/decode/candidates.js";
import { brandSnapshotContentDigest } from "../../src/decode/digests.js";
import {
  unavailableInvocationUsage,
  trustedInvocationUsage,
} from "../../src/pure/resource-usage.js";
import type { ModelInvocationResourceUsageV1 } from "../../src/contracts/resource-usage.js";
import {
  acceptedReview,
  binding,
  blockedImplementation,
  blockedReview,
  changesRequiredReview,
  completedImplementation,
  snapshotRef,
  TA011_REPORT_TASK_ID,
  TA011_TREE,
  workspaceRef,
} from "./ta011-fixtures.js";

export type PipelineScenario =
  | "happy"
  | "one_changes_required"
  /** One changes_required correction on every product task, not just the first. */
  | "every_task_one_changes_required"
  | "failed_domain_then_accept"
  | "corrections_to_limit_then_accept"
  | "corrections_to_current_limit"
  | "executor_invalid_then_valid"
  | "executor_invalid_to_current_limit"
  | "reviewer_invalid_then_valid"
  | "reviewer_invalid_to_current_limit"
  | "blocked_impl_impossible_accepted"
  | "cancel_during_executor"
  | "cancel_during_validation"
  | "executor_external_block"
  | "validation_external_block"
  | "infra_retry_then_success"
  | "live_queries_during_validation"
  | "cleanup_fails_after_ready"
  | "cleanup_fails_after_cancel"
  | "cancellation_auth_cleanup_fails"
  /** Test-only gate: pause inside runExecutor until releasePause(). */
  | "pause_during_executor"
  /** Reject implementation report → RunTask FailedResult. */
  | "impl_report_rejected";

export interface FakePipelineCounters {
  executorSpawns: number;
  correctionSpawns: number;
  snapshotPrepares: number;
  cleanupCalls: number;
  cancellationAuthCleanupCalls: number;
  validationCalls: number;
  assembleCalls: number;
  measureCalls: number;
  /** Per reviewer call: whether it was a final round and carried a prior review. */
  reviewRounds: { final: boolean; hasPrior: boolean }[];
}

export interface FakePipelineControl {
  /**
   * Resolves when the first pause occurrence is entered.
   * Equivalent to `waitUntilPauseCount(1)`.
   * If the first pause is already active (or was already entered), resolves
   * immediately — callers may poll workflow state first, then wait.
   */
  waitUntilPaused: () => Promise<void>;
  /**
   * Resolves when pause occurrence `count` (1-based) has been entered.
   * Resolves immediately if `pauseCount >= count`. Releasing a pause does not
   * increment the count. Invalid counts fail synchronously.
   */
  waitUntilPauseCount: (count: number) => Promise<void>;
  /**
   * Release only the currently active pause (if any).
   * A release with no active pause is a no-op and does not skip a future pause.
   */
  releasePause: () => void;
}

/**
 * Controllable fake Activities for TA011 Temporal integration tests.
 * Returns contract-shaped trusted results; never invokes real models.
 */
export function createTa011FakeActivities(
  scenario: PipelineScenario,
  options?: { readonly trustedTokensPerInvocation?: number },
) {
  const counters: FakePipelineCounters = {
    executorSpawns: 0,
    correctionSpawns: 0,
    snapshotPrepares: 0,
    cleanupCalls: 0,
    cancellationAuthCleanupCalls: 0,
    validationCalls: 0,
    assembleCalls: 0,
    measureCalls: 0,
    reviewRounds: [],
  };

  const invocationUsage = (): ModelInvocationResourceUsageV1 =>
    options?.trustedTokensPerInvocation !== undefined
      ? trustedInvocationUsage({
          totalTokens: options.trustedTokensPerInvocation,
        })
      : unavailableInvocationUsage();

  let workspace: WorkspaceRef = workspaceRef("ws-ta011");
  const currentPolicy = resolveOrchestrationPolicy(SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  let changesRequiredRemaining =
    scenario === "one_changes_required" ||
    scenario === "every_task_one_changes_required"
      ? 1
      : scenario === "corrections_to_limit_then_accept"
        ? currentPolicy.maxCorrectionAttempts
        : scenario === "corrections_to_current_limit"
          ? currentPolicy.maxCorrectionAttempts + 1
          : 0;
  let executorInvalidRemaining =
    scenario === "executor_invalid_then_valid"
      ? 1
      : scenario === "executor_invalid_to_current_limit"
        ? currentPolicy.maxExecutorRenderAttempts
        : 0;
  let reviewerInvalidRemaining =
    scenario === "reviewer_invalid_then_valid"
      ? 1
      : scenario === "reviewer_invalid_to_current_limit"
        ? currentPolicy.maxReviewRenderAttempts
        : 0;
  let failedDomainPending = scenario === "failed_domain_then_accept";
  let infraRetryPending = scenario === "infra_retry_then_success";
  let cleanupShouldFail =
    scenario === "cleanup_fails_after_ready" ||
    scenario === "cleanup_fails_after_cancel";
  let lastImplementation:
    | ReturnType<typeof completedImplementation>
    | ReturnType<typeof blockedImplementation>
    | undefined;
  let lastSnapshot: ReturnType<typeof snapshotRef> | undefined;

  /** Monotonic count of pause occurrences entered (not released). */
  let pauseCount = 0;
  let pauseResolve: (() => void) | undefined;
  const pauseWaiters: Array<{ count: number; resolve: () => void }> = [];

  function notifyPauseWaiters(): void {
    let i = 0;
    while (i < pauseWaiters.length) {
      const waiter = pauseWaiters[i]!;
      if (pauseCount >= waiter.count) {
        pauseWaiters.splice(i, 1);
        waiter.resolve();
      } else {
        i += 1;
      }
    }
  }

  function assertPauseCount(count: number): void {
    if (!Number.isInteger(count) || count <= 0) {
      throw new TypeError(
        `waitUntilPauseCount: count must be a positive integer, got ${String(count)}`,
      );
    }
  }

  function waitUntilPauseCount(count: number): Promise<void> {
    assertPauseCount(count);
    if (pauseCount >= count) {
      return Promise.resolve();
    }
    return new Promise<void>((resolve) => {
      pauseWaiters.push({ count, resolve });
    });
  }

  /**
   * Observe a pause point without blocking on releasePause (cancel-wait paths).
   * Increments pauseCount exactly once and wakes waiters.
   */
  function markPausedOccurrence(): void {
    pauseCount += 1;
    notifyPauseWaiters();
  }

  /**
   * Enter a releasable pause: increment pauseCount, notify waiters, block until
   * releasePause(). Does not re-arm waitUntilPaused away from the active pause.
   */
  /**
   * Enter a releasable pause: arm release hook, increment pauseCount, notify
   * waiters, then block until releasePause(). Setting pauseResolve before
   * notify avoids losing a synchronous releasePause from a woken waiter.
   */
  async function enterPause(): Promise<void> {
    const pausePromise = new Promise<void>((resolve) => {
      pauseResolve = resolve;
    });
    markPausedOccurrence();
    await pausePromise;
  }

  const control: FakePipelineControl = {
    waitUntilPaused: () => waitUntilPauseCount(1),
    waitUntilPauseCount,
    releasePause: () => {
      const resolve = pauseResolve;
      pauseResolve = undefined;
      resolve?.();
    },
  };

  async function maybePauseAtValidation(): Promise<void> {
    if (scenario === "cancel_during_validation") {
      markPausedOccurrence();
      const { Context, CancelledFailure } = await import(
        "@temporalio/activity"
      );
      const signal = Context.current().cancellationSignal;
      await new Promise<never>((_resolve, reject) => {
        if (signal.aborted) {
          reject(new CancelledFailure("validation cancelled"));
          return;
        }
        signal.addEventListener("abort", () => {
          reject(new CancelledFailure("validation cancelled"));
        });
      });
    }
    if (scenario === "live_queries_during_validation") {
      await enterPause();
    }
  }

  async function maybePauseAtExecutor(): Promise<void> {
    if (scenario !== "pause_during_executor") {
      return;
    }
    await enterPause();
  }

  const workspaceActivities = {
    async loadTaskContext(
      input: LoadTaskContextInput,
    ): Promise<TrustedTaskContext> {
      return {
        reportTaskId: TA011_REPORT_TASK_ID,
        taskNamedCommands: ["test:unit"],
        repositoryKey: input.repositoryKey,
        taskKey: input.taskKey,
        agentPolicyVersion: input.agentPolicyVersion,
      };
    },
    async prepareWorkspace(input: PrepareWorkspaceInput): Promise<WorkspaceRef> {
      if (scenario === "every_task_one_changes_required") {
        changesRequiredRemaining = 1;
      }
      workspace = workspaceRef(`ws-${input.executionScopeKey.slice(0, 8)}`);
      return workspace;
    },
    async captureTaskContinuation(input: CaptureTaskContinuationInput) {
      return {
        objectId: `obj.${(input.checkpointId === "terminal" ? "c" : "d").repeat(64)}`,
        treeRevision: TA011_TREE,
        contentDigest: brandSnapshotContentDigest(`sha256:${"aa".repeat(32)}`),
      };
    },
    async restoreTaskContinuation(input: RestoreTaskContinuationInput) {
      return { restoredTreeRevision: input.snapshot.treeRevision };
    },
    async measureWorkspaceRevision(
      input: MeasureWorkspaceRevisionInput,
    ): Promise<WorkspaceRevisionMeasurement> {
      counters.measureCalls += 1;
      return {
        measurement: binding("measure", "a1"),
        workspaceRef: input.workspaceRef,
        treeRevision: TA011_TREE,
        executionScopeKey: input.executionScopeKey,
        taskKey: input.taskKey,
        requestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: input.logicalImplementationAttempt,
      };
    },
    async prepareReviewSnapshot(
      input: PrepareReviewSnapshotInput,
    ): Promise<ReturnType<typeof snapshotRef>> {
      counters.snapshotPrepares += 1;
      lastSnapshot = snapshotRef({
        scope: input.executionScopeKey,
        taskKey: input.taskKey,
        correlation: input.requestCorrelationId,
        logicalReviewAttempt: input.logicalReviewAttempt,
        implementationReport: input.implementationReport,
        workspaceRef: input.workspaceRef,
      });
      return lastSnapshot;
    },
    async cleanupWorkspace(
      _input: CleanupWorkspaceInput,
    ): Promise<{ cleaned: true }> {
      counters.cleanupCalls += 1;
      if (cleanupShouldFail) {
        cleanupShouldFail = false;
        // Retryable infrastructure failure — Workflow must still keep terminal.
        throw ApplicationFailure.create({
          message: "simulated cleanup failure",
          nonRetryable: true,
          type: "SimulatedCleanupFailure",
        });
      }
      return { cleaned: true };
    },
    async cleanupCancellationSnapshotAuthorizations(
      _input: CleanupCancellationSnapshotAuthorizationsInput,
    ): Promise<{ cleaned: true }> {
      counters.cancellationAuthCleanupCalls += 1;
      if (scenario === "cancellation_auth_cleanup_fails") {
        throw ApplicationFailure.create({
          message: "simulated cancellation auth cleanup failure",
          nonRetryable: true,
          type: "SimulatedCancellationAuthCleanupFailure",
        });
      }
      return { cleaned: true };
    },
  };

  const executorActivities = {
    async runExecutor(input: RunExecutorInput): Promise<ExecutionStageResult> {
      counters.executorSpawns += 1;
      if (
        scenario === "cancel_during_executor" ||
        scenario === "cleanup_fails_after_cancel" ||
        scenario === "cancellation_auth_cleanup_fails"
      ) {
        // Signal that child is open/running before waiting on cancel (parent-close tests).
        markPausedOccurrence();
        const { Context, CancelledFailure } = await import(
          "@temporalio/activity"
        );
        const signal = Context.current().cancellationSignal;
        await new Promise<never>((_resolve, reject) => {
          if (signal.aborted) {
            reject(new CancelledFailure("executor cancelled"));
            return;
          }
          signal.addEventListener("abort", () => {
            reject(new CancelledFailure("executor cancelled"));
          });
        });
      }
      await maybePauseAtExecutor();
      if (scenario === "executor_external_block") {
        return {
          kind: "blocked",
          blockerEvidence: binding(
            `exec-block-${input.logicalImplementationAttempt}`,
            "ab",
          ),
          externalBlockCodes: ["external_prerequisite"],
          resourceUsage: invocationUsage(),
        };
      }
      if (executorInvalidRemaining > 0) {
        executorInvalidRemaining -= 1;
        return { kind: "render_invalid", resourceUsage: invocationUsage() };
      }
      return {
        kind: "draft_ready",
        executionDraft: binding(
          `draft-${input.logicalImplementationAttempt}-${input.renderAttempt}`,
          "11",
        ),
        workspaceChange: binding(
          `change-${input.logicalImplementationAttempt}`,
          "22",
        ),
        resourceUsage: invocationUsage(),
      };
    },
    async runCorrection(input: RunCorrectionInput): Promise<ExecutionStageResult> {
      counters.correctionSpawns += 1;
      if (input.trigger.kind === "validation_failed") {
        assertBinding(input.trigger.validationResult);
        assertBinding(input.trigger.priorDraft);
      } else {
        assertBinding(input.trigger.implementationReport);
        assertBinding(input.trigger.reviewResult);
      }
      if (executorInvalidRemaining > 0) {
        executorInvalidRemaining -= 1;
        return { kind: "render_invalid", resourceUsage: invocationUsage() };
      }
      return {
        kind: "draft_ready",
        executionDraft: binding(
          `correction-draft-${input.logicalImplementationAttempt}-${input.renderAttempt}`,
          "33",
        ),
        workspaceChange: binding(
          `correction-change-${input.logicalImplementationAttempt}`,
          "44",
        ),
        resourceUsage: invocationUsage(),
      };
    },
  };

  const validationActivities = {
    async runValidation(input: RunValidationInput): Promise<ValidationStageResult> {
      counters.validationCalls += 1;
      await maybePauseAtValidation();
      if (failedDomainPending) {
        failedDomainPending = false;
        return {
          kind: "failed_domain",
          validationResult: binding(
            `domain-fail-${input.logicalImplementationAttempt}`,
            "55",
          ),
        };
      }
      if (scenario === "validation_external_block") {
        return {
          kind: "blocked_external",
          validationResult: binding(
            `validation-blocked-${input.logicalImplementationAttempt}`,
            "67",
          ),
          measuredTreeRevision: TA011_TREE,
          externalBlockCodes: ["external_prerequisite"],
        };
      }
      return {
        kind: "passed",
        validationResult: binding(
          `validation-${input.logicalImplementationAttempt}`,
          "66",
        ),
        validatedTreeRevision: TA011_TREE,
      };
    },
    async assembleImplementationReport(
      input: AssembleImplementationReportInput,
    ): Promise<ImplementationReportCandidateEnvelope> {
      counters.assembleCalls += 1;
      if (infraRetryPending) {
        infraRetryPending = false;
        // Retryable Activity failure — Temporal retries; logical counters must not move.
        // runValidation is single-attempt (drafts survive timeouts), so the
        // retry is exercised on report assembly, which keeps DEFAULT_RETRY.
        throw ApplicationFailure.create({
          message: "simulated retryable report assembly failure",
          nonRetryable: false,
          type: "SimulatedRetryableFailure",
        });
      }
      if (input.source.kind === "validation" && input.source.validationKind === "passed") {
        return {
          status: "completed",
          report: binding(`assembled-${input.logicalImplementationAttempt}`, "77"),
          executionScopeKey: input.executionScopeKey,
          sourceTaskKey: input.taskKey,
          sourceRequestCorrelationId: input.requestCorrelationId,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          policyVersion: brandCandidateAgentPolicyVersion(input.observedPolicyVersion),
          source: input.source,
        };
      }
      if (input.source.kind === "validation") {
        return {
          status: "blocked",
          report: binding(`assembled-blocked-${input.logicalImplementationAttempt}`, "78"),
          executionScopeKey: input.executionScopeKey,
          sourceTaskKey: input.taskKey,
          sourceRequestCorrelationId: input.requestCorrelationId,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          policyVersion: brandCandidateAgentPolicyVersion(input.observedPolicyVersion),
          source: input.source,
        };
      }
      return {
        status: "blocked",
        report: binding(`assembled-exec-blocked-${input.logicalImplementationAttempt}`, "79"),
        executionScopeKey: input.executionScopeKey,
        sourceTaskKey: input.taskKey,
        sourceRequestCorrelationId: input.requestCorrelationId,
        logicalImplementationAttempt: input.logicalImplementationAttempt,
        policyVersion: brandCandidateAgentPolicyVersion(input.observedPolicyVersion),
        source: input.source,
      };
    },
  };

  const reportValidatorActivities = {
    async validateImplementationReport(
      input: ValidateImplementationReportInput,
    ): Promise<ValidateImplementationReportActivityResult> {
      if (scenario === "impl_report_rejected") {
        return { kind: "rejected", code: "implementation_report_invalid" };
      }
      if (scenario === "blocked_impl_impossible_accepted") {
        lastImplementation = blockedImplementation({
          scope: input.expectedExecutionScopeKey,
          taskKey: input.expectedTaskKey,
          correlation: input.expectedRequestCorrelationId,
          logicalImplementationAttempt:
            input.expectedLogicalImplementationAttempt,
          codes: ["external_prerequisite"],
        });
        return { kind: "validated", implementation: lastImplementation };
      }
      if (input.candidate.status === "blocked") {
        const codes =
          input.expectedSource.kind === "executor_blocked"
            ? input.expectedSource.externalBlockCodes
            : input.expectedSource.kind === "validation" &&
                input.expectedSource.validationKind === "blocked_external"
              ? input.expectedSource.externalBlockCodes
              : (["external_prerequisite"] as const);
        const base = blockedImplementation({
          scope: input.expectedExecutionScopeKey,
          taskKey: input.expectedTaskKey,
          correlation: input.expectedRequestCorrelationId,
          logicalImplementationAttempt:
            input.expectedLogicalImplementationAttempt,
          codes,
        });
        lastImplementation = {
          ...base,
          report: input.candidate.report,
          source: input.expectedSource,
          declaredExternalBlockCodes: codes,
        };
        return { kind: "validated", implementation: lastImplementation };
      }
      lastImplementation = completedImplementation({
        scope: input.expectedExecutionScopeKey,
        taskKey: input.expectedTaskKey,
        correlation: input.expectedRequestCorrelationId,
        logicalImplementationAttempt:
          input.expectedLogicalImplementationAttempt,
        report: input.candidate.report,
        validationResult:
          input.expectedSource.kind === "validation"
            ? input.expectedSource.validationResult
            : binding("n/a", "00"),
      });
      return { kind: "validated", implementation: lastImplementation };
    },
    async validateReviewResult(
      input: ValidateReviewResultInput,
    ): Promise<ValidateReviewResultActivityResult> {
      if (reviewerInvalidRemaining > 0) {
        reviewerInvalidRemaining -= 1;
        return {
          kind: "rejected",
          code: "review_result_invalid",
          protocolDiagnostic: {
            schemaVersion: "reviewer-render-protocol-diagnostic/1",
            logicalReviewAttempt: input.expectedLogicalReviewAttempt,
            renderAttempt: input.expectedRenderAttempt,
            protocolFailureClass: "schema_invalid",
            reviewByteLength: 42,
            reviewSha256Hex: "a".repeat(64),
            decoderCategories: ["commands_reviewed"],
          },
        };
      }
      if (!lastImplementation) {
        return { kind: "rejected", code: "orchestration_invariant_failed" };
      }
      const expectedSnap = input.expectedReviewSnapshotRef;
      if (scenario === "blocked_impl_impossible_accepted") {
        if (lastImplementation.status !== "blocked") {
          return { kind: "rejected", code: "orchestration_invariant_failed" };
        }
        const forgedAccepted = acceptedReview({
          implementation: completedImplementation({
            scope: lastImplementation.executionScopeKey,
            taskKey: lastImplementation.taskKey,
            correlation: lastImplementation.requestCorrelationId,
            logicalImplementationAttempt:
              lastImplementation.logicalImplementationAttempt,
            report: lastImplementation.report,
          }),
          logicalReviewAttempt: input.expectedLogicalReviewAttempt,
          renderAttempt: input.expectedRenderAttempt,
          reviewSnapshotRef: expectedSnap,
        });
        return { kind: "validated", review: forgedAccepted };
      }
      if (lastImplementation.status === "blocked") {
        return {
          kind: "validated",
          review: blockedReview({
            implementation: lastImplementation,
            logicalReviewAttempt: input.expectedLogicalReviewAttempt,
            renderAttempt: input.expectedRenderAttempt,
            reviewSnapshotRef: expectedSnap,
          }),
        };
      }
      if (changesRequiredRemaining > 0) {
        changesRequiredRemaining -= 1;
        return {
          kind: "validated",
          review: {
            ...changesRequiredReview({
              implementation: lastImplementation,
              logicalReviewAttempt: input.expectedLogicalReviewAttempt,
              renderAttempt: input.expectedRenderAttempt,
            }),
            reviewedSnapshotId: expectedSnap.authorization.snapshotId,
            reviewedSnapshotContentDigest:
              expectedSnap.authorization.objectRef.contentDigest,
            reviewedSnapshotAuthorizationDigest: expectedSnap.authorizationDigest,
          },
        };
      }
      return {
        kind: "validated",
        review: acceptedReview({
          implementation: lastImplementation,
          logicalReviewAttempt: input.expectedLogicalReviewAttempt,
          renderAttempt: input.expectedRenderAttempt,
          reviewSnapshotRef: expectedSnap,
        }),
      };
    },
  };

  const reviewerActivities = {
    async runReviewer(input: RunReviewerInput): Promise<ReviewCandidateEnvelope> {
      counters.reviewRounds.push({
        final: input.finalReviewRound === true,
        hasPrior: input.priorReviewResult !== undefined,
      });
      return {
        review: binding(
          `raw-review-${input.logicalReviewAttempt}-${input.renderAttempt}`,
          "88",
        ),
        reviewSnapshotRef: input.reviewSnapshotRef,
        sourceImplementationReport: input.implementation.report,
        reviewedEvidenceSetDigest: input.evidenceSet.digest,
        sourceExecutionScopeKey: input.executionScopeKey,
        expectedTreeRevision: input.implementation.validatedTreeRevision,
        observedSnapshotTreeRevision: input.implementation.validatedTreeRevision,
        snapshotContentDigest:
          input.reviewSnapshotRef.authorization.objectRef.contentDigest,
        snapshotAuthorizationDigest: input.reviewSnapshotRef.authorizationDigest,
        sourceTaskKey: input.taskKey,
        sourceRequestCorrelationId: input.requestCorrelationId,
        logicalReviewAttempt: input.logicalReviewAttempt,
        renderAttempt: input.renderAttempt,
        resourceUsage: invocationUsage(),
      };
    },
  };

  return {
    counters,
    control,
    workspaceActivities,
    executorActivities,
    validationActivities,
    reportValidatorActivities,
    reviewerActivities,
    getLastSnapshot: () => lastSnapshot,
  };
}

function assertBinding(value: { ref: string; digest: string }): void {
  if (!value.ref || !value.digest) {
    throw new Error("missing correction trigger binding");
  }
}
