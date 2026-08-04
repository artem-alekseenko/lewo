import type { WorkflowFailureCode } from "../contracts/enums.js";

export type StorageBoundaryCode = Extract<
  WorkflowFailureCode,
  | "artifact_digest_mismatch"
  | "review_revision_mismatch"
  | "orchestration_invariant_failed"
>;

/**
 * Typed fail-closed boundary for workspace/storage operations.
 * Messages must stay bounded and MUST NOT include artifact/snapshot bytes,
 * absolute repository/workspace/storage paths, or Temporal task tokens.
 */
export class OrchestrationBoundaryError extends Error {
  override readonly name = "OrchestrationBoundaryError";
  readonly code: StorageBoundaryCode;

  constructor(code: StorageBoundaryCode, message: string) {
    super(message);
    this.code = code;
  }
}

export function failBoundary(
  code: StorageBoundaryCode,
  message: string,
): never {
  throw new OrchestrationBoundaryError(code, message);
}

export function isOrchestrationBoundaryError(
  error: unknown,
): error is OrchestrationBoundaryError {
  return error instanceof OrchestrationBoundaryError;
}

/**
 * Narrow lookup result. Only `missing` may participate in idempotent recovery.
 * Malformed / foreign / unsafe conditions MUST throw OrchestrationBoundaryError
 * instead of being represented here.
 */
export type LookupResult<T> =
  | { kind: "found"; value: T }
  | { kind: "missing" };

/**
 * Exact absence of a storage entry. Must not be used for corrupt/unsafe paths.
 * Prefer LookupResult from lookup APIs; this error is for call sites that need
 * throw/catch of true absence only.
 */
export class StorageEntryNotFoundError extends Error {
  override readonly name = "StorageEntryNotFoundError";

  constructor(message = "storage entry not found") {
    super(message);
  }
}

export function isStorageEntryNotFoundError(
  error: unknown,
): error is StorageEntryNotFoundError {
  return error instanceof StorageEntryNotFoundError;
}
