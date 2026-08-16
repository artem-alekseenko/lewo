/**
 * Segment-level repo-relative path safety for validation gate grammars.
 * Rejects absolute paths, empty/`.`/`..` segments, NUL/newline.
 * Does not follow symlinks — execution-time containment does.
 */

import path from "node:path";

export function isSafeRepoRelativePath(
  relativePath: string,
  options: { requireScriptsPrefix?: boolean; singleSegment?: boolean } = {},
): boolean {
  if (
    relativePath.length === 0 ||
    relativePath.includes("\0") ||
    relativePath.includes("\n") ||
    relativePath.includes("\r") ||
    path.isAbsolute(relativePath) ||
    relativePath.startsWith("/") ||
    relativePath.startsWith("\\")
  ) {
    return false;
  }
  const normalized = relativePath.replace(/\\/g, "/");
  if (normalized !== path.posix.normalize(normalized)) {
    // path.posix.normalize collapses `.` / `..` — disagreement means traversal.
    return false;
  }
  if (
    normalized.startsWith("../") ||
    normalized === ".." ||
    normalized.includes("/../") ||
    normalized.endsWith("/..") ||
    normalized.includes("/./") ||
    normalized.startsWith("./") ||
    normalized === "."
  ) {
    return false;
  }
  const segments = normalized.split("/");
  if (segments.length === 0) {
    return false;
  }
  if (options.singleSegment === true && segments.length !== 1) {
    return false;
  }
  for (const segment of segments) {
    if (
      segment.length === 0 ||
      segment === "." ||
      segment === ".." ||
      !/^[A-Za-z0-9._-]+$/.test(segment)
    ) {
      return false;
    }
  }
  if (options.requireScriptsPrefix === true) {
    if (segments[0] !== "scripts") {
      return false;
    }
  }
  return true;
}
