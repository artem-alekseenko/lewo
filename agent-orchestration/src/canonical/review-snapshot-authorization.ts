import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { AuthorizationDigest } from "../contracts/digests.js";
import type {
  ReviewSnapshotAuthorizationPayload,
  ReviewSnapshotAuthorizationPayloadV1,
  ReviewSnapshotAuthorizationPayloadV2,
  ReviewSnapshotRef,
  SnapshotObjectRef,
} from "../contracts/review.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import {
  decodeExactArtifactBinding,
  decodeNormativeWorkspaceRef,
} from "../decode/artifacts.js";
import { brandAuthorizationDigest } from "../decode/digests.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeReviewSnapshotAuthorizationPayloadV1,
  decodeReviewSnapshotAuthorizationPayloadV2,
  decodeSnapshotObjectRef,
} from "../decode/review.js";
import {
  assertValidRepositoryKey,
  assertValidTaskKey,
  assertValidUuidV4,
} from "../pure/keys.js";
import { sha256HexDigest } from "../validate/hash.js";
import { failBoundary } from "../storage/errors.js";

const SNAPSHOT_ID_PATTERN = /^rs1\.[0-9a-f]{64}$/;

/**
 * Type-specific canonical serialization of ReviewSnapshotAuthorizationPayloadV1.
 *
 * Closed exact field set (version 1) — unknown fields rejected before hash:
 * - schemaVersion
 * - snapshotId
 * - objectRef { objectId, treeRevision, contentDigest }
 * - sourceWorkspaceRef { id } (optional TypeScript __brand only)
 * - sourceImplementationReport { ref, digest }
 * - createdForExecutionScopeKey
 * - createdForTaskKey
 * - createdForRequestCorrelationId
 * - createdForLogicalReviewAttempt
 *
 * Fixed:
 * - UTF-8 JSON
 * - exact field set / key order
 * - nested SnapshotObjectRef key order: objectId, treeRevision, contentDigest
 * - nested WorkspaceRef key order: id only (brand erased)
 * - nested ArtifactBinding order: ref, digest
 * - integer JSON encoding for createdForLogicalReviewAttempt
 * - no optional/undefined fields
 * - schemaVersion exactly review-snapshot-authorization/1
 * - snapshotId grammar: rs1.<hex64>
 * - taskKey / UUIDv4 / non-negative safe integer validated by strict decode
 *
 * authorizationDigest MUST NOT appear in the digestable payload.
 * AuthorizationDigest is computed ONLY from the decoded payload above.
 *
 * Historical TA011 Event Histories depend on exact v1 canonical bytes.
 */
export function canonicalizeReviewSnapshotAuthorizationPayloadV1(
  payload: ReviewSnapshotAuthorizationPayloadV1,
): string {
  const decoded = decodeReviewSnapshotAuthorizationPayloadV1(payload);
  if (!SNAPSHOT_ID_PATTERN.test(decoded.snapshotId)) {
    throw new DecodeError(
      "snapshotId: must match rs1.<hex64> encoding",
    );
  }
  assertValidTaskKey(decoded.createdForTaskKey);
  assertValidUuidV4(decoded.createdForRequestCorrelationId);

  return JSON.stringify({
    schemaVersion: "review-snapshot-authorization/1",
    snapshotId: decoded.snapshotId,
    objectRef: canonicalizeSnapshotObjectRef(decoded.objectRef),
    sourceWorkspaceRef: canonicalizeWorkspaceRef(decoded.sourceWorkspaceRef),
    sourceImplementationReport: canonicalizeArtifactBinding(
      decoded.sourceImplementationReport,
    ),
    createdForExecutionScopeKey: decoded.createdForExecutionScopeKey,
    createdForTaskKey: decoded.createdForTaskKey,
    createdForRequestCorrelationId: decoded.createdForRequestCorrelationId,
    createdForLogicalReviewAttempt: decoded.createdForLogicalReviewAttempt,
  });
}

/**
 * Type-specific canonical serialization of ReviewSnapshotAuthorizationPayloadV2.
 *
 * Closed exact field set (version 2) — adds digest-bound:
 * - sourceRepositoryKey (RepositoryRegistry authority only)
 * - sourceBaseRevision (WorkspaceRegistryRecord.baseRevision only)
 *
 * Field order is fixed and must not change once histories depend on it.
 */
export function canonicalizeReviewSnapshotAuthorizationPayloadV2(
  payload: ReviewSnapshotAuthorizationPayloadV2,
): string {
  const decoded = decodeReviewSnapshotAuthorizationPayloadV2(payload);
  if (!SNAPSHOT_ID_PATTERN.test(decoded.snapshotId)) {
    throw new DecodeError(
      "snapshotId: must match rs1.<hex64> encoding",
    );
  }
  assertValidTaskKey(decoded.createdForTaskKey);
  assertValidUuidV4(decoded.createdForRequestCorrelationId);
  assertValidRepositoryKey(decoded.sourceRepositoryKey);

  return JSON.stringify({
    schemaVersion: "review-snapshot-authorization/2",
    snapshotId: decoded.snapshotId,
    objectRef: canonicalizeSnapshotObjectRef(decoded.objectRef),
    sourceWorkspaceRef: canonicalizeWorkspaceRef(decoded.sourceWorkspaceRef),
    sourceRepositoryKey: decoded.sourceRepositoryKey,
    sourceBaseRevision: decoded.sourceBaseRevision,
    sourceImplementationReport: canonicalizeArtifactBinding(
      decoded.sourceImplementationReport,
    ),
    createdForExecutionScopeKey: decoded.createdForExecutionScopeKey,
    createdForTaskKey: decoded.createdForTaskKey,
    createdForRequestCorrelationId: decoded.createdForRequestCorrelationId,
    createdForLogicalReviewAttempt: decoded.createdForLogicalReviewAttempt,
  });
}

/**
 * Version-dispatching canonicalization. Preserves exact v1 bytes when replaying
 * a v1 payload; new executions use v2.
 */
export function canonicalizeReviewSnapshotAuthorizationPayload(
  payload: ReviewSnapshotAuthorizationPayload,
): string {
  if (payload.schemaVersion === "review-snapshot-authorization/1") {
    return canonicalizeReviewSnapshotAuthorizationPayloadV1(payload);
  }
  if (payload.schemaVersion === "review-snapshot-authorization/2") {
    return canonicalizeReviewSnapshotAuthorizationPayloadV2(payload);
  }
  const _exhaustive: never = payload;
  throw new DecodeError(
    `unsupported review snapshot authorization schemaVersion: ${
      (_exhaustive as ReviewSnapshotAuthorizationPayload).schemaVersion
    }`,
  );
}

function canonicalizeSnapshotObjectRef(ref: SnapshotObjectRef): {
  objectId: string;
  treeRevision: string;
  contentDigest: string;
} {
  const decoded = decodeSnapshotObjectRef(ref);
  return {
    objectId: decoded.objectId,
    treeRevision: decoded.treeRevision,
    contentDigest: decoded.contentDigest,
  };
}

function canonicalizeWorkspaceRef(ref: WorkspaceRef): { id: string } {
  return { id: decodeNormativeWorkspaceRef(ref).id };
}

function canonicalizeArtifactBinding(binding: ArtifactBinding): {
  ref: string;
  digest: string;
} {
  const decoded = decodeExactArtifactBinding(binding);
  return {
    ref: decoded.ref,
    digest: decoded.digest,
  };
}

export function sha256AuthorizationDigest(
  payload: ReviewSnapshotAuthorizationPayload,
): AuthorizationDigest {
  const canonical = canonicalizeReviewSnapshotAuthorizationPayload(payload);
  return brandAuthorizationDigest(
    sha256HexDigest(new TextEncoder().encode(canonical)),
  );
}

export function verifyAuthorizationDigest(ref: ReviewSnapshotRef): void {
  const recomputed = sha256AuthorizationDigest(ref.authorization);
  if (recomputed !== ref.authorizationDigest) {
    failBoundary(
      "artifact_digest_mismatch",
      "authorization payload rehash mismatch",
    );
  }
}
