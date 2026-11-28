import type {
  CommitAcceptedRevisionInput,
  CommitDisposition,
  CommitFailedResult,
  CommitFailureCode,
  CommitTaskInput,
  CommitTaskResult,
  CommittedResult,
  CheckoutSynchronizationOutcome,
} from "../contracts/commit.js";
import { COMMIT_FAILURE_CODES } from "../contracts/commit.js";
import type { CheckoutSynchronizationFailureCode } from "../contracts/checkout-sync.js";
import { CHECKOUT_SYNCHRONIZATION_FAILURE_CODES } from "../contracts/checkout-sync.js";
import { decodeArtifactBinding, decodeExecutionScopeKey } from "./artifacts.js";
import { decodeAuthorizationDigest } from "./digests.js";
import { decodeTrustedTaskExecutionAuthority } from "./development-run.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeReadyForCommitResult } from "./results.js";
import { decodeTreeRevision } from "./stages.js";
import {
  assertValidTemporalRunId,
} from "../pure/commit-workflow-id.js";

const COMMIT_FAILURE_CODE_SET = new Set<string>(COMMIT_FAILURE_CODES);
const CHECKOUT_SYNC_FAILURE_CODE_SET = new Set<string>(
  CHECKOUT_SYNCHRONIZATION_FAILURE_CODES,
);

function decodeCheckoutSynchronizationOutcome(
  value: unknown,
  label: string,
): CheckoutSynchronizationOutcome {
  assertObject(value, label);
  if (value.status === "not_required" || value.status === "synchronized") {
    assertExactKeys(value, ["status"], label);
    return { status: value.status };
  }
  if (value.status === "failed") {
    assertExactKeys(value, ["status", "failureCode"], label);
    if (
      typeof value.failureCode !== "string" ||
      !CHECKOUT_SYNC_FAILURE_CODE_SET.has(value.failureCode)
    ) {
      failDecode(`${label}.failureCode: unknown CheckoutSynchronizationFailureCode`);
    }
    return {
      status: "failed",
      failureCode: value.failureCode as CheckoutSynchronizationFailureCode,
    };
  }
  failDecode(`${label}.status: must be not_required|synchronized|failed`);
}

/**
 * Wire-presence check for CommittedResult.checkoutSynchronization.
 *
 * Distinguishes explicit current-protocol evidence from a legacy payload that
 * omitted the field. Compatibility decoding may synthesize
 * `{ status: "not_required" }` for absent fields — that synthesized value is
 * NOT positive synchronization authority for a TA025-patched DevelopmentRun.
 *
 * Pure / Workflow-safe: no Node APIs.
 */
export function hasExplicitCheckoutSynchronization(value: unknown): boolean {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    Object.prototype.hasOwnProperty.call(record, "checkoutSynchronization") &&
    record.checkoutSynchronization !== undefined
  );
}


function decodeCommitFailureCode(
  value: unknown,
  label: string,
): CommitFailureCode {
  if (typeof value !== "string" || !COMMIT_FAILURE_CODE_SET.has(value)) {
    failDecode(`${label}: unknown CommitFailureCode`);
  }
  return value as CommitFailureCode;
}

function decodeNonEmptyString(value: unknown, label: string): string {
  if (typeof value !== "string" || value.length === 0) {
    failDecode(`${label}: must be non-empty string`);
  }
  return value;
}

function decodeUnixSeconds(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative Unix seconds integer`);
  }
  return value;
}

const FORBIDDEN_COMMIT_TASK_INPUT_KEYS = [
  "repositoryRoot",
  "targetRef",
  "baseRevision",
  "commitMessage",
  "author",
  "committer",
  "acceptedRevision",
  "workspacePath",
] as const;

/**
 * Strict decoder for Client → CommitTaskWorkflow input.
 * Rejects caller-controlled Git authority fields (exact-key + banned aliases).
 */
export function decodeCommitTaskInput(
  value: unknown,
  label = "CommitTaskInput",
): CommitTaskInput {
  assertObject(value, label);
  for (const banned of FORBIDDEN_COMMIT_TASK_INPUT_KEYS) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  assertExactKeys(
    value,
    [
      "sourceWorkflowId", "sourceFirstExecutionRunId", "readyForCommit",
      ...("taskDefinitionAuthority" in value ? ["taskDefinitionAuthority"] : []),
    ],
    label,
  );
  const sourceWorkflowId = decodeNonEmptyString(
    value.sourceWorkflowId,
    `${label}.sourceWorkflowId`,
  );
  const sourceFirstExecutionRunId = decodeNonEmptyString(
    value.sourceFirstExecutionRunId,
    `${label}.sourceFirstExecutionRunId`,
  );
  try {
    assertValidTemporalRunId(sourceFirstExecutionRunId);
  } catch {
    failDecode(
      `${label}.sourceFirstExecutionRunId: must be a lowercase Temporal run UUID`,
    );
  }
  return {
    sourceWorkflowId,
    sourceFirstExecutionRunId,
    readyForCommit: decodeReadyForCommitResult(
      value.readyForCommit,
      `${label}.readyForCommit`,
    ),
    ...("taskDefinitionAuthority" in value ? {
      taskDefinitionAuthority: decodeTrustedTaskExecutionAuthority(
        value.taskDefinitionAuthority, `${label}.taskDefinitionAuthority`,
      ),
    } : {}),
  };
}

/**
 * Strict decoder for Workflow → commitAcceptedRevision Activity input.
 */
export function decodeCommitAcceptedRevisionInput(
  value: unknown,
  label = "CommitAcceptedRevisionInput",
): CommitAcceptedRevisionInput {
  assertObject(value, label);
  const { commitMessageFormat, commitTimestampUnixSeconds, ...workflowInput } = value;
  if ("commitMessageFormat" in value && commitMessageFormat !== "conventional/1") {
    failDecode(`${label}.commitMessageFormat: unsupported`);
  }
  const taskInput = decodeCommitTaskInput(workflowInput, label);
  if (taskInput.taskDefinitionAuthority !== undefined && commitMessageFormat === undefined) {
    failDecode(`${label}: taskDefinitionAuthority requires commitMessageFormat`);
  }
  return {
    ...taskInput,
    commitTimestampUnixSeconds: decodeUnixSeconds(
      commitTimestampUnixSeconds,
      `${label}.commitTimestampUnixSeconds`,
    ),
    ...(commitMessageFormat === "conventional/1" ? { commitMessageFormat } : {}),
  };
}

export function decodeCommittedResult(
  value: unknown,
  label = "CommittedResult",
): CommittedResult {
  assertObject(value, label);
  const requiredKeys = [
    "outcome",
    "sourceWorkflowId",
    "sourceFirstExecutionRunId",
    "executionScopeKey",
    "taskKey",
    "requestCorrelationId",
    "acceptedRevision",
    "baseRevision",
    "commitRevision",
    "targetRef",
    "implementationReport",
    "review",
    "reviewedSnapshotId",
    "reviewedSnapshotAuthorizationDigest",
    "disposition",
  ] as const;
  const optionalKeys = ["checkoutSynchronization"] as const;
  for (const key of Object.keys(value)) {
    if (
      !(requiredKeys as readonly string[]).includes(key) &&
      !(optionalKeys as readonly string[]).includes(key)
    ) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of requiredKeys) {
    if (!(key in value)) {
      failDecode(`${label}: missing field ${key}`);
    }
  }
  if (value.outcome !== "committed") {
    failDecode(`${label}: outcome must be committed`);
  }
  const disposition = value.disposition;
  if (disposition !== "created" && disposition !== "recovered") {
    failDecode(`${label}.disposition: must be created|recovered`);
  }

  // Pre-TA025 Event Histories / idempotency caches omit the field. Synthesize
  // `{ status: "not_required" }` for decode/replay compatibility ONLY.
  // That synthesized value is NOT positive TA025 synchronization authority —
  // DevelopmentRun must use hasExplicitCheckoutSynchronization(raw) under
  // patch ta025-checkout-target-sync-v1 and treat ABSENT as unproven.
  let checkoutSynchronization: CheckoutSynchronizationOutcome = {
    status: "not_required",
  };
  if (hasExplicitCheckoutSynchronization(value)) {
    checkoutSynchronization = decodeCheckoutSynchronizationOutcome(
      value.checkoutSynchronization,
      `${label}.checkoutSynchronization`,
    );
  }

  return {
    outcome: "committed",
    sourceWorkflowId: decodeNonEmptyString(
      value.sourceWorkflowId,
      `${label}.sourceWorkflowId`,
    ),
    sourceFirstExecutionRunId: decodeNonEmptyString(
      value.sourceFirstExecutionRunId,
      `${label}.sourceFirstExecutionRunId`,
    ),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: decodeNonEmptyString(value.taskKey, `${label}.taskKey`),
    requestCorrelationId: decodeNonEmptyString(
      value.requestCorrelationId,
      `${label}.requestCorrelationId`,
    ),
    acceptedRevision: decodeTreeRevision(
      value.acceptedRevision,
      `${label}.acceptedRevision`,
    ),
    baseRevision: decodeTreeRevision(value.baseRevision, `${label}.baseRevision`),
    commitRevision: decodeTreeRevision(
      value.commitRevision,
      `${label}.commitRevision`,
    ),
    targetRef: decodeNonEmptyString(value.targetRef, `${label}.targetRef`),
    implementationReport: decodeArtifactBinding(
      value.implementationReport,
      `${label}.implementationReport`,
    ),
    review: decodeArtifactBinding(value.review, `${label}.review`),
    reviewedSnapshotId: decodeNonEmptyString(
      value.reviewedSnapshotId,
      `${label}.reviewedSnapshotId`,
    ),
    reviewedSnapshotAuthorizationDigest: decodeAuthorizationDigest(
      value.reviewedSnapshotAuthorizationDigest,
      `${label}.reviewedSnapshotAuthorizationDigest`,
    ),
    disposition: disposition as CommitDisposition,
    checkoutSynchronization,
  };
}

export function decodeCommitFailedResult(
  value: unknown,
  label = "CommitFailedResult",
): CommitFailedResult {
  assertObject(value, label);
  if (value.outcome !== "failed") {
    failDecode(`${label}: outcome must be failed`);
  }
  const baseKeys = [
    "outcome",
    "commitFailureCode",
    "sourceWorkflowId",
    "sourceFirstExecutionRunId",
  ] as const;
  const optional = [
    "executionScopeKey",
    "taskKey",
    "requestCorrelationId",
  ] as const;
  for (const key of Object.keys(value)) {
    if (
      !(baseKeys as readonly string[]).includes(key) &&
      !(optional as readonly string[]).includes(key)
    ) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of baseKeys) {
    if (!(key in value)) {
      failDecode(`${label}: missing field ${key}`);
    }
  }
  const result: CommitFailedResult = {
    outcome: "failed",
    commitFailureCode: decodeCommitFailureCode(
      value.commitFailureCode,
      `${label}.commitFailureCode`,
    ),
    sourceWorkflowId: decodeNonEmptyString(
      value.sourceWorkflowId,
      `${label}.sourceWorkflowId`,
    ),
    sourceFirstExecutionRunId: decodeNonEmptyString(
      value.sourceFirstExecutionRunId,
      `${label}.sourceFirstExecutionRunId`,
    ),
  };
  if ("executionScopeKey" in value && value.executionScopeKey !== undefined) {
    result.executionScopeKey = decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    );
  }
  if ("taskKey" in value && value.taskKey !== undefined) {
    result.taskKey = decodeNonEmptyString(value.taskKey, `${label}.taskKey`);
  }
  if (
    "requestCorrelationId" in value &&
    value.requestCorrelationId !== undefined
  ) {
    result.requestCorrelationId = decodeNonEmptyString(
      value.requestCorrelationId,
      `${label}.requestCorrelationId`,
    );
  }
  return result;
}

export function decodeCommitTaskResult(
  value: unknown,
  label = "CommitTaskResult",
): CommitTaskResult {
  assertObject(value, label);
  if (value.outcome === "committed") {
    return decodeCommittedResult(value, label);
  }
  if (value.outcome === "failed") {
    return decodeCommitFailedResult(value, label);
  }
  failDecode(`${label}: unknown outcome discriminator`);
}
