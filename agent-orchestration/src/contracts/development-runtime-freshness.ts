/**
 * Typed development runtime freshness / identity rejection codes (TA026).
 *
 * Callers must branch on `code`, not on Error.message fragments.
 */

/**
 * Stable machine-readable codes for live development runtime freshness proofs.
 */
export type DevelopmentRuntimeFreshnessCode =
  | "development_runtime_not_running"
  | "development_runtime_stale"
  | "development_runtime_incomplete"
  | "development_runtime_configuration_mismatch"
  | "development_runtime_unreadable"
  | "development_runtime_identity_unverifiable";

/**
 * Fail-closed rejection from the live runtime freshness gate.
 * Does not start, signal, cancel, or resume any Workflow.
 */
export class DevelopmentRuntimeFreshnessError extends Error {
  override readonly name = "DevelopmentRuntimeFreshnessError";
  readonly code: DevelopmentRuntimeFreshnessCode;

  constructor(code: DevelopmentRuntimeFreshnessCode, detail?: string) {
    super(detail === undefined ? code : `${code}: ${detail}`);
    this.code = code;
  }
}

export function isDevelopmentRuntimeFreshnessError(
  error: unknown,
): error is DevelopmentRuntimeFreshnessError {
  return error instanceof DevelopmentRuntimeFreshnessError;
}
