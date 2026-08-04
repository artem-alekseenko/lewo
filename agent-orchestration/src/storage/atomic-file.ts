import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { failBoundary } from "./errors.js";
import {
  ensureDirContained,
  isInsideRoot,
  lookupContainedPath,
  readContainedFileBytes,
  resolveContainedPath,
} from "./safe-path.js";

/**
 * Atomically publish exact bytes to a contained final path under `rootAbs`.
 *
 * Syscall order (desired final mode before visibility):
 * - ensure parent directory under root
 * - create temp (O_EXCL)
 * - write all bytes
 * - fchmod(tempFd, desiredFinalMode)
 * - fsync(tempFd)
 * - close
 * - link temp → final  (inode already has intended mode)
 * - unlink temp
 * - fsync parent dir
 *
 * Same-byte reuse policy:
 * - existing entry must be a regular file
 * - mode must already be the intended safe mode (not owner/group/world writable)
 * - unexpected writable mode → fail closed (no silent accept of provenance-critical writable files)
 *
 * Plain rename onto an existing final is forbidden (Linux rename replaces).
 */
export function atomicPublishBytes(input: {
  rootAbs: string;
  relativeSegments: readonly string[];
  bytes: Uint8Array;
  mode?: number;
}): { path: string; reused: boolean } {
  const mode = input.mode ?? 0o440;
  assertSafeFileMode(mode);
  if (input.relativeSegments.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "atomic publish requires a file path",
    );
  }
  const dirSegments = input.relativeSegments.slice(0, -1);
  if (dirSegments.length > 0) {
    ensureDirContained(input.rootAbs, dirSegments);
  } else {
    resolveContainedPath(input.rootAbs, [], { mustExist: true });
  }

  const existing = tryReadExistingFinal(input.rootAbs, input.relativeSegments);
  if (existing.kind === "found") {
    if (!bytesEqual(existing.bytes, input.bytes)) {
      failBoundary(
        "orchestration_invariant_failed",
        "refusing to overwrite provenance-critical bytes with different content",
      );
    }
    assertExistingFinalSafeMode(existing.path, mode);
    return { path: existing.path, reused: true };
  }

  const finalAbs = resolveContainedPath(input.rootAbs, input.relativeSegments);
  const parentDir = path.dirname(finalAbs);
  const rootReal = fs.realpathSync(input.rootAbs);
  const tmpName = `.tmp-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2)}`;
  const tmpAbs = path.join(parentDir, tmpName);
  if (!isInsideRoot(tmpAbs, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "temp path escapes storage root",
    );
  }

  let fd: number | undefined;
  try {
    fd = fs.openSync(
      tmpAbs,
      fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_EXCL,
      0o600,
    );
    writeAllSync(fd, input.bytes);
    // Desired final mode must be on the inode before the final hard link appears.
    fs.fchmodSync(fd, mode);
    fs.fsyncSync(fd);
    fs.closeSync(fd);
    fd = undefined;

    try {
      fs.linkSync(tmpAbs, finalAbs);
    } catch (linkError) {
      const code =
        linkError !== null &&
        typeof linkError === "object" &&
        "code" in linkError
          ? String((linkError as { code: unknown }).code)
          : "";
      if (code !== "EEXIST") {
        throw linkError;
      }
      // Contending publisher won; never replace. Verify exact bytes + safe mode.
      unlinkQuiet(tmpAbs);
      const raced = readExistingFinalOrFail(
        input.rootAbs,
        input.relativeSegments,
      );
      if (!bytesEqual(raced.bytes, input.bytes)) {
        failBoundary(
          "orchestration_invariant_failed",
          "refusing to overwrite provenance-critical bytes with different content",
        );
      }
      assertExistingFinalSafeMode(raced.path, mode);
      return { path: raced.path, reused: true };
    }

    unlinkQuiet(tmpAbs);
    // Final hard link shares the inode that already has desiredFinalMode.
    fsyncParentDir(parentDir);
  } catch (error) {
    if (fd !== undefined) {
      try {
        fs.closeSync(fd);
      } catch {
        // ignore
      }
    }
    unlinkQuiet(tmpAbs);

    if (
      error instanceof Error &&
      error.name === "OrchestrationBoundaryError"
    ) {
      throw error;
    }

    // Another writer may have published between our miss check and link.
    const after = tryReadExistingFinal(input.rootAbs, input.relativeSegments);
    if (after.kind === "found") {
      if (bytesEqual(after.bytes, input.bytes)) {
        assertExistingFinalSafeMode(after.path, mode);
        return { path: after.path, reused: true };
      }
      failBoundary(
        "orchestration_invariant_failed",
        "refusing to overwrite provenance-critical bytes with different content",
      );
    }
    failBoundary(
      "orchestration_invariant_failed",
      "atomic publish failed",
    );
  }

  const published = resolveContainedPath(
    input.rootAbs,
    input.relativeSegments,
    { mustExist: true },
  );
  assertExistingFinalSafeMode(published, mode);
  return { path: published, reused: false };
}

/**
 * Read exact file bytes only after proving the path remains contained and is
 * not a symlink escape of `rootAbs`.
 */
export function readExactFileBytes(fileAbs: string, rootAbs: string): Uint8Array {
  return readContainedFileBytes(fileAbs, rootAbs);
}

/** Intended publication modes must not be owner/group/world writable. */
export function assertSafeFileMode(mode: number): void {
  if ((mode & 0o222) !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "published file mode must not be writable",
    );
  }
}

function assertExistingFinalSafeMode(fileAbs: string, intendedMode: number): void {
  let st: fs.Stats;
  try {
    st = fs.lstatSync(fileAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "published file unavailable",
    );
  }
  if (!st.isFile() || st.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      "published path must be a regular file",
    );
  }
  const actual = st.mode & 0o777;
  if ((actual & 0o222) !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "published file has unsafe writable mode",
    );
  }
  if (actual !== (intendedMode & 0o777)) {
    failBoundary(
      "orchestration_invariant_failed",
      "published file mode mismatch",
    );
  }
}

function tryReadExistingFinal(
  rootAbs: string,
  relativeSegments: readonly string[],
):
  | { kind: "found"; path: string; bytes: Uint8Array }
  | { kind: "missing" } {
  const lookup = lookupContainedPath(rootAbs, relativeSegments);
  if (lookup.kind === "missing") {
    return { kind: "missing" };
  }
  const bytes = readContainedFileBytes(lookup.value, rootAbs);
  return { kind: "found", path: lookup.value, bytes };
}

function readExistingFinalOrFail(
  rootAbs: string,
  relativeSegments: readonly string[],
): { path: string; bytes: Uint8Array } {
  const existing = tryReadExistingFinal(rootAbs, relativeSegments);
  if (existing.kind === "missing") {
    failBoundary(
      "orchestration_invariant_failed",
      "atomic publish raced but final is unavailable",
    );
  }
  return { path: existing.path, bytes: existing.bytes };
}

/** Full-write: never assume a single writeSync consumes the whole buffer. */
function writeAllSync(fd: number, bytes: Uint8Array): void {
  // Prefer writeFileSync(fd) which writes the complete buffer.
  fs.writeFileSync(fd, bytes);
}

function fsyncParentDir(parentDir: string): void {
  let dirFd: number | undefined;
  try {
    dirFd = fs.openSync(parentDir, fs.constants.O_RDONLY);
    fs.fsyncSync(dirFd);
  } catch {
    // Best-effort durability; publication identity is already linked.
  } finally {
    if (dirFd !== undefined) {
      try {
        fs.closeSync(dirFd);
      } catch {
        // ignore
      }
    }
  }
}

function unlinkQuiet(target: string): void {
  try {
    if (fs.existsSync(target)) {
      fs.unlinkSync(target);
    }
  } catch {
    // ignore
  }
}

function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) {
      return false;
    }
  }
  return true;
}

/** Test helper: create an empty private temp directory. */
export function makeTempStorageRoot(prefix = "lewo-storage-"): string {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  fs.chmodSync(root, 0o750);
  return root;
}
