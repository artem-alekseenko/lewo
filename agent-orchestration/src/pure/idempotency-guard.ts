import type { ActivityInputDigest } from "../contracts/digests.js";
import type { LocalIdempotencyRecord } from "../contracts/idempotency.js";

export type IdempotencyGuardResult<Output> =
  | { kind: "reuse"; output: Output }
  | { kind: "orchestration_invariant_failed"; reason: string };

/**
 * Pure local-idempotency guard (TA004 contract rule):
 * - same key + same canonicalInputDigest → reuse cached output
 * - same key + different canonicalInputDigest → orchestration_invariant_failed
 *
 * Never classified as artifact_digest_mismatch.
 */
export function evaluateLocalIdempotencyCacheHit<Output>(input: {
  record: LocalIdempotencyRecord<Output>;
  currentCanonicalInputDigest: ActivityInputDigest;
}): IdempotencyGuardResult<Output> {
  const { record, currentCanonicalInputDigest } = input;
  if (record.keyVersion !== "1") {
    return {
      kind: "orchestration_invariant_failed",
      reason: "unsupported LocalIdempotencyRecord.keyVersion",
    };
  }
  if (record.canonicalInputDigest === currentCanonicalInputDigest) {
    return { kind: "reuse", output: record.output };
  }
  return {
    kind: "orchestration_invariant_failed",
    reason:
      "same local idempotency key with different ActivityInputDigest (semantic input identity)",
  };
}
