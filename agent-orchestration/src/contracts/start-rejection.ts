import type { StartRejectionCode } from "./enums.js";

/**
 * Explicit typed Client/start rejection carrying StartRejectionCode.
 * Callers must branch on `code`, not on Error.message fragments.
 */
export class StartRejectionError extends Error {
  override readonly name = "StartRejectionError";
  readonly code: StartRejectionCode;

  constructor(code: StartRejectionCode, detail?: string) {
    super(detail === undefined ? code : `${code}: ${detail}`);
    this.code = code;
  }
}

export function isStartRejectionError(
  error: unknown,
): error is StartRejectionError {
  return error instanceof StartRejectionError;
}
