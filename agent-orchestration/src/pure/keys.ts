import { DecodeError, failDecode } from "../decode/errors.js";
import type { AgentReportTaskId } from "../contracts/identifiers.js";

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

/**
 * `.agent` implementation-report / review-result `task_id` grammar.
 * Distinct from orchestration {@link KEY_PATTERN} taskKey.
 * Matches `.agent/schemas/implementation-report.schema.json`.
 */
export const AGENT_REPORT_TASK_ID_PATTERN =
  /^T[0-9]{3,}$|^POLICY-[A-Z0-9-]+$/;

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

/**
 * Orchestration taskKey — KEY_PATTERN only.
 * Rejects `.agent` report identities such as `T009` / `POLICY-…`.
 */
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

/**
 * Decode a schema-valid `.agent` report `task_id`.
 * Must not be used as an orchestration taskKey.
 */
export function decodeAgentReportTaskId(
  value: unknown,
  label = "AgentReportTaskId",
): AgentReportTaskId {
  if (typeof value !== "string") {
    failDecode(`${label}: must be string`);
  }
  if (!AGENT_REPORT_TASK_ID_PATTERN.test(value)) {
    failDecode(`${label}: non-canonical .agent task_id grammar`);
  }
  return value as AgentReportTaskId;
}

export function assertValidAgentReportTaskId(value: string): void {
  decodeAgentReportTaskId(value, "AgentReportTaskId");
}

export function assertValidUuidV4(value: string): void {
  if (!UUID_V4_PATTERN.test(value)) {
    failDecode("requestCorrelationId must be canonical lowercase UUIDv4");
  }
}

export function isDecodeError(error: unknown): error is DecodeError {
  return error instanceof DecodeError;
}
