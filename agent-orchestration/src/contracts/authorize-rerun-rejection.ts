/**
 * Bounded typed rejection for authorizeRerun operator failures that are
 * expected (not orchestration invariant failures).
 *
 * Callers must branch on `code`, not Error.message fragments or Temporal
 * exception classes.
 */
export type AuthorizeRerunRejectionCode = "execution_open";

export class AuthorizeRerunRejectionError extends Error {
  override readonly name = "AuthorizeRerunRejectionError";
  readonly code: AuthorizeRerunRejectionCode;

  constructor(code: AuthorizeRerunRejectionCode, detail?: string) {
    super(detail === undefined ? code : `${code}: ${detail}`);
    this.code = code;
  }
}

export function isAuthorizeRerunRejectionError(
  error: unknown,
): error is AuthorizeRerunRejectionError {
  return error instanceof AuthorizeRerunRejectionError;
}
