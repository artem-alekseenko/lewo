/**
 * Bounded reviewer result-protocol diagnostics (TA023).
 *
 * Closed enums only — never raw review JSON, AJV instance data, secrets,
 * stdout/stderr, prompts, summaries, findings, or rejection message text.
 */

export const REVIEW_PROTOCOL_FAILURE_CLASSES = [
  "malformed_json",
  "schema_invalid",
] as const;

export type ReviewProtocolFailureClass =
  (typeof REVIEW_PROTOCOL_FAILURE_CLASSES)[number];

/**
 * Closed decoder categories for schema_invalid (and forensic inspection).
 * `schema_envelope` covers top-level / envelope failures excluding the more
 * precise `task_identity` and `policy_version` categories.
 */
export const REVIEW_PROTOCOL_DECODER_CATEGORIES = [
  "schema_envelope",
  "findings",
  "scope_violations",
  "commands_reviewed",
  "residual_risks",
  "external_blockers",
  "verdict_invariant",
  "task_identity",
  "policy_version",
  "unknown",
] as const;

export type ReviewProtocolDecoderCategory =
  (typeof REVIEW_PROTOCOL_DECODER_CATEGORIES)[number];

/**
 * Durable / Activity-visible diagnostic for review_result_invalid renders.
 * Multiple decoderCategories are allowed when AJV allErrors + cross-field
 * expose independent failures.
 */
export interface ReviewerRenderProtocolDiagnostic {
  schemaVersion: "reviewer-render-protocol-diagnostic/1";
  logicalReviewAttempt: number;
  renderAttempt: number;
  protocolFailureClass: ReviewProtocolFailureClass;
  /** Byte length of the evaluated review candidate. */
  reviewByteLength: number | null;
  /** SHA-256 hex (no sha256: prefix) of the evaluated review candidate. */
  reviewSha256Hex: string | null;
  /**
   * Present for schema_invalid (may be empty only if classification yields
   * nothing beyond unknown); empty for malformed_json.
   */
  decoderCategories: ReviewProtocolDecoderCategory[];
}

/**
 * Local forensic inspection of a candidate review-result byte payload.
 * `firstRejectionMessage` is for operator/forensic use only — MUST NOT flow
 * into durable diagnostics or Temporal Activity results.
 */
export interface ReviewResultProtocolInspection {
  byteLength: number;
  sha256Hex: string;
  jsonParse: "ok" | "fail";
  productionValid: boolean;
  protocolFailureClass: ReviewProtocolFailureClass | null;
  categories: ReviewProtocolDecoderCategory[];
  /** Forensic only — never persist or return on Activity results. */
  firstRejectionMessage: string | null;
}
