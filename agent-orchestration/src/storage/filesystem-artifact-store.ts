import fs from "node:fs";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ArtifactRef, ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeArtifactRef } from "../decode/artifacts.js";
import { sha256ArtifactDigest } from "../validate/hash.js";
import { atomicPublishBytes, readExactFileBytes } from "./atomic-file.js";
import { failBoundary } from "./errors.js";
import { ensureRunNamespace, runRootSegments } from "./layout.js";
import { deriveArtifactRef, hashToSafeFileStem } from "./opaque-id.js";
import { assertSafePathSegment, lookupContainedPath } from "./safe-path.js";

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
 * Role-scoped ArtifactStore authority (TA013.1).
 *
 * - zero or one writable artifact root for the current Worker
 * - explicit authorized read roots only (no search outside)
 * - ArtifactRef remains an opaque token; producer paths are never encoded
 */
export interface ArtifactStoreAuthority {
  /** Writable producer root. Absent for read-only roles (report-validator, commit). */
  writeRoot?: string;
  /** Authorized read roots (may include writeRoot). Canonicalized + de-duplicated. */
  readRoots: readonly string[];
}

function canonicalizeRoot(rootAbs: string): string {
  let real: string;
  try {
    real = fs.realpathSync(rootAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "artifact store root unavailable",
    );
  }
  return real;
}

function dedupeCanonicalRoots(roots: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of roots) {
    const real = canonicalizeRoot(raw);
    if (seen.has(real)) {
      continue;
    }
    seen.add(real);
    out.push(real);
  }
  return out;
}

function normalizeAuthority(
  authority: ArtifactStoreAuthority | string,
): { writeRoot: string | undefined; readRoots: readonly string[] } {
  if (typeof authority === "string") {
    const root = canonicalizeRoot(authority);
    return { writeRoot: root, readRoots: [root] };
  }
  const readRoots = dedupeCanonicalRoots(authority.readRoots);
  if (readRoots.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "artifact store requires at least one authorized read root",
    );
  }
  let writeRoot: string | undefined;
  if (authority.writeRoot !== undefined) {
    writeRoot = canonicalizeRoot(authority.writeRoot);
    if (!readRoots.includes(writeRoot)) {
      // Publication root must also be readable for verify-after-publish.
      failBoundary(
        "orchestration_invariant_failed",
        "artifact write root must be included in authorized read roots",
      );
    }
  }
  return { writeRoot, readRoots };
}

function artifactRelativeSegments(
  executionScopeKey: ExecutionScopeKey,
  ref: ArtifactRef,
): string[] {
  assertSafePathSegment(ref, "ArtifactRef");
  const fileStem = hashToSafeFileStem(ref);
  return [...runRootSegments(executionScopeKey), "artifacts", fileStem];
}

/**
 * Execution-scoped filesystem ArtifactStore with role-scoped multi-root authority.
 *
 * ArtifactRef is an opaque token (never a filesystem path). Digest authority
 * comes only from hashing the actually published bytes.
 *
 * Constructor accepts either:
 * - a single root string (write + read) — unit-test / single-root convenience
 * - {@link ArtifactStoreAuthority} for production role isolation
 */
export class FilesystemArtifactStore implements ArtifactStore {
  private readonly writeRoot: string | undefined;
  private readonly readRoots: readonly string[];

  constructor(authority: ArtifactStoreAuthority | string) {
    const normalized = normalizeAuthority(authority);
    this.writeRoot = normalized.writeRoot;
    this.readRoots = normalized.readRoots;
  }

  /** Authorized read roots after canonical-realpath de-duplication. */
  get authorizedReadRoots(): readonly string[] {
    return this.readRoots;
  }

  /** Writable root, if any. */
  get authorizedWriteRoot(): string | undefined {
    return this.writeRoot;
  }

  publish(input: {
    executionScopeKey: ExecutionScopeKey;
    logicalIdentity: string;
    bytes: Uint8Array;
  }): ArtifactBinding {
    if (this.writeRoot === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact publication not authorized for this Worker role",
      );
    }
    const writeRoot = this.writeRoot;
    ensureRunNamespace(writeRoot, input.executionScopeKey);
    const ref = deriveArtifactRef(
      `${input.executionScopeKey}\0${input.logicalIdentity}`,
    );
    const relativeSegments = artifactRelativeSegments(
      input.executionScopeKey,
      ref,
    );
    const published = atomicPublishBytes({
      rootAbs: writeRoot,
      relativeSegments,
      bytes: input.bytes,
      mode: 0o440,
    });
    const persisted = readExactFileBytes(published.path, writeRoot);
    const digest = sha256ArtifactDigest(persisted);
    return { ref, digest };
  }

  read(input: {
    executionScopeKey: ExecutionScopeKey;
    ref: ArtifactRef;
  }): Uint8Array {
    const ref = decodeArtifactRef(input.ref);
    const relativeSegments = artifactRelativeSegments(
      input.executionScopeKey,
      ref,
    );

    // Multi-root lookup preserves TA007 missing-vs-corrupt semantics per root:
    // true absence continues; unsafe/corrupt/non-regular fails closed immediately
    // (never fall through to another authorized root).
    const matches: { root: string; abs: string }[] = [];
    for (const root of this.readRoots) {
      const lookup = lookupContainedPath(root, relativeSegments);
      if (lookup.kind === "missing") {
        continue;
      }
      let lst: fs.Stats;
      try {
        lst = fs.lstatSync(lookup.value);
      } catch {
        failBoundary(
          "orchestration_invariant_failed",
          "artifact path unavailable under authorized root",
        );
      }
      if (lst.isSymbolicLink() || !lst.isFile()) {
        failBoundary(
          "orchestration_invariant_failed",
          "artifact path must be a regular file",
        );
      }
      matches.push({ root, abs: lookup.value });
    }

    if (matches.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "artifact unavailable",
      );
    }
    if (matches.length > 1) {
      // Same ref resolving through multiple distinct physical roots → fail closed.
      failBoundary(
        "orchestration_invariant_failed",
        "artifact ref resolves ambiguously through multiple authorized roots",
      );
    }
    const hit = matches[0]!;
    return readExactFileBytes(hit.abs, hit.root);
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
