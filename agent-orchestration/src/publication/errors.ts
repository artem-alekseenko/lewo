import type { PublicationFailureCode } from "../contracts/publication.js";

/**
 * Typed fail-closed boundary for publication Activity / Git / GitHub plumbing.
 * Messages must stay bounded and MUST NOT include absolute paths, secret
 * bytes, raw Git stderr, or raw provider response bodies.
 */
export class PublicationBoundaryError extends Error {
  override readonly name = "PublicationBoundaryError";
  readonly code: PublicationFailureCode;

  constructor(code: PublicationFailureCode, message: string) {
    super(message);
    this.code = code;
  }
}

export function failPublication(
  code: PublicationFailureCode,
  message: string,
): never {
  throw new PublicationBoundaryError(code, message);
}

export function isPublicationBoundaryError(
  error: unknown,
): error is PublicationBoundaryError {
  return error instanceof PublicationBoundaryError;
}
