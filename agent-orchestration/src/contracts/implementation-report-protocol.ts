/**
 * Bounded implementation-report protocol diagnostics (TA024).
 *
 * Closed enums only — never raw report JSON, AJV instance data, secrets,
 * stdout/stderr, prompts, summaries, paths, command strings, or rejection
 * message text.
 *
 * Unlike TA023 reviewer diagnostics, these are Activity-result metadata only:
 * report bytes already live durably under artifacts.validation — no second
 * raw-payload capability is required.
 */

export const IMPLEMENTATION_REPORT_PROTOCOL_FAILURE_CLASSES = [
  "malformed_json",
  "schema_invalid",
] as const;

export type ImplementationReportProtocolFailureClass =
  (typeof IMPLEMENTATION_REPORT_PROTOCOL_FAILURE_CLASSES)[number];

/**
 * Closed decoder categories for schema_invalid (and forensic inspection).
 * `schema_envelope` covers top-level / envelope failures excluding the more
 * precise `task_identity` category.
 */
export const IMPLEMENTATION_REPORT_PROTOCOL_DECODER_CATEGORIES = [
  "schema_envelope",
  "task_identity",
  "summary",
  "initial_git_state",
  "changed_files",
  "requirement_mapping",
  "commands",
  "generated_artifacts",
  "deviations",
  "blockers",
  "git",
  "status_invariant",
  "unknown",
] as const;

export type ImplementationReportProtocolDecoderCategory =
  (typeof IMPLEMENTATION_REPORT_PROTOCOL_DECODER_CATEGORIES)[number];

/**
 * Activity-visible diagnostic for implementation_report_invalid.
 * Multiple decoderCategories are allowed when AJV allErrors + cross-field
 * expose independent failures.
 */
export interface ImplementationReportProtocolDiagnostic {
  schemaVersion: "implementation-report-protocol-diagnostic/1";
  protocolFailureClass: ImplementationReportProtocolFailureClass;
  /** Byte length of the evaluated implementation-report candidate. */
  reportByteLength: number;
  /** SHA-256 hex (no sha256: prefix) of the evaluated report candidate. */
  reportSha256Hex: string;
  /**
   * Present for schema_invalid (may be empty only if classification yields
   * nothing beyond unknown); empty for malformed_json.
   */
  decoderCategories: ImplementationReportProtocolDecoderCategory[];
}

/**
 * Local forensic inspection of a candidate implementation-report byte payload.
 * `firstRejectionMessage` is for operator/forensic use only — MUST NOT flow
 * into Temporal Activity results.
 */
export interface ImplementationReportProtocolInspection {
  byteLength: number;
  sha256Hex: string;
  jsonParse: "ok" | "fail";
  productionValid: boolean;
  protocolFailureClass: ImplementationReportProtocolFailureClass | null;
  categories: ImplementationReportProtocolDecoderCategory[];
  /** Forensic only — never return on Activity results. */
  firstRejectionMessage: string | null;
}
