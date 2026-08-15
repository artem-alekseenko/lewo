/**
 * Bounded executor render-protocol diagnostics (TA022).
 *
 * Closed enums only — never raw outcome JSON, DecodeError messages, secrets,
 * stdout/stderr, prompts, or repository contents.
 */

export const EXECUTOR_PROTOCOL_FAILURE_CLASSES = [
  "outcome_missing",
  "malformed_json",
  "schema_invalid",
] as const;

export type ExecutorProtocolFailureClass =
  (typeof EXECUTOR_PROTOCOL_FAILURE_CLASSES)[number];

export const EXECUTOR_PROTOCOL_DECODER_CATEGORIES = [
  "outcome_envelope",
  "report_content",
  "initial_git_observation",
  "requirement_mapping",
  "commands_attempted",
  "generated_artifacts",
  "deviations",
  "unknown",
] as const;

export type ExecutorProtocolDecoderCategory =
  (typeof EXECUTOR_PROTOCOL_DECODER_CATEGORIES)[number];

/**
 * Durable / Activity-visible diagnostic for soft render_invalid outcomes.
 */
export interface ExecutorRenderProtocolDiagnostic {
  schemaVersion: "executor-render-protocol-diagnostic/1";
  logicalImplementationAttempt: number;
  renderAttempt: number;
  protocolFailureClass: ExecutorProtocolFailureClass;
  /** Byte length of outcome file when safely read; null when missing. */
  outcomeByteLength: number | null;
  /** SHA-256 hex (no sha256: prefix) of outcome bytes when safely read. */
  outcomeSha256Hex: string | null;
  /** Present only for schema_invalid; closed category, never free-form text. */
  decoderCategory: ExecutorProtocolDecoderCategory | null;
}
