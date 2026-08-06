import type { CommitFailureCode } from "../contracts/commit.js";
import type { ReadyForCommitResult } from "../contracts/results.js";
import { artifactBindingsEqual } from "../validate/artifact-binding.js";

export type ReadyForCommitReverifyFailure = Extract<
  CommitFailureCode,
  | "commit_authorization_invalid"
  | "orchestration_invariant_failed"
  | "review_revision_mismatch"
>;

/**
 * Structural ReadyForCommit provenance re-verification at the commit boundary.
 * TreeRevision mismatches → review_revision_mismatch.
 * Other provenance mismatches → commit_authorization_invalid / invariant.
 */
export function reverifyReadyForCommitProvenance(
  ready: ReadyForCommitResult,
): ReadyForCommitReverifyFailure | null {
  const impl = ready.implementation;
  const review = ready.review;

  if (impl.status !== "completed" || review.verdict !== "accepted") {
    return "commit_authorization_invalid";
  }

  if (
    ready.acceptedRevision !== impl.validatedTreeRevision ||
    ready.acceptedRevision !== review.reviewedTreeRevision ||
    impl.validatedTreeRevision !== review.reviewedTreeRevision
  ) {
    return "review_revision_mismatch";
  }

  if (
    impl.source.kind !== "validation" ||
    impl.source.validationKind !== "passed"
  ) {
    return "commit_authorization_invalid";
  }

  if (impl.source.treeRevision !== ready.acceptedRevision) {
    return "review_revision_mismatch";
  }

  if (
    impl.executionScopeKey !== review.executionScopeKey ||
    impl.executionScopeKey !== ready.executionScopeKey ||
    review.executionScopeKey !== ready.executionScopeKey
  ) {
    return "orchestration_invariant_failed";
  }

  if (
    impl.taskKey !== review.taskKey ||
    impl.taskKey !== ready.taskKey ||
    review.taskKey !== ready.taskKey
  ) {
    return "orchestration_invariant_failed";
  }

  if (
    impl.requestCorrelationId !== review.requestCorrelationId ||
    impl.requestCorrelationId !== ready.requestCorrelationId ||
    review.requestCorrelationId !== ready.requestCorrelationId
  ) {
    return "orchestration_invariant_failed";
  }

  if (!artifactBindingsEqual(review.reviewedImplementationReport, impl.report)) {
    return "commit_authorization_invalid";
  }

  if (review.reviewedEvidenceSetDigest !== impl.reviewerEvidenceSet.digest) {
    return "commit_authorization_invalid";
  }

  return null;
}
