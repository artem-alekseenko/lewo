import type { WorkflowFailureCode } from "../contracts/enums.js";

/**
 * Exact terminal failure classification predicates.
 * Multi-failure precedence: digest > revision > invariant.
 */
export interface TerminalFailureSignals {
  /** Digest-bound byte re-verification failures. */
  artifactDigestMismatch: boolean;
  /** TreeRevision predicate failures only. */
  reviewRevisionMismatch: boolean;
  /** Remaining orchestration / cross-object mismatches. */
  orchestrationInvariantFailed: boolean;
}

export type ClassifiedTerminalFailureCode = Extract<
  WorkflowFailureCode,
  | "artifact_digest_mismatch"
  | "review_revision_mismatch"
  | "orchestration_invariant_failed"
>;

/**
 * Classify exactly one terminal failure code from present signal classes.
 * Requires at least one signal; throws if none are set.
 */
export function classifyTerminalFailure(
  signals: TerminalFailureSignals,
): ClassifiedTerminalFailureCode {
  if (signals.artifactDigestMismatch) {
    return "artifact_digest_mismatch";
  }
  if (signals.reviewRevisionMismatch) {
    return "review_revision_mismatch";
  }
  if (signals.orchestrationInvariantFailed) {
    return "orchestration_invariant_failed";
  }
  throw new Error(
    "classifyTerminalFailure: at least one failure signal is required",
  );
}
