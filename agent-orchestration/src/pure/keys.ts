import { DecodeError, failDecode } from "../decode/errors.js";

/**
 * Canonical key grammar (research / FR-ORCH-052):
 * - lowercase
 * - charset [a-z0-9] with optional interior . _ -
 * - no ':'
 * - length 1..64
 */
export const KEY_MAX_LENGTH = 64;
export const KEY_PATTERN = /^[a-z0-9](?:[a-z0-9._-]{0,62}[a-z0-9])?$/;

export const UUID_V4_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

export function assertValidRepositoryKey(value: string): void {
  if (value.includes(":")) {
    failDecode("invalid_repository_key: delimiter ':' is forbidden");
  }
  if (value.length === 0 || value.length > KEY_MAX_LENGTH) {
    failDecode("invalid_repository_key: length out of bounds");
  }
  if (!KEY_PATTERN.test(value)) {
    failDecode("invalid_repository_key: non-canonical grammar");
  }
}

export function assertValidTaskKey(value: string): void {
  if (value.includes(":")) {
    failDecode("invalid_task_key: delimiter ':' is forbidden");
  }
  if (value.length === 0 || value.length > KEY_MAX_LENGTH) {
    failDecode("invalid_task_key: length out of bounds");
  }
  if (!KEY_PATTERN.test(value)) {
    failDecode("invalid_task_key: non-canonical grammar");
  }
}

export function assertValidUuidV4(value: string): void {
  if (!UUID_V4_PATTERN.test(value)) {
    failDecode("requestCorrelationId must be canonical lowercase UUIDv4");
  }
}

export function isDecodeError(error: unknown): error is DecodeError {
  return error instanceof DecodeError;
}
