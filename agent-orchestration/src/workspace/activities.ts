import type { ReviewSnapshotRef } from "../contracts/review.js";
import type { WorkspaceRevisionMeasurement } from "../contracts/sources.js";
import type { TrustedTaskContext } from "../contracts/task-context.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeLoadTaskContextInput,
} from "../decode/task-context-activity.js";
import {
  decodeCleanupCancellationSnapshotAuthorizationsInput,
  decodeCleanupWorkspaceInput,
  decodeCaptureTaskContinuationInput,
  decodeRestoreTaskContinuationInput,
  decodeMeasureWorkspaceRevisionInput,
  decodePrepareReviewSnapshotInput,
  decodePrepareWorkspaceInput,
} from "../decode/workspace-activity.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "./activity-context.js";
import { Context } from "@temporalio/activity";
import type { LoadTaskContextInput } from "../contracts/task-context.js";
import type { WorkspaceService } from "./service.js";

function decodeActivityInputOrFail<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "malformed Activity input",
      );
    }
    throw error;
  }
}

function runBoundaryGuarded<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    rethrowKnownBoundaryAsNonRetryable(error);
  }
}

/**
 * Production Temporal Activities for agent-workspace.
 * Each Activity decodes the unknown Temporal payload, then verifies trusted
 * Temporal scope, then calls the service.
 */
export function createWorkspaceActivities(
  service: WorkspaceService,
  preflight?: (input: LoadTaskContextInput, task: TrustedTaskContext, signal: AbortSignal) => Promise<void>,
): {
  loadTaskContext: (input: unknown) => Promise<TrustedTaskContext>;
  prepareWorkspace: (input: unknown) => Promise<WorkspaceRef>;
  captureTaskContinuation: (input: unknown) => Promise<import("../contracts/review.js").SnapshotObjectRef>;
  restoreTaskContinuation: (input: unknown) => Promise<{ restoredTreeRevision: string }>;
  measureWorkspaceRevision: (
    input: unknown,
  ) => Promise<WorkspaceRevisionMeasurement>;
  prepareReviewSnapshot: (input: unknown) => Promise<ReviewSnapshotRef>;
  cleanupWorkspace: (input: unknown) => Promise<{ cleaned: true }>;
  cleanupCancellationSnapshotAuthorizations: (
    input: unknown,
  ) => Promise<{ cleaned: true }>;
} {
  return {
    async loadTaskContext(input: unknown): Promise<TrustedTaskContext> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeLoadTaskContextInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      const task = runBoundaryGuarded(() => service.loadTaskContext(decoded));
      if (preflight !== undefined) {
        const activity = Context.current();
        activity.heartbeat({ phase: "task_environment_preflight" });
        const timer = setInterval(() => activity.heartbeat({ phase: "task_environment_preflight" }), 5_000);
        try {
          await preflight(decoded, task, activity.cancellationSignal);
        } finally {
          clearInterval(timer);
        }
      }
      return task;
    },

    async prepareWorkspace(input: unknown): Promise<WorkspaceRef> {
      const decoded = decodeActivityInputOrFail(() =>
        decodePrepareWorkspaceInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.prepareWorkspace(decoded));
    },

    async captureTaskContinuation(input: unknown) {
      const decoded = decodeActivityInputOrFail(() => decodeCaptureTaskContinuationInput(input));
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.captureTaskContinuation(decoded));
    },

    async restoreTaskContinuation(input: unknown) {
      const decoded = decodeActivityInputOrFail(() => decodeRestoreTaskContinuationInput(input));
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.restoreTaskContinuation(decoded));
    },

    async measureWorkspaceRevision(
      input: unknown,
    ): Promise<WorkspaceRevisionMeasurement> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeMeasureWorkspaceRevisionInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.measureWorkspaceRevision(decoded));
    },

    async prepareReviewSnapshot(input: unknown): Promise<ReviewSnapshotRef> {
      const decoded = decodeActivityInputOrFail(() =>
        decodePrepareReviewSnapshotInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.prepareReviewSnapshot(decoded));
    },

    async cleanupWorkspace(input: unknown): Promise<{ cleaned: true }> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeCleanupWorkspaceInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() => service.cleanupWorkspace(decoded));
    },

    async cleanupCancellationSnapshotAuthorizations(
      input: unknown,
    ): Promise<{ cleaned: true }> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeCleanupCancellationSnapshotAuthorizationsInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return runBoundaryGuarded(() =>
        service.cleanupCancellationSnapshotAuthorizations(decoded),
      );
    },
  };
}

export type WorkspaceActivities = ReturnType<typeof createWorkspaceActivities>;
