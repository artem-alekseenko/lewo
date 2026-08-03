import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ReviewerEvidenceSetPayloadV1 } from "../contracts/validation.js";

/**
 * Deterministic canonical serialization of ReviewerEvidenceSetPayloadV1 only.
 *
 * Contract:
 * - fixed field set / key order (schemaVersion, items)
 * - ArtifactBinding keys ordered as ref then digest
 * - array order is identity (caller-supplied order preserved)
 * - UTF-8 JSON text (JSON.stringify)
 * - absent/undefined fields are omitted (not present on this payload)
 * - digest field of ReviewerEvidenceSet MUST NOT appear here
 */
export function canonicalizeReviewerEvidenceSetPayloadV1(
  payload: ReviewerEvidenceSetPayloadV1,
): string {
  if (payload.schemaVersion !== "reviewer-evidence-set/1") {
    throw new Error(
      `unsupported ReviewerEvidenceSetPayloadV1.schemaVersion: ${String(payload.schemaVersion)}`,
    );
  }
  const items = payload.items.map((item) => canonicalizeArtifactBinding(item));
  // Explicit key insertion order is the canonical order contract.
  return JSON.stringify({
    schemaVersion: "reviewer-evidence-set/1",
    items,
  });
}

function canonicalizeArtifactBinding(
  binding: ArtifactBinding,
): { ref: string; digest: string } {
  return {
    ref: binding.ref,
    digest: binding.digest,
  };
}
