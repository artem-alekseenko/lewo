/**
 * Build a bounded reviewer protocol diagnostic from candidate bytes (TA023).
 * Never embeds raw review JSON, messages, or AJV free-form text.
 *
 * Combines raw schema inspection with the exact trusted-context rejection
 * classification from the validation branch (never inferred from messages).
 */

import type {
  ReviewProtocolDecoderCategory,
  ReviewProtocolFailureClass,
  ReviewerRenderProtocolDiagnostic,
} from "../contracts/reviewer-protocol.js";
import { inspectReviewResultProtocol } from "../validate/report-schema.js";

const CATEGORY_ORDER: readonly ReviewProtocolDecoderCategory[] = [
  "schema_envelope",
  "task_identity",
  "policy_version",
  "findings",
  "scope_violations",
  "commands_reviewed",
  "residual_risks",
  "external_blockers",
  "verdict_invariant",
  "unknown",
];

function mergeCategories(
  ...groups: readonly (readonly ReviewProtocolDecoderCategory[])[]
): ReviewProtocolDecoderCategory[] {
  const set = new Set<ReviewProtocolDecoderCategory>();
  for (const group of groups) {
    for (const cat of group) {
      set.add(cat);
    }
  }
  return CATEGORY_ORDER.filter((c) => set.has(c));
}

export function buildReviewerRenderProtocolDiagnostic(input: {
  logicalReviewAttempt: number;
  renderAttempt: number;
  /** Same candidate bytes that validateReviewResult evaluated. */
  reviewBytes: Uint8Array;
  /**
   * Exact branch classification from ReportValidationRejection.reviewProtocol.
   * Required on the production Activity path; optional for raw forensic helpers.
   */
  rejectionClassification?: {
    failureClass: ReviewProtocolFailureClass;
    categories: readonly ReviewProtocolDecoderCategory[];
  };
}): ReviewerRenderProtocolDiagnostic {
  const inspection = inspectReviewResultProtocol(input.reviewBytes);
  const rejection = input.rejectionClassification;

  const failureClass: ReviewProtocolFailureClass =
    rejection?.failureClass === "malformed_json" ||
    inspection.protocolFailureClass === "malformed_json" ||
    inspection.jsonParse === "fail"
      ? "malformed_json"
      : (rejection?.failureClass ??
        inspection.protocolFailureClass ??
        "schema_invalid");

  if (failureClass === "malformed_json") {
    return {
      schemaVersion: "reviewer-render-protocol-diagnostic/1",
      logicalReviewAttempt: input.logicalReviewAttempt,
      renderAttempt: input.renderAttempt,
      protocolFailureClass: "malformed_json",
      reviewByteLength: inspection.byteLength,
      reviewSha256Hex: inspection.sha256Hex,
      decoderCategories: [],
    };
  }

  const decoderCategories = mergeCategories(
    inspection.categories,
    rejection?.categories ?? [],
  );

  return {
    schemaVersion: "reviewer-render-protocol-diagnostic/1",
    logicalReviewAttempt: input.logicalReviewAttempt,
    renderAttempt: input.renderAttempt,
    protocolFailureClass: failureClass,
    reviewByteLength: inspection.byteLength,
    reviewSha256Hex: inspection.sha256Hex,
    // Known contextual / schema failures must not collapse to empty categories.
    decoderCategories:
      decoderCategories.length > 0 ? decoderCategories : ["unknown"],
  };
}
