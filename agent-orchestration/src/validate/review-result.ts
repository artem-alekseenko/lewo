import type {
  ReviewSnapshotRef,
  ValidateReviewResultInput,
  ValidatedAcceptedReview,
  ValidatedBlockedReview,
  ValidatedChangesRequiredReview,
  ValidatedReviewResult,
} from "../contracts/review.js";
import {
  classifyTerminalFailure,
  type TerminalFailureSignals,
} from "../pure/failure-classifier.js";
import type { ArtifactByteReader } from "./artifact-byte-reader.js";
import {
  artifactBindingsEqual,
  verifyArtifactBinding,
} from "./artifact-binding.js";
import {
  ReportValidationRejection,
  rejectReviewResultProtocol,
  rejectValidation,
} from "./errors.js";
import {
  validateImplementationReportBytes,
  validateReviewResultBytes,
} from "./report-schema.js";

/**
 * Production validateReviewResult (TA006 + TA010 identity/block-code boundary).
 *
 * Raw review `.agent task_id` is compared to trusted `expectedReportTaskId`.
 * Orchestration `expectedTaskKey` remains the validated review `taskKey`.
 *
 * Blocked review workflow codes are copied only from trusted
 * `expectedExternalBlockCodes` — never from `.agent external_blockers[].category`.
 */
export async function validateReviewResult(
  input: ValidateReviewResultInput,
  reader: ArtifactByteReader,
): Promise<ValidatedReviewResult> {
  const { candidate } = input;
  const signals: TerminalFailureSignals = {
    artifactDigestMismatch: false,
    reviewRevisionMismatch: false,
    orchestrationInvariantFailed: false,
  };

  // --- Exact implementation binding (ref + digest) ---
  const implementationBindingsEqual = artifactBindingsEqual(
    candidate.sourceImplementationReport,
    input.expectedImplementationReport,
  );
  if (!implementationBindingsEqual) {
    signals.orchestrationInvariantFailed = true;
  }

  // --- Evidence digest metadata (not byte rehash of evidence set here) ---
  if (candidate.reviewedEvidenceSetDigest !== input.expectedEvidenceSetDigest) {
    signals.orchestrationInvariantFailed = true;
  }

  // --- Scope / context ---
  if (candidate.sourceExecutionScopeKey !== input.expectedExecutionScopeKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.sourceTaskKey !== input.expectedTaskKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.sourceRequestCorrelationId !== input.expectedRequestCorrelationId
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.logicalReviewAttempt !== input.expectedLogicalReviewAttempt) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.renderAttempt !== input.expectedRenderAttempt) {
    signals.orchestrationInvariantFailed = true;
  }

  // Snapshot identity fields (TreeRevision excluded — classified separately).
  if (
    !reviewSnapshotRefsIdentityEqual(
      candidate.reviewSnapshotRef,
      input.expectedReviewSnapshotRef,
    )
  ) {
    signals.orchestrationInvariantFailed = true;
  }

  // Explicit snapshot provenance against trusted expected context.
  if (
    candidate.snapshotContentDigest !==
    input.expectedReviewSnapshotRef.authorization.objectRef.contentDigest
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.snapshotAuthorizationDigest !==
    input.expectedReviewSnapshotRef.authorizationDigest
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    !artifactBindingsEqual(
      candidate.reviewSnapshotRef.authorization.sourceImplementationReport,
      input.expectedImplementationReport,
    )
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.reviewSnapshotRef.authorization.createdForExecutionScopeKey !==
    input.expectedExecutionScopeKey
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.reviewSnapshotRef.authorization.createdForTaskKey !==
    input.expectedTaskKey
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.reviewSnapshotRef.authorization.createdForRequestCorrelationId !==
    input.expectedRequestCorrelationId
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.reviewSnapshotRef.authorization.createdForLogicalReviewAttempt !==
    input.expectedLogicalReviewAttempt
  ) {
    signals.orchestrationInvariantFailed = true;
  }

  // TreeRevision predicates only → review_revision_mismatch
  if (candidate.expectedTreeRevision !== input.expectedTreeRevision) {
    signals.reviewRevisionMismatch = true;
  }
  if (candidate.observedSnapshotTreeRevision !== input.expectedTreeRevision) {
    signals.reviewRevisionMismatch = true;
  }
  if (
    candidate.reviewSnapshotRef.authorization.objectRef.treeRevision !==
    input.expectedTreeRevision
  ) {
    signals.reviewRevisionMismatch = true;
  }
  if (
    input.expectedReviewSnapshotRef.authorization.objectRef.treeRevision !==
    input.expectedTreeRevision
  ) {
    signals.reviewRevisionMismatch = true;
  }

  // --- Review ArtifactBinding TOCTOU byte verification ---
  let reviewBytes: Uint8Array | undefined;
  try {
    reviewBytes = await verifyArtifactBinding(
      candidate.review,
      reader,
      "candidate.review",
    );
  } catch (err) {
    if (
      err instanceof ReportValidationRejection &&
      err.code === "artifact_digest_mismatch"
    ) {
      signals.artifactDigestMismatch = true;
    } else {
      throw err;
    }
  }

  // --- Expected implementation ArtifactBinding TOCTOU (FR-ORCH-058 support) ---
  // Only after exact candidate/expected binding equality: otherwise a wrong
  // expected digest on the same ref would be misclassified as digest mismatch
  // (AC-ORCH-132/133 require orchestration_invariant_failed).
  let implementationBytes: Uint8Array | undefined;
  if (implementationBindingsEqual) {
    try {
      implementationBytes = await verifyArtifactBinding(
        input.expectedImplementationReport,
        reader,
        "expectedImplementationReport",
      );
    } catch (err) {
      if (
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch"
      ) {
        signals.artifactDigestMismatch = true;
      } else {
        throw err;
      }
    }
  }

  if (
    signals.artifactDigestMismatch ||
    signals.reviewRevisionMismatch ||
    signals.orchestrationInvariantFailed
  ) {
    rejectValidation(
      classifyTerminalFailure(signals),
      "review candidate rejected by trusted validation predicates",
    );
  }

  if (reviewBytes === undefined) {
    rejectValidation(
      "orchestration_invariant_failed",
      "review artifact bytes unavailable after binding verification",
    );
  }
  if (implementationBytes === undefined) {
    rejectValidation(
      "orchestration_invariant_failed",
      "implementation artifact bytes unavailable after binding verification",
    );
  }

  const parsed = validateReviewResultBytes(reviewBytes);
  const implParsed = validateImplementationReportBytes(implementationBytes);

  if (parsed.taskId !== input.expectedReportTaskId) {
    rejectValidation(
      "orchestration_invariant_failed",
      "raw review task_id does not match expectedReportTaskId",
    );
  }
  if (parsed.policyVersion !== input.expectedPolicyVersion) {
    rejectReviewResultProtocol({
      reviewBytes,
      failureClass: "schema_invalid",
      categories: ["policy_version"],
      message: "review policyVersion does not match expectedPolicyVersion",
    });
  }

  // FR-ORCH-058 / AC-ORCH-058: blocked implementation + accepted review.
  if (implParsed.status === "blocked" && parsed.verdict === "accepted") {
    rejectReviewResultProtocol({
      reviewBytes,
      failureClass: "schema_invalid",
      categories: ["verdict_invariant"],
      message: "blocked implementation cannot be paired with accepted review",
    });
  }

  // Completed implementation cannot produce a trusted blocked review.
  if (implParsed.status === "completed" && parsed.verdict === "blocked") {
    rejectReviewResultProtocol({
      reviewBytes,
      failureClass: "schema_invalid",
      categories: ["verdict_invariant"],
      message: "completed implementation cannot produce a trusted blocked review",
    });
  }

  const expectedSnap = input.expectedReviewSnapshotRef;
  const provenance = {
    // Exact candidate.review binding — validator MUST NOT mint another.
    review: candidate.review,
    executionScopeKey: input.expectedExecutionScopeKey,
    reviewedEvidenceSetDigest: candidate.reviewedEvidenceSetDigest,
    reviewedImplementationReport: candidate.sourceImplementationReport,
    reviewedTreeRevision: input.expectedTreeRevision,
    // Trusted snapshot fields from expectedReviewSnapshotRef, not candidate.
    reviewedSnapshotId: expectedSnap.authorization.snapshotId,
    reviewedSnapshotContentDigest:
      expectedSnap.authorization.objectRef.contentDigest,
    reviewedSnapshotAuthorizationDigest: expectedSnap.authorizationDigest,
    taskKey: input.expectedTaskKey,
    requestCorrelationId: input.expectedRequestCorrelationId,
    logicalReviewAttempt: input.expectedLogicalReviewAttempt,
    renderAttempt: input.expectedRenderAttempt,
    policyVersion: parsed.policyVersion,
    schemaVersion: parsed.schemaVersion,
    blockingFindingCount: parsed.blockingFindingCount,
  };

  if (parsed.verdict === "accepted") {
    if (input.expectedExternalBlockCodes !== undefined) {
      rejectValidation(
        "orchestration_invariant_failed",
        "accepted review must not carry expectedExternalBlockCodes",
      );
    }
    const accepted: ValidatedAcceptedReview = {
      verdict: "accepted",
      ...provenance,
    };
    return accepted;
  }

  if (parsed.verdict === "changes_required") {
    if (input.expectedExternalBlockCodes !== undefined) {
      rejectValidation(
        "orchestration_invariant_failed",
        "changes_required review must not carry expectedExternalBlockCodes",
      );
    }
    const changes: ValidatedChangesRequiredReview = {
      verdict: "changes_required",
      ...provenance,
    };
    return changes;
  }

  // Blocked: workflow codes come only from trusted orchestration input.
  if (input.expectedExternalBlockCodes === undefined) {
    rejectReviewResultProtocol({
      reviewBytes,
      failureClass: "schema_invalid",
      categories: ["verdict_invariant"],
      message: "blocked review requires trusted expectedExternalBlockCodes",
    });
  }
  if (implParsed.status !== "blocked") {
    rejectReviewResultProtocol({
      reviewBytes,
      failureClass: "schema_invalid",
      categories: ["verdict_invariant"],
      message: "blocked review requires a blocked implementation",
    });
  }

  const blocked: ValidatedBlockedReview = {
    verdict: "blocked",
    ...provenance,
    externalBlockCodes: input.expectedExternalBlockCodes,
  };
  return blocked;
}

/**
 * Identity equality for ReviewSnapshotRef excluding TreeRevision.
 * TreeRevision mismatches are classified exclusively as review_revision_mismatch.
 */
function reviewSnapshotRefsIdentityEqual(
  left: ReviewSnapshotRef,
  right: ReviewSnapshotRef,
): boolean {
  const la = left.authorization;
  const ra = right.authorization;
  if (left.authorizationDigest !== right.authorizationDigest) {
    return false;
  }
  if (la.schemaVersion !== ra.schemaVersion) {
    return false;
  }
  if (la.snapshotId !== ra.snapshotId) {
    return false;
  }
  if (la.objectRef.objectId !== ra.objectRef.objectId) {
    return false;
  }
  // treeRevision intentionally omitted — TreeRevision predicate only.
  if (la.objectRef.contentDigest !== ra.objectRef.contentDigest) {
    return false;
  }
  if (la.sourceWorkspaceRef.id !== ra.sourceWorkspaceRef.id) {
    return false;
  }
  if (
    !artifactBindingsEqual(
      la.sourceImplementationReport,
      ra.sourceImplementationReport,
    )
  ) {
    return false;
  }
  if (la.createdForExecutionScopeKey !== ra.createdForExecutionScopeKey) {
    return false;
  }
  if (la.createdForTaskKey !== ra.createdForTaskKey) {
    return false;
  }
  if (
    la.createdForRequestCorrelationId !== ra.createdForRequestCorrelationId
  ) {
    return false;
  }
  if (
    la.createdForLogicalReviewAttempt !== ra.createdForLogicalReviewAttempt
  ) {
    return false;
  }
  return true;
}
