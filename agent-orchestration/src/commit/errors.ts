import type { CommitFailureCode } from "../contracts/commit.js";

/**
 * Typed fail-closed boundary for commit Activity / Git plumbing.
 * Messages must stay bounded and MUST NOT include absolute repository paths,
 * artifact bytes, or Temporal task tokens.
 */
export class CommitBoundaryError extends Error {
  override readonly name = "CommitBoundaryError";
  readonly code: CommitFailureCode;

  constructor(code: CommitFailureCode, message: string) {
    super(message);
    this.code = code;
  }
}

export function failCommit(code: CommitFailureCode, message: string): never {
  throw new CommitBoundaryError(code, message);
}

export function isCommitBoundaryError(
  error: unknown,
): error is CommitBoundaryError {
  return error instanceof CommitBoundaryError;
}
