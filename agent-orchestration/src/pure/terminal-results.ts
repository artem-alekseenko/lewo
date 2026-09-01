import type {
  NonEmptyExternalBlockCodes,
  OrchestrationPolicyV1,
  WorkflowFailureCode,
} from "../contracts/enums.js";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type {
  ExecutionScopeKey,
  TreeRevision,
  WorkspaceRef,
} from "../contracts/identifiers.js";
import type { RunTaskResult } from "../contracts/results.js";
import type { RunTaskResourceUsageV1 } from "../contracts/resource-usage.js";
import type {
  CancelledResult,
  CorrectionLimitBlockedResult,
  ExternalBlockedResult,
  FailedResult,
  ReadyForCommitResult,
} from "../contracts/results.js";
import type {
  ReviewSnapshotRef,
  ValidatedAcceptedReview,
  ValidatedBlockedReview,
  ValidatedReviewResult,
} from "../contracts/review.js";
import type {
  ValidatedBlockedImplementationReport,
  ValidatedCompletedImplementationReport,
  ValidatedImplementationReport,
} from "../contracts/validation.js";
import { classifyTerminalFailure } from "./failure-classifier.js";

export interface TerminalIdentity {
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  correctionAttempts: number;
}

/**
 * Trusted provenance for ReadyForCommit / ExternalBlocked terminals.
 * `currentReviewSnapshotRef` is the snapshot prepared for this exact review
 * iteration. Workflow code compares metadata only — never rehashes ArtifactStore
 * bytes (that remains Activity/storage authority → artifact_digest_mismatch).
 */
export interface ReadyForCommitProvenanceInput extends TerminalIdentity {
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  reviewerRenderAttempt: number;
  implementation: ValidatedCompletedImplementationReport;
  review: ValidatedAcceptedReview;
  currentReviewSnapshotRef: ReviewSnapshotRef;
  /** Authorization source workspace for this review iteration, when available. */
  currentWorkspaceRef?: WorkspaceRef;
  orchestrationPolicy: OrchestrationPolicyV1;
  agentPolicyVersion: string;
}

export interface ExternalBlockedProvenanceInput extends TerminalIdentity {
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  reviewerRenderAttempt: number;
  implementation: ValidatedBlockedImplementationReport;
  review: ValidatedBlockedReview;
  currentReviewSnapshotRef: ReviewSnapshotRef;
  currentWorkspaceRef?: WorkspaceRef;
  orchestrationPolicy: OrchestrationPolicyV1;
  agentPolicyVersion: string;
}

/**
 * Build ReadyForCommitResult only when full cross-object provenance matches.
 * Stale implementation/review/snapshot evidence fails closed.
 */
export function buildReadyForCommitResult(
  input: ReadyForCommitProvenanceInput,
): ReadyForCommitResult | FailedResult {
  const failure = checkReadyProvenance(input);
  if (failure !== null) {
    return buildFailedResult(input, failure);
  }
  return {
    outcome: "ready_for_commit",
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    attempts: input.correctionAttempts,
    implementation: input.implementation,
    review: input.review,
    acceptedRevision: input.implementation.validatedTreeRevision,
  };
}

export function buildExternalBlockedResult(
  input: ExternalBlockedProvenanceInput,
): ExternalBlockedResult | FailedResult {
  const failure = checkExternalBlockedProvenance(input);
  if (failure !== null) {
    return buildFailedResult(input, failure);
  }
  return {
    outcome: "blocked",
    kind: "external",
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    attempts: input.correctionAttempts,
    implementation: input.implementation,
    review: input.review,
    externalBlockCodes: input.implementation.declaredExternalBlockCodes,
  };
}

export function buildCorrectionLimitBlockedResult(
  identity: TerminalIdentity,
): CorrectionLimitBlockedResult {
  return {
    outcome: "blocked",
    kind: "correction_limit",
    executionScopeKey: identity.executionScopeKey,
    taskKey: identity.taskKey,
    requestCorrelationId: identity.requestCorrelationId,
    attempts: identity.correctionAttempts,
    workflowBlockCode: "correction_limit_exceeded",
  };
}

export function buildCancelledResult(identity: TerminalIdentity): CancelledResult {
  return {
    outcome: "cancelled",
    executionScopeKey: identity.executionScopeKey,
    taskKey: identity.taskKey,
    requestCorrelationId: identity.requestCorrelationId,
    attempts: identity.correctionAttempts,
  };
}

export function buildFailedResult(
  identity: TerminalIdentity,
  workflowFailureCode: WorkflowFailureCode,
  failureEvidence?: ArtifactBinding,
): FailedResult {
  const result: FailedResult = {
    outcome: "failed",
    executionScopeKey: identity.executionScopeKey,
    taskKey: identity.taskKey,
    requestCorrelationId: identity.requestCorrelationId,
    attempts: identity.correctionAttempts,
    workflowFailureCode,
  };
  if (failureEvidence !== undefined) {
    result.failureEvidence = failureEvidence;
  }
  return result;
}

function checkReadyProvenance(
  input: ReadyForCommitProvenanceInput,
): WorkflowFailureCode | null {
  const impl = input.implementation;
  const review = input.review;

  if (impl.status !== "completed" || review.verdict !== "accepted") {
    return "orchestration_invariant_failed";
  }

  const common = checkCommonProvenance({
    identity: input,
    implementation: impl,
    review,
    currentReviewSnapshotRef: input.currentReviewSnapshotRef,
    ...(input.currentWorkspaceRef !== undefined
      ? { currentWorkspaceRef: input.currentWorkspaceRef }
      : {}),
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    logicalReviewAttempt: input.logicalReviewAttempt,
    reviewerRenderAttempt: input.reviewerRenderAttempt,
    agentPolicyVersion: input.agentPolicyVersion,
    orchestrationPolicyVersion: input.orchestrationPolicy.version,
  });
  if (common !== null) {
    return common;
  }

  if (impl.source.kind !== "validation" || impl.source.validationKind !== "passed") {
    return "orchestration_invariant_failed";
  }

  return null;
}

function checkExternalBlockedProvenance(
  input: ExternalBlockedProvenanceInput,
): WorkflowFailureCode | null {
  const impl = input.implementation;
  const review = input.review;

  if (impl.status !== "blocked" || review.verdict !== "blocked") {
    return "orchestration_invariant_failed";
  }

  const common = checkCommonProvenance({
    identity: input,
    implementation: impl,
    review,
    currentReviewSnapshotRef: input.currentReviewSnapshotRef,
    ...(input.currentWorkspaceRef !== undefined
      ? { currentWorkspaceRef: input.currentWorkspaceRef }
      : {}),
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    logicalReviewAttempt: input.logicalReviewAttempt,
    reviewerRenderAttempt: input.reviewerRenderAttempt,
    agentPolicyVersion: input.agentPolicyVersion,
    orchestrationPolicyVersion: input.orchestrationPolicy.version,
  });
  if (common !== null) {
    return common;
  }

  if (!codesEqual(impl.declaredExternalBlockCodes, review.externalBlockCodes)) {
    return "orchestration_invariant_failed";
  }

  const sourceCodes = sourceExternalCodes(impl);
  if (sourceCodes === null || !codesEqual(sourceCodes, review.externalBlockCodes)) {
    return "orchestration_invariant_failed";
  }

  return null;
}

/**
 * Classifier predicates for Workflow-side terminal construction.
 *
 * This boundary compares trusted metadata only. It never rehashes ArtifactStore
 * bytes, so `artifactDigestMismatch` is never set here. Byte/digest failures
 * remain Activity/storage authority (`ArtifactStore.verify`, authorization
 * payload rehash, snapshot object verify).
 *
 * Precedence when multiple classes are present: digest > revision > invariant.
 */
function checkCommonProvenance(input: {
  identity: TerminalIdentity;
  implementation: ValidatedImplementationReport;
  review: ValidatedReviewResult;
  currentReviewSnapshotRef: ReviewSnapshotRef;
  currentWorkspaceRef?: WorkspaceRef;
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  reviewerRenderAttempt: number;
  agentPolicyVersion: string;
  orchestrationPolicyVersion: string;
}): WorkflowFailureCode | null {
  const { identity, implementation: impl, review } = input;
  const snap = input.currentReviewSnapshotRef;
  const auth = snap.authorization;

  // B. TreeRevision predicates only → review_revision_mismatch
  const revisionMismatch =
    review.reviewedTreeRevision !== impl.validatedTreeRevision ||
    acceptedRevisionFromSource(impl) !== impl.validatedTreeRevision ||
    auth.objectRef.treeRevision !== impl.validatedTreeRevision;

  // C. Cross-object metadata / provenance → orchestration_invariant_failed
  // (including binding equality and evidence-set digest *metadata* — not byte rehash)
  const invariantFailed =
    impl.executionScopeKey !== identity.executionScopeKey ||
    review.executionScopeKey !== identity.executionScopeKey ||
    auth.createdForExecutionScopeKey !== identity.executionScopeKey ||
    impl.taskKey !== identity.taskKey ||
    review.taskKey !== identity.taskKey ||
    auth.createdForTaskKey !== identity.taskKey ||
    impl.requestCorrelationId !== identity.requestCorrelationId ||
    review.requestCorrelationId !== identity.requestCorrelationId ||
    auth.createdForRequestCorrelationId !== identity.requestCorrelationId ||
    impl.logicalImplementationAttempt !== input.logicalImplementationAttempt ||
    review.logicalReviewAttempt !== input.logicalReviewAttempt ||
    auth.createdForLogicalReviewAttempt !== input.logicalReviewAttempt ||
    review.renderAttempt !== input.reviewerRenderAttempt ||
    impl.policyVersion !== input.agentPolicyVersion ||
    review.policyVersion !== input.agentPolicyVersion ||
    !bindingsEqual(review.reviewedImplementationReport, impl.report) ||
    !bindingsEqual(auth.sourceImplementationReport, impl.report) ||
    review.reviewedEvidenceSetDigest !== impl.reviewerEvidenceSet.digest ||
    review.reviewedSnapshotId !== auth.snapshotId ||
    review.reviewedSnapshotContentDigest !== auth.objectRef.contentDigest ||
    review.reviewedSnapshotAuthorizationDigest !== snap.authorizationDigest ||
    review.reviewedSnapshotId.length === 0 ||
    review.reviewedSnapshotAuthorizationDigest.length === 0 ||
    (input.currentWorkspaceRef !== undefined &&
      auth.sourceWorkspaceRef.id !== input.currentWorkspaceRef.id);

  // A. Never inferred from metadata-only comparisons at this Workflow boundary.
  const artifactDigestMismatch = false;

  if (!artifactDigestMismatch && !revisionMismatch && !invariantFailed) {
    return null;
  }

  return classifyTerminalFailure({
    artifactDigestMismatch,
    reviewRevisionMismatch: revisionMismatch && !artifactDigestMismatch,
    orchestrationInvariantFailed:
      invariantFailed && !artifactDigestMismatch && !revisionMismatch,
  });
}

function acceptedRevisionFromSource(
  impl: ValidatedImplementationReport,
): TreeRevision | null {
  if (impl.source.kind === "validation") {
    return impl.source.treeRevision;
  }
  return impl.source.workspaceMeasurement.treeRevision;
}

function sourceExternalCodes(
  impl: ValidatedBlockedImplementationReport,
): NonEmptyExternalBlockCodes | null {
  if (impl.source.kind === "validation") {
    if (impl.source.validationKind !== "blocked_external") {
      return null;
    }
    return impl.source.externalBlockCodes;
  }
  return impl.source.externalBlockCodes;
}

function bindingsEqual(a: ArtifactBinding, b: ArtifactBinding): boolean {
  return a.ref === b.ref && a.digest === b.digest;
}

function codesEqual(
  a: readonly string[],
  b: readonly string[],
): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) {
      return false;
    }
  }
  return true;
}

/** Attach TA030 resourceUsage without changing terminal discriminant/shape. */
export function withRunTaskResourceUsage<T extends RunTaskResult>(
  result: T,
  resourceUsage: RunTaskResourceUsageV1,
): T {
  return { ...result, resourceUsage };
}
