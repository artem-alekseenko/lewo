import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import type {
  ReviewerEvidenceSet,
  ReviewerEvidenceSetPayloadV1,
} from "../contracts/validation.js";
import { canonicalizeReviewerEvidenceSetPayloadV1 } from "./canonicalize.js";
import { rejectValidation } from "./errors.js";
import { sha256EvidenceSetDigest } from "./hash.js";

function bindingKey(binding: ArtifactBinding): string {
  return `${binding.ref}\0${binding.digest}`;
}

/**
 * Trusted producer of ReviewerEvidenceSet from validated source bindings.
 * Item order is identity. Exact duplicate ArtifactBindings are forbidden.
 */
export function composeReviewerEvidenceSet(input: {
  report: ArtifactBinding;
  source: ImplementationSourceProvenance;
}): ReviewerEvidenceSet {
  const items = collectEvidenceBindings(input.report, input.source);
  assertNoDuplicateBindings(items);
  const payload: ReviewerEvidenceSetPayloadV1 = {
    schemaVersion: "reviewer-evidence-set/1",
    items: items as unknown as ReviewerEvidenceSetPayloadV1["items"],
  };
  return digestReviewerEvidenceSetPayload(payload);
}

export function digestReviewerEvidenceSetPayload(
  payload: ReviewerEvidenceSetPayloadV1,
): ReviewerEvidenceSet {
  assertNoDuplicateBindings([...payload.items]);
  const canonical = canonicalizeReviewerEvidenceSetPayloadV1(payload);
  const digest = sha256EvidenceSetDigest(
    new TextEncoder().encode(canonical),
  );
  return { payload, digest };
}

function collectEvidenceBindings(
  report: ArtifactBinding,
  source: ImplementationSourceProvenance,
): ArtifactBinding[] {
  if (source.kind === "executor_blocked") {
    // Order is identity for executor_blocked.
    return [
      report,
      source.blockerEvidence,
      source.workspaceMeasurement.measurement,
    ];
  }
  if (source.validationKind === "passed") {
    // validation/passed: report + validation result (+ no bare output_ref).
    return [report, source.validationResult];
  }
  // validation/blocked_external: report + validation result.
  // Additional blocker evidence only when present as trusted ArtifactBinding
  // (this source branch has no separate blockerEvidence binding).
  return [report, source.validationResult];
}

function assertNoDuplicateBindings(items: readonly ArtifactBinding[]): void {
  if (items.length === 0) {
    rejectValidation(
      "orchestration_invariant_failed",
      "ReviewerEvidenceSet items must be non-empty",
    );
  }
  const seen = new Set<string>();
  for (const item of items) {
    const key = bindingKey(item);
    if (seen.has(key)) {
      rejectValidation(
        "orchestration_invariant_failed",
        "ReviewerEvidenceSet forbids exact duplicate ArtifactBinding items",
      );
    }
    seen.add(key);
  }
}
