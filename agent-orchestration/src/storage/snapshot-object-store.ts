import type { SnapshotContentDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type { SnapshotObjectRef } from "../contracts/review.js";
import { decodeSnapshotContentDigest } from "../decode/digests.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { decodeSnapshotObjectRef } from "../decode/review.js";
import { DecodeError } from "../decode/errors.js";
import { sha256HexDigest } from "../validate/hash.js";
import { atomicPublishBytes, readExactFileBytes } from "./atomic-file.js";
import { failBoundary } from "./errors.js";
import { ensureGlobalSnapshotRoot } from "./layout.js";
import { deriveSnapshotObjectId } from "./opaque-id.js";
import { assertSafePathSegment, resolveContainedPath } from "./safe-path.js";

function digestHex64(digest: SnapshotContentDigest): string {
  return digest.slice("sha256:".length);
}

function decodeOrInvariant<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot object ref decode failed",
      );
    }
    throw error;
  }
}

/**
 * Global content-addressed immutable SnapshotObject store.
 * Objects MAY be reused across ExecutionScopeKeys.
 */
export class FilesystemSnapshotObjectStore {
  constructor(private readonly storageRoot: string) {}

  publish(input: {
    treeRevision: TreeRevision;
    bytes: Uint8Array;
  }): SnapshotObjectRef {
    ensureGlobalSnapshotRoot(this.storageRoot);
    const treeRevision = decodeTreeRevision(input.treeRevision);
    const contentDigest = decodeSnapshotContentDigest(
      sha256HexDigest(input.bytes),
    );
    const objectId = deriveSnapshotObjectId(digestHex64(contentDigest));
    assertSafePathSegment(objectId, "SnapshotObjectRef.objectId");

    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: ["snapshots", "objects", objectId],
      bytes: input.bytes,
      mode: 0o440,
    });

    // Byte-verify after publish / reuse.
    const verified = this.verify({
      objectId,
      treeRevision,
      contentDigest,
    });
    void verified;
    return { objectId, treeRevision, contentDigest };
  }

  verify(ref: SnapshotObjectRef): Uint8Array {
    const decoded = decodeOrInvariant(() => decodeSnapshotObjectRef(ref));
    const expectedObjectId = deriveSnapshotObjectId(
      digestHex64(decoded.contentDigest),
    );
    if (decoded.objectId !== expectedObjectId) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot objectId is not content-addressed from contentDigest",
      );
    }
    assertSafePathSegment(decoded.objectId, "SnapshotObjectRef.objectId");
    const abs = resolveContainedPath(
      this.storageRoot,
      ["snapshots", "objects", decoded.objectId],
      { mustExist: true },
    );
    const bytes = readExactFileBytes(abs, this.storageRoot);
    const actual = decodeSnapshotContentDigest(sha256HexDigest(bytes));
    if (actual !== decoded.contentDigest) {
      failBoundary(
        "artifact_digest_mismatch",
        "snapshot content digest mismatch",
      );
    }
    // TreeRevision metadata mismatch is NOT automatically digest mismatch.
    return bytes;
  }

  readBytes(objectId: string): Uint8Array {
    assertSafePathSegment(objectId, "SnapshotObjectRef.objectId");
    const abs = resolveContainedPath(
      this.storageRoot,
      ["snapshots", "objects", objectId],
      { mustExist: true },
    );
    return readExactFileBytes(abs, this.storageRoot);
  }
}
