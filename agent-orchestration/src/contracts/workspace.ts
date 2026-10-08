import type { ArtifactBinding } from "./artifacts.js";
import type { SnapshotObjectRef } from "./review.js";
import type { ExecutionScopeKey, TreeRevision, WorkspaceRef } from "./identifiers.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";

/**
 * Production prepareWorkspace Activity input.
 * executionScopeKey is verified against Temporal Activity context, not trusted as sole authority.
 */
export interface PrepareWorkspaceInput {
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  repositoryKey: string;
  baseRevision: string;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
}

export interface MeasureWorkspaceRevisionInput {
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
}

export interface CleanupWorkspaceInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
}

/** Capture a content-addressed archive before a retryable scope is cleaned. */
export interface CaptureTaskContinuationInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  checkpointId: "post-executor" | "terminal";
}

/** Restore into a newly prepared worktree, after trusted retry admission. */
export interface RestoreTaskContinuationInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  sourceBaseRevision: TreeRevision;
  snapshot: SnapshotObjectRef;
}

/**
 * Cancellation-owned cleanup of run-local ReviewSnapshot authorization records.
 * Distinct from generic workspace cleanup (mutable worktree / registry).
 * Never deletes globally reusable SnapshotObjects.
 */
export interface CleanupCancellationSnapshotAuthorizationsInput {
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
}

/** Versioned measurement artifact payload (no self-referential measurement binding). */
export interface WorkspaceRevisionMeasurementPayloadV1 {
  schemaVersion: "workspace-revision-measurement/1";
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
}

/** Re-export PrepareReviewSnapshotInput home for Activity wiring clarity. */
export type { PrepareReviewSnapshotInput } from "./review.js";
export type { WorkspaceRevisionMeasurement } from "./sources.js";
export type { ArtifactBinding };
