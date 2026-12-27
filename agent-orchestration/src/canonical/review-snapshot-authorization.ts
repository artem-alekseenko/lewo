import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { AuthorizationDigest } from "../contracts/digests.js";
import type {
  ReviewSnapshotAuthorizationPayload,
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
  decodeReviewSnapshotAuthorizationPayload,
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
 * Type-specific canonical serialization of ReviewSnapshotAuthorizationPayload.
 *
 * Closed exact field set. It binds in the digest:
 * - sourceRepositoryKey (RepositoryRegistry authority only)
 * - sourceBaseRevision (WorkspaceRegistryRecord.baseRevision only)
 *
 * Field order is fixed and must not change once histories depend on it.
 */
export function canonicalizeReviewSnapshotAuthorizationPayload(
  payload: ReviewSnapshotAuthorizationPayload,
): string {
  const decoded = decodeReviewSnapshotAuthorizationPayload(payload);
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
