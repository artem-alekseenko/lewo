import type { ReviewSnapshotRef } from "../contracts/review.js";
import type { WorkspaceRevisionMeasurement } from "../contracts/sources.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeCleanupWorkspaceInput,
  decodeMeasureWorkspaceRevisionInput,
  decodePrepareReviewSnapshotInput,
  decodePrepareWorkspaceInput,
} from "../decode/workspace-activity.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "./activity-context.js";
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

/**
 * Production Temporal Activities for agent-workspace.
 * Each Activity decodes the unknown Temporal payload, then verifies trusted
 * Temporal scope, then calls the service.
 */
export function createWorkspaceActivities(service: WorkspaceService): {
  prepareWorkspace: (input: unknown) => Promise<WorkspaceRef>;
  measureWorkspaceRevision: (
    input: unknown,
  ) => Promise<WorkspaceRevisionMeasurement>;
  prepareReviewSnapshot: (input: unknown) => Promise<ReviewSnapshotRef>;
  cleanupWorkspace: (input: unknown) => Promise<{ cleaned: true }>;
} {
  return {
    async prepareWorkspace(input: unknown): Promise<WorkspaceRef> {
      const decoded = decodeActivityInputOrFail(() =>
        decodePrepareWorkspaceInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return service.prepareWorkspace(decoded);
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
      return service.measureWorkspaceRevision(decoded);
    },

    async prepareReviewSnapshot(input: unknown): Promise<ReviewSnapshotRef> {
      const decoded = decodeActivityInputOrFail(() =>
        decodePrepareReviewSnapshotInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return service.prepareReviewSnapshot(decoded);
    },

    async cleanupWorkspace(input: unknown): Promise<{ cleaned: true }> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeCleanupWorkspaceInput(input),
      );
      requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });
      return service.cleanupWorkspace(decoded);
    },
  };
}

export type WorkspaceActivities = ReturnType<typeof createWorkspaceActivities>;
