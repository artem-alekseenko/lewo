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
