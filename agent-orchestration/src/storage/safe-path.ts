import fs from "node:fs";
import path from "node:path";
import { failBoundary, type LookupResult } from "./errors.js";

const SAFE_SEGMENT = /^[A-Za-z0-9._-]{1,128}$/;

export function assertSafePathSegment(segment: string, label: string): void {
  if (!SAFE_SEGMENT.test(segment)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: unsafe path segment`,
    );
  }
  if (segment === "." || segment === "..") {
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: unsafe path segment`,
    );
  }
}

export function isInsideRoot(targetReal: string, rootReal: string): boolean {
  const rootPrefix = rootReal.endsWith(path.sep)
    ? rootReal
    : `${rootReal}${path.sep}`;
  return targetReal === rootReal || targetReal.startsWith(rootPrefix);
}

/**
 * Resolve `segments` under `rootAbs` with containment checks.
 * Rejects absolute segments, `..`, and symlink escapes of the root.
 */
export function resolveContainedPath(
  rootAbs: string,
  segments: readonly string[],
  options: { mustExist?: boolean } = {},
): string {
  let rootReal: string;
  try {
    rootReal = fs.realpathSync(rootAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "storage root unavailable",
    );
  }

  for (const segment of segments) {
    assertSafePathSegment(segment, "path");
  }

  const joined = path.resolve(rootReal, ...segments);
  if (!isInsideRoot(joined, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "path escapes storage root",
    );
  }

  if (options.mustExist) {
    const lookup = lookupContainedPath(rootAbs, segments);
    if (lookup.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "path unavailable under storage root",
      );
    }
    return lookup.value;
  }

  // Walk existing ancestors and reject symlink escapes; return full joined path
  // even when leaf (or intermediate) components do not exist yet.
  walkExistingAncestors(rootReal, segments);
  if (!isInsideRoot(joined, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "path escapes storage root",
    );
  }
  return joined;
}

/**
 * Narrow lookup: true absence → missing; symlink escape / unsafe → fail closed.
 * Never conflates corrupt/foreign/unsafe with missing.
 */
export function lookupContainedPath(
  rootAbs: string,
  segments: readonly string[],
): LookupResult<string> {
  let rootReal: string;
  try {
    rootReal = fs.realpathSync(rootAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "storage root unavailable",
    );
  }

  for (const segment of segments) {
    assertSafePathSegment(segment, "path");
  }

  const joined = path.resolve(rootReal, ...segments);
  if (!isInsideRoot(joined, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "path escapes storage root",
    );
  }

  walkExistingAncestors(rootReal, segments);

  let lst: fs.Stats;
  try {
    lst = fs.lstatSync(joined);
  } catch (error) {
    const code =
      error !== null && typeof error === "object" && "code" in error
        ? String((error as { code: unknown }).code)
        : "";
    if (code === "ENOENT") {
      return { kind: "missing" };
    }
    failBoundary(
      "orchestration_invariant_failed",
      "path unavailable under storage root",
    );
  }

  let targetReal: string;
  try {
    targetReal = fs.realpathSync(joined);
  } catch {
    // Dangling symlink / unresolvable leaf — fail closed (not "missing").
    failBoundary(
      "orchestration_invariant_failed",
      "symlink escapes storage root",
    );
  }
  if (!isInsideRoot(targetReal, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "symlink escapes storage root",
    );
  }
  void lst;
  return { kind: "found", value: targetReal };
}

/**
 * Read bytes from an absolute path only after proving containment under root.
 * Callers MUST NOT read first and check containment afterwards.
 */
export function readContainedFileBytes(
  fileAbs: string,
  rootAbs: string,
): Uint8Array {
  const rootReal = fs.realpathSync(rootAbs);
  let targetReal: string;
  try {
    // lstat first so a leaf symlink cannot be read before containment proof.
    const lst = fs.lstatSync(fileAbs);
    void lst;
    targetReal = fs.realpathSync(fileAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "file unavailable under storage root",
    );
  }
  if (!isInsideRoot(targetReal, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "file escapes storage root",
    );
  }
  return fs.readFileSync(targetReal);
}

function walkExistingAncestors(
  rootReal: string,
  segments: readonly string[],
): void {
  let cursor = rootReal;
  for (const segment of segments) {
    const next = path.join(cursor, segment);
    let lst: fs.Stats;
    try {
      lst = fs.lstatSync(next);
    } catch (error) {
      const code =
        error !== null && typeof error === "object" && "code" in error
          ? String((error as { code: unknown }).code)
          : "";
      if (code === "ENOENT") {
        return;
      }
      failBoundary(
        "orchestration_invariant_failed",
        "path unavailable under storage root",
      );
    }
    let nextReal: string;
    try {
      nextReal = fs.realpathSync(next);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "symlink escapes storage root",
      );
    }
    if (!isInsideRoot(nextReal, rootReal)) {
      failBoundary(
        "orchestration_invariant_failed",
        "symlink escapes storage root",
      );
    }
    if (lst.isSymbolicLink() && segments[segments.length - 1] === segment) {
      // Leaf reached via walk — containment already proven above.
    }
    cursor = nextReal;
  }
}

/**
 * Ensure a directory exists under root, then prove every resolved prefix is a
 * non-world/group-writable directory. Existing attacker-created 0777 dirs fail closed.
 */
export function ensureDirContained(
  rootAbs: string,
  segments: readonly string[],
): string {
  const dir = resolveContainedPath(rootAbs, segments);
  fs.mkdirSync(dir, { recursive: true, mode: 0o750 });
  for (let i = 1; i <= segments.length; i += 1) {
    const partial = resolveContainedPath(rootAbs, segments.slice(0, i), {
      mustExist: true,
    });
    assertSafeStorageDirectory(partial);
  }
  return resolveContainedPath(rootAbs, segments, { mustExist: true });
}

/**
 * Storage directories must not be group- or world-writable.
 * Deployment model does not require shared-group write on LEWO_STORAGE_ROOT.
 */
export function assertSafeStorageDirectory(dirAbs: string): void {
  let st: fs.Stats;
  try {
    st = fs.statSync(dirAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "storage directory unavailable",
    );
  }
  if (!st.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "storage path must be a directory",
    );
  }
  if ((st.mode & 0o022) !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "storage directory has unsafe writable permissions",
    );
  }
}
