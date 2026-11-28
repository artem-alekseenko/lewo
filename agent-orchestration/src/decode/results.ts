import type {
  BlockedResult,
  CancelledResult,
  CorrectionLimitBlockedResult,
  ExternalBlockedResult,
  FailedResult,
  ReadyForCommitResult,
  RunTaskResult,
} from "../contracts/results.js";
import type { WorkflowFailureCode } from "../contracts/enums.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
} from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { assertObject, failDecode } from "./errors.js";
import {
  decodeValidatedAcceptedReview,
  decodeValidatedBlockedReview,
} from "./review.js";
import { decodeTreeRevision } from "./stages.js";
import { decodeOptionalRunTaskResourceUsage } from "./resource-usage.js";
import {
  decodeValidatedBlockedImplementationReport,
  decodeValidatedCompletedImplementationReport,
} from "./validation.js";
import type { RunTaskResourceUsageV1 } from "../contracts/resource-usage.js";
import { decodeTaskContinuationScope } from "./task-continuation.js";
import type { TaskContinuationScope } from "../contracts/identifiers.js";

const WORKFLOW_FAILURE_CODES = new Set<WorkflowFailureCode>([
  "implementation_report_invalid",
  "review_result_invalid",
  "execution_draft_invalid",
  "artifact_digest_mismatch",
  "review_revision_mismatch",
  "orchestration_invariant_failed",
  "correlation_id_reused",
  "agent_policy_unavailable",
  "agent_policy_version_mismatch",
  "task_environment_unavailable",
  "executor_attempt_interrupted",
  "reviewer_attempt_interrupted",
]);

function decodeAttempts(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    value < 0 ||
    !Number.isFinite(value)
  ) {
    failDecode(`${label}: must be a non-negative integer`);
  }
  return value;
}

function decodeCommonTerminalFields(
  value: Record<string, unknown>,
  label: string,
): {
  executionScopeKey: ReturnType<typeof decodeExecutionScopeKey>;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
} & (
  | { readonly resourceUsage: RunTaskResourceUsageV1 }
  | Record<never, never>
) & { readonly continuationScope?: TaskContinuationScope } {
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  const resourceUsage = decodeOptionalRunTaskResourceUsage(value, label);
  const common = {
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    attempts: decodeAttempts(value.attempts, `${label}.attempts`),
  };
  const continuationScope = value.continuationScope === undefined
    ? undefined
    : decodeTaskContinuationScope(value.continuationScope, `${label}.continuationScope`);
  return {
    ...common,
    ...(resourceUsage === undefined ? {} : { resourceUsage }),
    ...(continuationScope === undefined ? {} : { continuationScope }),
  };
}

export function decodeCancelledResult(
  value: unknown,
  label = "CancelledResult",
): CancelledResult {
  assertObject(value, label);
  if (value.outcome !== "cancelled") {
    failDecode(`${label}: outcome must be cancelled`);
  }
  return {
    outcome: "cancelled",
    ...decodeCommonTerminalFields(value, label),
  };
}

export function decodeCorrectionLimitBlockedResult(
  value: unknown,
  label = "CorrectionLimitBlockedResult",
): CorrectionLimitBlockedResult {
  assertObject(value, label);
  if (value.outcome !== "blocked" || value.kind !== "correction_limit") {
    failDecode(`${label}: expected outcome=blocked kind=correction_limit`);
  }
  if (value.workflowBlockCode !== "correction_limit_exceeded") {
    failDecode(`${label}.workflowBlockCode: must be correction_limit_exceeded`);
  }
  return {
    outcome: "blocked",
    kind: "correction_limit",
    workflowBlockCode: "correction_limit_exceeded",
    ...decodeCommonTerminalFields(value, label),
  };
}

export function decodeFailedResult(
  value: unknown,
  label = "FailedResult",
): FailedResult {
  assertObject(value, label);
  if (value.outcome !== "failed") {
    failDecode(`${label}: outcome must be failed`);
  }
  if ("failureEvidenceRef" in value) {
    failDecode(`${label}: bare failureEvidenceRef is forbidden`);
  }
  if (
    typeof value.workflowFailureCode !== "string" ||
    !WORKFLOW_FAILURE_CODES.has(value.workflowFailureCode as WorkflowFailureCode)
  ) {
    failDecode(`${label}.workflowFailureCode: unknown closed-enum code`);
  }

  const common = decodeCommonTerminalFields(value, label);
  if (!("failureEvidence" in value) || value.failureEvidence === undefined) {
    return {
      outcome: "failed",
      ...common,
      workflowFailureCode: value.workflowFailureCode as WorkflowFailureCode,
    };
  }

  // Bare artifact ref (string) without digest binding is invalid.
  if (typeof value.failureEvidence === "string") {
    failDecode(
      `${label}.failureEvidence: bare artifact reference is invalid; ArtifactBinding required`,
    );
  }

  return {
    outcome: "failed",
    ...common,
    workflowFailureCode: value.workflowFailureCode as WorkflowFailureCode,
    failureEvidence: decodeArtifactBinding(
      value.failureEvidence,
      `${label}.failureEvidence`,
    ),
  };
}

/**
 * Structural decode of ReadyForCommitResult.
 * Cross-object terminal provenance equality matrix remains later validation work.
 */
export function decodeReadyForCommitResult(
  value: unknown,
  label = "ReadyForCommitResult",
): ReadyForCommitResult {
  assertObject(value, label);
  if (value.outcome !== "ready_for_commit") {
    failDecode(`${label}: outcome must be ready_for_commit`);
  }
  if (value.continuationScope !== undefined) {
    failDecode(`${label}: ready_for_commit must not carry continuationScope`);
  }
  return {
    outcome: "ready_for_commit",
    ...decodeCommonTerminalFields(value, label),
    implementation: decodeValidatedCompletedImplementationReport(
      value.implementation,
      `${label}.implementation`,
    ),
    review: decodeValidatedAcceptedReview(value.review, `${label}.review`),
    acceptedRevision: decodeTreeRevision(
      value.acceptedRevision,
      `${label}.acceptedRevision`,
    ),
  };
}

/**
 * Structural decode of ExternalBlockedResult.
 * Cross-object terminal provenance equality matrix remains later validation work.
 */
export function decodeExternalBlockedResult(
  value: unknown,
  label = "ExternalBlockedResult",
): ExternalBlockedResult {
  assertObject(value, label);
  if (value.outcome !== "blocked" || value.kind !== "external") {
    failDecode(`${label}: expected outcome=blocked kind=external`);
  }
  return {
    outcome: "blocked",
    kind: "external",
    ...decodeCommonTerminalFields(value, label),
    implementation: decodeValidatedBlockedImplementationReport(
      value.implementation,
      `${label}.implementation`,
    ),
    review: decodeValidatedBlockedReview(value.review, `${label}.review`),
    externalBlockCodes: decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      `${label}.externalBlockCodes`,
    ),
  };
}

export function decodeBlockedResult(
  value: unknown,
  label = "BlockedResult",
): BlockedResult {
  assertObject(value, label);
  if (value.outcome !== "blocked") {
    failDecode(`${label}: expected outcome=blocked`);
  }
  if (value.kind === "correction_limit") {
    return decodeCorrectionLimitBlockedResult(value, label);
  }
  if (value.kind === "external") {
    return decodeExternalBlockedResult(value, label);
  }
  failDecode(`${label}: unknown blocked kind discriminator`);
}

/**
 * Structurally decode all five RunTaskResult branches owned by TA004.
 * ReadyForCommit / ExternalBlocked cross-object provenance equality remains
 * later validation/replay work — structural impossibility still fails closed.
 */
export function decodeRunTaskResult(
  value: unknown,
  label = "RunTaskResult",
): RunTaskResult {
  assertObject(value, label);
  switch (value.outcome) {
    case "cancelled":
      return decodeCancelledResult(value, label);
    case "failed":
      return decodeFailedResult(value, label);
    case "blocked":
      return decodeBlockedResult(value, label);
    case "ready_for_commit":
      return decodeReadyForCommitResult(value, label);
    default:
      failDecode(`${label}: unknown outcome discriminator`);
  }
}
