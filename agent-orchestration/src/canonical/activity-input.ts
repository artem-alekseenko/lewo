import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ActivityInputDigest } from "../contracts/digests.js";
import type { RunExecutorInput } from "../contracts/executor.js";
import type {
  CleanupWorkspaceInput,
  MeasureWorkspaceRevisionInput,
  PrepareWorkspaceInput,
} from "../contracts/workspace.js";
import type { PrepareReviewSnapshotInput } from "../contracts/review.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import { brandActivityInputDigest } from "../decode/digests.js";
import { sha256HexDigest } from "../validate/hash.js";

/**
 * Production ActivityInputDigest = sha256(versioned canonical semantic input).
 * Semantic identity only — never classified as artifact_digest_mismatch.
 */
export function sha256ActivityInputDigest(
  canonicalUtf8: string,
): ActivityInputDigest {
  return brandActivityInputDigest(
    sha256HexDigest(new TextEncoder().encode(canonicalUtf8)),
  );
}

export function canonicalizePrepareWorkspaceInput(
  input: PrepareWorkspaceInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/prepare-workspace/1",
    repositoryKey: input.repositoryKey,
    baseRevision: input.baseRevision,
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function digestPrepareWorkspaceInput(
  input: PrepareWorkspaceInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizePrepareWorkspaceInput(input));
}

export function canonicalizeMeasureWorkspaceRevisionInput(
  input: MeasureWorkspaceRevisionInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/measure-workspace-revision/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
  });
}

export function digestMeasureWorkspaceRevisionInput(
  input: MeasureWorkspaceRevisionInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeMeasureWorkspaceRevisionInput(input),
  );
}

export function canonicalizePrepareReviewSnapshotInput(
  input: PrepareReviewSnapshotInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/prepare-review-snapshot/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    treeRevision: input.treeRevision,
    implementationReport: canonicalizeArtifactBinding(
      input.implementationReport,
    ),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalReviewAttempt: input.logicalReviewAttempt,
  });
}

export function digestPrepareReviewSnapshotInput(
  input: PrepareReviewSnapshotInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizePrepareReviewSnapshotInput(input),
  );
}

export function canonicalizeCleanupWorkspaceInput(
  input: CleanupWorkspaceInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/cleanup-workspace/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function digestCleanupWorkspaceInput(
  input: CleanupWorkspaceInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeCleanupWorkspaceInput(input));
}

export function canonicalizeRunExecutorInput(input: RunExecutorInput): string {
  return JSON.stringify({
    schemaVersion: "activity-input/run-executor/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
    agentPolicyVersion: input.agentPolicyVersion,
  });
}

export function digestRunExecutorInput(
  input: RunExecutorInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeRunExecutorInput(input));
}

function canonicalizeWorkspaceRef(ref: WorkspaceRef): { id: string } {
  return { id: ref.id };
}

function canonicalizeArtifactBinding(binding: ArtifactBinding): {
  ref: string;
  digest: string;
} {
  return { ref: binding.ref, digest: binding.digest };
}
