import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { AuthorizationDigest } from "../contracts/digests.js";
import type {
  ReviewSnapshotAuthorizationPayloadV1,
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
  decodeSnapshotObjectRef,
} from "../decode/review.js";
import {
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
  payload: ReviewSnapshotAuthorizationPayloadV1,
): AuthorizationDigest {
  const canonical = canonicalizeReviewSnapshotAuthorizationPayloadV1(payload);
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
