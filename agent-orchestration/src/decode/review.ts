import type {
  ReviewCandidateEnvelope,
  ReviewSnapshotAuthorizationPayload,
  ReviewSnapshotAuthorizationPayloadV1,
  ReviewSnapshotAuthorizationPayloadV2,
  ReviewSnapshotRef,
  SnapshotObjectRef,
  ValidatedAcceptedReview,
  ValidatedBlockedReview,
  ValidatedChangesRequiredReview,
  ValidatedReviewProvenance,
  ValidatedReviewResult,
} from "../contracts/review.js";
import type { ReviewerEvidenceSet } from "../contracts/validation.js";
import {
  decodeArtifactBinding,
  decodeExactArtifactBinding,
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import {
  decodeAuthorizationDigest,
  decodeEvidenceSetDigest,
  decodeSnapshotContentDigest,
} from "./digests.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";
import { decodeModelInvocationResourceUsage } from "./resource-usage.js";
import { assertValidRepositoryKey } from "../pure/keys.js";

function decodeLogicalAttempt(value: unknown, label: string): number {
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

function decodeSafeLogicalAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative safe integer`);
  }
  return value;
}

export function decodeSnapshotObjectRef(
  value: unknown,
  label = "SnapshotObjectRef",
): SnapshotObjectRef {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["objectId", "treeRevision", "contentDigest"],
    label,
  );
  if (typeof value.objectId !== "string" || value.objectId.length === 0) {
    failDecode(`${label}.objectId: must be non-empty string`);
  }
  return {
    objectId: value.objectId,
    treeRevision: decodeTreeRevision(
      value.treeRevision,
      `${label}.treeRevision`,
    ),
    contentDigest: decodeSnapshotContentDigest(
      value.contentDigest,
      `${label}.contentDigest`,
    ),
  };
}

/**
 * Closed exact field set for ReviewSnapshotAuthorizationPayloadV1 (version 1).
 * Unknown fields are rejected before AuthorizationDigest canonicalization.
 * Preserved for TA011 Event History replay; MUST NOT authorize TA012 commit.
 */
export function decodeReviewSnapshotAuthorizationPayloadV1(
  value: unknown,
  label = "ReviewSnapshotAuthorizationPayloadV1",
): ReviewSnapshotAuthorizationPayloadV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "snapshotId",
      "objectRef",
      "sourceWorkspaceRef",
      "sourceImplementationReport",
      "createdForExecutionScopeKey",
      "createdForTaskKey",
      "createdForRequestCorrelationId",
      "createdForLogicalReviewAttempt",
    ],
    label,
  );
  if (value.schemaVersion !== "review-snapshot-authorization/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.snapshotId !== "string" || value.snapshotId.length === 0) {
    failDecode(`${label}.snapshotId: must be non-empty string`);
  }
  if (typeof value.createdForTaskKey !== "string") {
    failDecode(`${label}.createdForTaskKey: must be string`);
  }
  if (typeof value.createdForRequestCorrelationId !== "string") {
    failDecode(`${label}.createdForRequestCorrelationId: must be string`);
  }
  return {
    schemaVersion: "review-snapshot-authorization/1",
    snapshotId: value.snapshotId,
    objectRef: decodeSnapshotObjectRef(value.objectRef, `${label}.objectRef`),
    sourceWorkspaceRef: decodeNormativeWorkspaceRef(
      value.sourceWorkspaceRef,
      `${label}.sourceWorkspaceRef`,
    ),
    sourceImplementationReport: decodeExactArtifactBinding(
      value.sourceImplementationReport,
      `${label}.sourceImplementationReport`,
    ),
    createdForExecutionScopeKey: decodeExecutionScopeKey(
      value.createdForExecutionScopeKey,
      `${label}.createdForExecutionScopeKey`,
    ),
    createdForTaskKey: value.createdForTaskKey,
    createdForRequestCorrelationId: value.createdForRequestCorrelationId,
    createdForLogicalReviewAttempt: decodeSafeLogicalAttempt(
      value.createdForLogicalReviewAttempt,
      `${label}.createdForLogicalReviewAttempt`,
    ),
  };
}

/**
 * Closed exact field set for ReviewSnapshotAuthorizationPayloadV2 (version 2).
 * Includes digest-bound sourceRepositoryKey + sourceBaseRevision provenance.
 */
export function decodeReviewSnapshotAuthorizationPayloadV2(
  value: unknown,
  label = "ReviewSnapshotAuthorizationPayloadV2",
): ReviewSnapshotAuthorizationPayloadV2 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "snapshotId",
      "objectRef",
      "sourceWorkspaceRef",
      "sourceRepositoryKey",
      "sourceBaseRevision",
      "sourceImplementationReport",
      "createdForExecutionScopeKey",
      "createdForTaskKey",
      "createdForRequestCorrelationId",
      "createdForLogicalReviewAttempt",
    ],
    label,
  );
  if (value.schemaVersion !== "review-snapshot-authorization/2") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof value.snapshotId !== "string" || value.snapshotId.length === 0) {
    failDecode(`${label}.snapshotId: must be non-empty string`);
  }
  if (typeof value.createdForTaskKey !== "string") {
    failDecode(`${label}.createdForTaskKey: must be string`);
  }
  if (typeof value.createdForRequestCorrelationId !== "string") {
    failDecode(`${label}.createdForRequestCorrelationId: must be string`);
  }
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  try {
    assertValidRepositoryKey(value.sourceRepositoryKey);
  } catch {
    failDecode(`${label}.sourceRepositoryKey: invalid repositoryKey`);
  }
  return {
    schemaVersion: "review-snapshot-authorization/2",
    snapshotId: value.snapshotId,
    objectRef: decodeSnapshotObjectRef(value.objectRef, `${label}.objectRef`),
    sourceWorkspaceRef: decodeNormativeWorkspaceRef(
      value.sourceWorkspaceRef,
      `${label}.sourceWorkspaceRef`,
    ),
    sourceRepositoryKey: value.sourceRepositoryKey,
    sourceBaseRevision: decodeTreeRevision(
      value.sourceBaseRevision,
      `${label}.sourceBaseRevision`,
    ),
    sourceImplementationReport: decodeExactArtifactBinding(
      value.sourceImplementationReport,
      `${label}.sourceImplementationReport`,
    ),
    createdForExecutionScopeKey: decodeExecutionScopeKey(
      value.createdForExecutionScopeKey,
      `${label}.createdForExecutionScopeKey`,
    ),
    createdForTaskKey: value.createdForTaskKey,
    createdForRequestCorrelationId: value.createdForRequestCorrelationId,
    createdForLogicalReviewAttempt: decodeSafeLogicalAttempt(
      value.createdForLogicalReviewAttempt,
      `${label}.createdForLogicalReviewAttempt`,
    ),
  };
}

/**
 * Version-dispatching decoder for ReviewSnapshot authorization payloads.
 * Supports v1 (historical replay) and v2 (current commit authority).
 */
export function decodeReviewSnapshotAuthorizationPayload(
  value: unknown,
  label = "ReviewSnapshotAuthorizationPayload",
): ReviewSnapshotAuthorizationPayload {
  assertObject(value, label);
  if (value.schemaVersion === "review-snapshot-authorization/1") {
    return decodeReviewSnapshotAuthorizationPayloadV1(value, label);
  }
  if (value.schemaVersion === "review-snapshot-authorization/2") {
    return decodeReviewSnapshotAuthorizationPayloadV2(value, label);
  }
  failDecode(`${label}.schemaVersion: unsupported`);
}

export function decodeReviewSnapshotRef(
  value: unknown,
  label = "ReviewSnapshotRef",
): ReviewSnapshotRef {
  assertObject(value, label);
  assertExactKeys(value, ["authorization", "authorizationDigest"], label);
  return {
    authorization: decodeReviewSnapshotAuthorizationPayload(
      value.authorization,
      `${label}.authorization`,
    ),
    authorizationDigest: decodeAuthorizationDigest(
      value.authorizationDigest,
      `${label}.authorizationDigest`,
    ),
  };
}

export function decodeReviewerEvidenceSet(
  value: unknown,
  label = "ReviewerEvidenceSet",
): ReviewerEvidenceSet {
  assertObject(value, label);
  assertObject(value.payload, `${label}.payload`);
  if (value.payload.schemaVersion !== "reviewer-evidence-set/1") {
    failDecode(`${label}.payload.schemaVersion: unsupported`);
  }
  if (!Array.isArray(value.payload.items) || value.payload.items.length === 0) {
    failDecode(`${label}.payload.items: must be non-empty`);
  }
  const items = value.payload.items.map((item, index) =>
    decodeArtifactBinding(item, `${label}.payload.items[${index}]`),
  );
  // Reject exact duplicate bindings.
  for (let i = 0; i < items.length; i += 1) {
    for (let j = i + 1; j < items.length; j += 1) {
      const a = items[i]!;
      const b = items[j]!;
      if (a.ref === b.ref && a.digest === b.digest) {
        failDecode(`${label}: duplicate ArtifactBinding items are forbidden`);
      }
    }
  }
  return {
    payload: {
      schemaVersion: "reviewer-evidence-set/1",
      items: items as unknown as ReviewerEvidenceSet["payload"]["items"],
    },
    digest: decodeEvidenceSetDigest(value.digest, `${label}.digest`),
  };
}

export function decodeReviewCandidateEnvelope(
  value: unknown,
  label = "ReviewCandidateEnvelope",
): ReviewCandidateEnvelope {
  assertObject(value, label);
  if ("reviewRef" in value || "reviewDigest" in value) {
    failDecode(`${label}: parallel reviewRef/reviewDigest is forbidden`);
  }
  if (typeof value.sourceTaskKey !== "string") {
    failDecode(`${label}.sourceTaskKey: must be string`);
  }
  if (typeof value.sourceRequestCorrelationId !== "string") {
    failDecode(`${label}.sourceRequestCorrelationId: must be string`);
  }
  return {
    review: decodeArtifactBinding(value.review, `${label}.review`),
    reviewSnapshotRef: decodeReviewSnapshotRef(
      value.reviewSnapshotRef,
      `${label}.reviewSnapshotRef`,
    ),
    sourceImplementationReport: decodeArtifactBinding(
      value.sourceImplementationReport,
      `${label}.sourceImplementationReport`,
    ),
    reviewedEvidenceSetDigest: decodeEvidenceSetDigest(
      value.reviewedEvidenceSetDigest,
      `${label}.reviewedEvidenceSetDigest`,
    ),
    sourceExecutionScopeKey: decodeExecutionScopeKey(
      value.sourceExecutionScopeKey,
      `${label}.sourceExecutionScopeKey`,
    ),
    expectedTreeRevision: decodeTreeRevision(
      value.expectedTreeRevision,
      `${label}.expectedTreeRevision`,
    ),
    observedSnapshotTreeRevision: decodeTreeRevision(
      value.observedSnapshotTreeRevision,
      `${label}.observedSnapshotTreeRevision`,
    ),
    snapshotContentDigest: decodeSnapshotContentDigest(
      value.snapshotContentDigest,
      `${label}.snapshotContentDigest`,
    ),
    snapshotAuthorizationDigest: decodeAuthorizationDigest(
      value.snapshotAuthorizationDigest,
      `${label}.snapshotAuthorizationDigest`,
    ),
    sourceTaskKey: value.sourceTaskKey,
    sourceRequestCorrelationId: value.sourceRequestCorrelationId,
    logicalReviewAttempt: decodeLogicalAttempt(
      value.logicalReviewAttempt,
      `${label}.logicalReviewAttempt`,
    ),
    renderAttempt: decodeLogicalAttempt(
      value.renderAttempt,
      `${label}.renderAttempt`,
    ),
    ...("resourceUsage" in value && value.resourceUsage !== undefined
      ? {
          resourceUsage: decodeModelInvocationResourceUsage(
            value.resourceUsage,
            `${label}.resourceUsage`,
          ),
        }
      : {}),
  };
}

function decodeValidatedReviewProvenance(
  value: Record<string, unknown>,
  label: string,
): ValidatedReviewProvenance {
  if ("reviewRef" in value || "reviewDigest" in value) {
    failDecode(`${label}: parallel reviewRef/reviewDigest is forbidden`);
  }
  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  if (typeof value.reviewedSnapshotId !== "string" || value.reviewedSnapshotId.length === 0) {
    failDecode(`${label}.reviewedSnapshotId: must be non-empty string`);
  }
  if (typeof value.policyVersion !== "string" || value.policyVersion.length === 0) {
    failDecode(`${label}.policyVersion: must be non-empty string`);
  }
  if (typeof value.schemaVersion !== "string" || value.schemaVersion.length === 0) {
    failDecode(`${label}.schemaVersion: must be non-empty string`);
  }
  if (
    typeof value.blockingFindingCount !== "number" ||
    !Number.isInteger(value.blockingFindingCount) ||
    value.blockingFindingCount < 0
  ) {
    failDecode(`${label}.blockingFindingCount: must be a non-negative integer`);
  }

  return {
    review: decodeArtifactBinding(value.review, `${label}.review`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    reviewedEvidenceSetDigest: decodeEvidenceSetDigest(
      value.reviewedEvidenceSetDigest,
      `${label}.reviewedEvidenceSetDigest`,
    ),
    reviewedImplementationReport: decodeArtifactBinding(
      value.reviewedImplementationReport,
      `${label}.reviewedImplementationReport`,
    ),
    reviewedTreeRevision: decodeTreeRevision(
      value.reviewedTreeRevision,
      `${label}.reviewedTreeRevision`,
    ),
    reviewedSnapshotId: value.reviewedSnapshotId,
    reviewedSnapshotContentDigest: decodeSnapshotContentDigest(
      value.reviewedSnapshotContentDigest,
      `${label}.reviewedSnapshotContentDigest`,
    ),
    reviewedSnapshotAuthorizationDigest: decodeAuthorizationDigest(
      value.reviewedSnapshotAuthorizationDigest,
      `${label}.reviewedSnapshotAuthorizationDigest`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalReviewAttempt: decodeLogicalAttempt(
      value.logicalReviewAttempt,
      `${label}.logicalReviewAttempt`,
    ),
    renderAttempt: decodeLogicalAttempt(
      value.renderAttempt,
      `${label}.renderAttempt`,
    ),
    policyVersion: value.policyVersion,
    schemaVersion: value.schemaVersion,
    blockingFindingCount: value.blockingFindingCount,
  };
}

export function decodeValidatedAcceptedReview(
  value: unknown,
  label = "ValidatedAcceptedReview",
): ValidatedAcceptedReview {
  assertObject(value, label);
  if (value.verdict !== "accepted") {
    failDecode(`${label}: verdict must be accepted`);
  }
  if ("externalBlockCodes" in value && value.externalBlockCodes !== undefined) {
    failDecode(`${label}: accepted review must not carry externalBlockCodes`);
  }
  return {
    verdict: "accepted",
    ...decodeValidatedReviewProvenance(value, label),
  };
}

export function decodeValidatedChangesRequiredReview(
  value: unknown,
  label = "ValidatedChangesRequiredReview",
): ValidatedChangesRequiredReview {
  assertObject(value, label);
  if (value.verdict !== "changes_required") {
    failDecode(`${label}: verdict must be changes_required`);
  }
  if ("externalBlockCodes" in value && value.externalBlockCodes !== undefined) {
    failDecode(
      `${label}: changes_required review must not carry externalBlockCodes`,
    );
  }
  return {
    verdict: "changes_required",
    ...decodeValidatedReviewProvenance(value, label),
  };
}

export function decodeValidatedBlockedReview(
  value: unknown,
  label = "ValidatedBlockedReview",
): ValidatedBlockedReview {
  assertObject(value, label);
  if (value.verdict !== "blocked") {
    failDecode(`${label}: verdict must be blocked`);
  }
  if (!("externalBlockCodes" in value)) {
    failDecode(`${label}: blocked review requires externalBlockCodes`);
  }
  return {
    verdict: "blocked",
    ...decodeValidatedReviewProvenance(value, label),
    externalBlockCodes: decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      `${label}.externalBlockCodes`,
    ),
  };
}

export function decodeValidatedReviewResult(
  value: unknown,
  label = "ValidatedReviewResult",
): ValidatedReviewResult {
  assertObject(value, label);
  switch (value.verdict) {
    case "accepted":
      return decodeValidatedAcceptedReview(value, label);
    case "changes_required":
      return decodeValidatedChangesRequiredReview(value, label);
    case "blocked":
      return decodeValidatedBlockedReview(value, label);
    default:
      failDecode(`${label}: unknown verdict discriminator`);
  }
}
