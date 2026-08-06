import type {
  ArtifactDigest,
  AuthorizationDigest,
  EvidenceSetDigest,
  SourceBindingDigest,
} from "../contracts/digests.js";
import type { ExecutionScopeKey, TreeRevision } from "../contracts/identifiers.js";

/**
 * Pure local idempotency key builders (identity construction only).
 * All keys begin with `<ExecutionScopeKey>:…`.
 */

export function workspaceActivityKey(scope: ExecutionScopeKey): string {
  return `${scope}:workspace:0`;
}

export function measureRevisionActivityKey(
  scope: ExecutionScopeKey,
  logicalImplementationAttempt: number,
): string {
  return `${scope}:measure-revision:${logicalImplementationAttempt}`;
}

export function prepareSnapshotActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalReviewAttempt: number;
  implementationReportDigest: ArtifactDigest;
  treeRevision: TreeRevision;
}): string {
  return `${input.executionScopeKey}:snapshot:${input.logicalReviewAttempt}:${input.implementationReportDigest}:${input.treeRevision}`;
}

export function validateImplActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  reportDigest: ArtifactDigest;
  sourceBindingDigest: SourceBindingDigest;
  logicalImplementationAttempt: number;
}): string {
  return `${input.executionScopeKey}:validate-impl:${input.reportDigest}:${input.sourceBindingDigest}:${input.logicalImplementationAttempt}`;
}

export function reviewerActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalReviewAttempt: number;
  implementationReportDigest: ArtifactDigest;
  evidenceSetDigest: EvidenceSetDigest;
  treeRevision: TreeRevision;
  authorizationDigest: AuthorizationDigest;
  renderAttempt: number;
}): string {
  return `${input.executionScopeKey}:review:${input.logicalReviewAttempt}:${input.implementationReportDigest}:${input.evidenceSetDigest}:${input.treeRevision}:${input.authorizationDigest}:render:${input.renderAttempt}`;
}

export function validateReviewActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  candidateReviewDigest: ArtifactDigest;
  candidateSourceImplementationReportDigest: ArtifactDigest;
  candidateReviewedEvidenceSetDigest: EvidenceSetDigest;
  snapshotId: string;
  authorizationDigest: AuthorizationDigest;
  renderAttempt: number;
}): string {
  return `${input.executionScopeKey}:validate-review:${input.candidateReviewDigest}:${input.candidateSourceImplementationReportDigest}:${input.candidateReviewedEvidenceSetDigest}:${input.snapshotId}:${input.authorizationDigest}:${input.renderAttempt}`;
}

export function cleanupActivityKey(scope: ExecutionScopeKey): string {
  return `${scope}:cleanup`;
}

/** Cancellation-owned run-local snapshot authorization cleanup identity. */
export function cleanupCancellationSnapshotAuthActivityKey(
  scope: ExecutionScopeKey,
): string {
  return `${scope}:cleanup-cancellation-snapshot-auth`;
}

export function executorActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): string {
  return `${input.executionScopeKey}:executor:${input.logicalImplementationAttempt}:render:${input.renderAttempt}`;
}

export function validationActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
}): string {
  return `${input.executionScopeKey}:validation:${input.logicalImplementationAttempt}`;
}

export function assembleActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
}): string {
  return `${input.executionScopeKey}:assemble:${input.logicalImplementationAttempt}`;
}

/**
 * Physical correction identity includes render attempt so regeneration does not
 * collide with a prior invalid render under the same logical implementation.
 * Shape: `<scope>:correction:<logicalImplementationAttempt>:render:<renderAttempt>`
 */
export function correctionActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): string {
  return `${input.executionScopeKey}:correction:${input.logicalImplementationAttempt}:render:${input.renderAttempt}`;
}

export function loadTaskContextActivityKey(
  scope: ExecutionScopeKey,
): string {
  return `${scope}:task-context:0`;
}

/**
 * Commit Activity idempotency key — begins with SOURCE ExecutionScopeKey and
 * incorporates immutable commit identity (source run + accepted tree).
 */
export function commitActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  sourceFirstExecutionRunId: string;
  acceptedRevision: TreeRevision;
}): string {
  return `${input.executionScopeKey}:commit:${input.sourceFirstExecutionRunId}:${input.acceptedRevision}`;
}
