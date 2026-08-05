import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ReviewSnapshotRef } from "../contracts/review.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { decodeReviewSnapshotRef } from "../decode/review.js";
import {
  sha256AuthorizationDigest,
  verifyAuthorizationDigest,
} from "../canonical/review-snapshot-authorization.js";
import { atomicPublishBytes, readExactFileBytes } from "./atomic-file.js";
import { failBoundary } from "./errors.js";
import { ensureRunNamespace, runRootSegments } from "./layout.js";
import { hashToSafeFileStem } from "./opaque-id.js";
import {
  assertSafePathSegment,
  lookupContainedPath,
} from "./safe-path.js";

/**
 * Run-local ReviewSnapshot authorization records.
 * MUST NOT become global / cross-scope reusable handles.
 */
export class FilesystemSnapshotAuthorizationStore {
  constructor(private readonly storageRoot: string) {}

  persist(input: {
    executionScopeKey: ExecutionScopeKey;
    reviewSnapshotRef: ReviewSnapshotRef;
  }): ReviewSnapshotRef {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const ref = decodeReviewSnapshotRef(input.reviewSnapshotRef);
    if (ref.authorization.createdForExecutionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "authorization scope mismatch on persist",
      );
    }
    verifyAuthorizationDigest(ref);

    ensureRunNamespace(this.storageRoot, scope);
    const snapshotId = ref.authorization.snapshotId;
    assertSafePathSegment(snapshotId, "snapshotId");
    const fileStem = hashToSafeFileStem(snapshotId);
    const bytes = new TextEncoder().encode(`${JSON.stringify(ref)}\n`);
    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: [
        ...runRootSegments(scope),
        "snapshot-authorizations",
        `${fileStem}.json`,
      ],
      bytes,
      mode: 0o440,
    });
    return ref;
  }

  /**
   * Trusted open/verify inside the current ExecutionScopeKey only.
   * Cross-scope → orchestration_invariant_failed
   * Rehash mismatch → artifact_digest_mismatch
   */
  openAndVerify(input: {
    executionScopeKey: ExecutionScopeKey;
    snapshotId: string;
    expectedDigest?: ReviewSnapshotRef["authorizationDigest"];
  }): ReviewSnapshotRef {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    assertSafePathSegment(input.snapshotId, "snapshotId");
    const fileStem = hashToSafeFileStem(input.snapshotId);
    const pathLookup = lookupContainedPath(this.storageRoot, [
      ...runRootSegments(scope),
      "snapshot-authorizations",
      `${fileStem}.json`,
    ]);
    if (pathLookup.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "review snapshot authorization unavailable in current ExecutionScopeKey",
      );
    }

    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    let parsed: unknown;
    try {
      parsed = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
    } catch {
      failBoundary(
        "artifact_digest_mismatch",
        "authorization record corrupt",
      );
    }

    let ref: ReviewSnapshotRef;
    try {
      ref = decodeReviewSnapshotRef(parsed);
    } catch {
      failBoundary(
        "artifact_digest_mismatch",
        "authorization record decode failed",
      );
    }

    if (ref.authorization.createdForExecutionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "cross-scope ReviewSnapshotRef rejected",
      );
    }
    if (ref.authorization.snapshotId !== input.snapshotId) {
      failBoundary(
        "orchestration_invariant_failed",
        "authorization snapshotId mismatch",
      );
    }

    const recomputed = sha256AuthorizationDigest(ref.authorization);
    if (recomputed !== ref.authorizationDigest) {
      failBoundary(
        "artifact_digest_mismatch",
        "authorization payload rehash mismatch",
      );
    }
    if (
      input.expectedDigest !== undefined &&
      input.expectedDigest !== ref.authorizationDigest
    ) {
      failBoundary(
        "artifact_digest_mismatch",
        "authorization digest mismatch",
      );
    }
    return ref;
  }

  /**
   * Remove run-local authorization records for a scope during cleanup.
   * Never touches globally reusable content-addressed SnapshotObject store.
   */
  deleteAllForScope(executionScopeKey: ExecutionScopeKey): void {
    const scope = decodeExecutionScopeKey(executionScopeKey);
    const pathLookup = lookupContainedPath(this.storageRoot, [
      ...runRootSegments(scope),
      "snapshot-authorizations",
    ]);
    if (pathLookup.kind === "missing") {
      return;
    }
    const dirAbs = pathLookup.value;
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(dirAbs, { withFileTypes: true });
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot authorization cleanup inspect failed",
      );
    }
    for (const entry of entries) {
      if (!entry.isFile() && !entry.isSymbolicLink()) {
        continue;
      }
      try {
        fs.unlinkSync(path.join(dirAbs, entry.name));
      } catch {
        failBoundary(
          "orchestration_invariant_failed",
          "snapshot authorization cleanup failed",
        );
      }
    }
  }
}
