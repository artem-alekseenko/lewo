import fs from "node:fs";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ArtifactRef, ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeArtifactRef } from "../decode/artifacts.js";
import { sha256ArtifactDigest } from "../validate/hash.js";
import { atomicPublishBytes, readExactFileBytes } from "./atomic-file.js";
import { failBoundary } from "./errors.js";
import { ensureRunNamespace, runRootSegments } from "./layout.js";
import { deriveArtifactRef, hashToSafeFileStem } from "./opaque-id.js";
import { assertSafePathSegment, resolveContainedPath } from "./safe-path.js";

export interface ArtifactStore {
  publish(input: {
    executionScopeKey: ExecutionScopeKey;
    logicalIdentity: string;
    bytes: Uint8Array;
  }): ArtifactBinding;
  read(input: {
    executionScopeKey: ExecutionScopeKey;
    ref: ArtifactRef;
  }): Uint8Array;
  verify(input: {
    executionScopeKey: ExecutionScopeKey;
    binding: ArtifactBinding;
  }): Uint8Array;
}

/**
 * Execution-scoped filesystem ArtifactStore.
 *
 * ArtifactRef is an opaque token (never a filesystem path). Digest authority
 * comes only from hashing the actually published bytes.
 */
export class FilesystemArtifactStore implements ArtifactStore {
  constructor(private readonly storageRoot: string) {}

  publish(input: {
    executionScopeKey: ExecutionScopeKey;
    logicalIdentity: string;
    bytes: Uint8Array;
  }): ArtifactBinding {
    ensureRunNamespace(this.storageRoot, input.executionScopeKey);
    const ref = deriveArtifactRef(
      `${input.executionScopeKey}\0${input.logicalIdentity}`,
    );
    assertSafePathSegment(ref, "ArtifactRef");
    const fileStem = hashToSafeFileStem(ref);
    const relativeSegments = [
      ...runRootSegments(input.executionScopeKey),
      "artifacts",
      fileStem,
    ];
    const published = atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments,
      bytes: input.bytes,
      mode: 0o440,
    });
    const persisted = readExactFileBytes(published.path, this.storageRoot);
    const digest = sha256ArtifactDigest(persisted);
    return { ref, digest };
  }

  read(input: {
    executionScopeKey: ExecutionScopeKey;
    ref: ArtifactRef;
  }): Uint8Array {
    const ref = decodeArtifactRef(input.ref);
    assertSafePathSegment(ref, "ArtifactRef");
    const fileStem = hashToSafeFileStem(ref);
    const relativeSegments = [
      ...runRootSegments(input.executionScopeKey),
      "artifacts",
      fileStem,
    ];
    const abs = resolveContainedPath(this.storageRoot, relativeSegments, {
      mustExist: true,
    });
    let stat: fs.Stats;
    try {
      stat = fs.statSync(abs);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact unavailable",
      );
    }
    if (!stat.isFile()) {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact unavailable",
      );
    }
    return readExactFileBytes(abs, this.storageRoot);
  }

  verify(input: {
    executionScopeKey: ExecutionScopeKey;
    binding: ArtifactBinding;
  }): Uint8Array {
    const bytes = this.read({
      executionScopeKey: input.executionScopeKey,
      ref: input.binding.ref,
    });
    const actual = sha256ArtifactDigest(bytes);
    if (actual !== input.binding.digest) {
      failBoundary(
        "artifact_digest_mismatch",
        "artifact binding digest mismatch",
      );
    }
    return bytes;
  }
}
