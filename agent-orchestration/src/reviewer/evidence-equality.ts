import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ReviewerEvidenceSet } from "../contracts/validation.js";

/**
 * Exact structural equality for trusted ReviewerEvidenceSet values.
 * Covers schemaVersion, ordered items (ref+digest), and EvidenceSetDigest.
 */
export function reviewerEvidenceSetsEqual(
  left: ReviewerEvidenceSet,
  right: ReviewerEvidenceSet,
): boolean {
  if (left.digest !== right.digest) {
    return false;
  }
  if (left.payload.schemaVersion !== right.payload.schemaVersion) {
    return false;
  }
  if (left.payload.items.length !== right.payload.items.length) {
    return false;
  }
  for (let i = 0; i < left.payload.items.length; i += 1) {
    if (!artifactBindingsEqual(left.payload.items[i]!, right.payload.items[i]!)) {
      return false;
    }
  }
  return true;
}

function artifactBindingsEqual(
  left: ArtifactBinding,
  right: ArtifactBinding,
): boolean {
  return left.ref === right.ref && left.digest === right.digest;
}
