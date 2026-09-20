import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { failBoundary } from "../storage/errors.js";

export interface ParsedTarEntry {
  /** POSIX-style relative path (no leading slash). */
  relPath: string;
  kind: "file" | "symlink" | "dir";
  /** Git file mode: 100644 | 100755 | 120000 (dirs are structural only). */
  gitMode: number;
  content: Uint8Array;
}

/**
 * Remeasure TreeRevision from an immutable git-archive tar using an isolated
 * temporary object database. Reconstructs Git tree identity from archive
 * entries (blob + mode + path) — does not depend on lossy host filesystem
 * extraction for tree identity.
 */
export function observeTreeRevisionFromGitArchiveTar(
  archiveBytes: Uint8Array,
): TreeRevision {
  const tmpRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "lewo-reviewer-odb-"),
  );
  const gitDir = path.join(tmpRoot, "odb.git");
  try {
    runGit(["init", "--bare", gitDir], tmpRoot);
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      GIT_DIR: gitDir,
      GIT_CONFIG_NOSYSTEM: "1",
      GIT_CONFIG_GLOBAL: "/dev/null",
      GIT_CONFIG_SYSTEM: "/dev/null",
    };
    return decodeTreeRevision(
      writeGitTreeFromArchiveBytes(archiveBytes, { cwd: tmpRoot, env }),
    );
  } finally {
    try {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    } catch {
      // best-effort cleanup
    }
  }
}

/**
 * Parse a git-archive tar and write blob/tree objects into the Git ODB selected
 * by `env` (typically GIT_DIR). Content-addressed object writes only — does not
 * extract paths onto a worktree.
 */
export function writeGitTreeFromArchiveBytes(
  archiveBytes: Uint8Array,
  options: { cwd: string; env: NodeJS.ProcessEnv },
): string {
  const entries = parseGitArchiveTar(archiveBytes);
  return buildGitTreeFromEntries(entries, options.cwd, options.env);
}

/**
 * Materialize archive bytes into an isolated read-only directory for the
 * reviewer subject view. Paths are confined; symlink entries that escape are
 * rejected. Destination must not already exist (exclusive fail-closed).
 */
export function materializeReviewSnapshotTree(input: {
  archiveBytes: Uint8Array;
  destinationAbs: string;
}): void {
  if (fs.existsSync(input.destinationAbs)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer snapshot materialization destination already exists",
    );
  }
  // Exclusive create: never merge into a pre-existing directory.
  try {
    fs.mkdirSync(input.destinationAbs, { recursive: false, mode: 0o700 });
  } catch (error) {
    const code =
      error !== null && typeof error === "object" && "code" in error
        ? String((error as { code: unknown }).code)
        : "";
    if (code === "EEXIST") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer snapshot materialization destination already exists",
      );
    }
    // Parent may be missing — create parents then exclusive leaf.
    fs.mkdirSync(path.dirname(input.destinationAbs), {
      recursive: true,
      mode: 0o700,
    });
    try {
      fs.mkdirSync(input.destinationAbs, { recursive: false, mode: 0o700 });
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer snapshot materialization destination create failed",
      );
    }
  }
  extractTarSafely(input.archiveBytes, input.destinationAbs);
  chmodTreeReadOnly(input.destinationAbs);
}

/**
 * Seal materialized subject tree without following or chmod'ing symlinks.
 * Symlink inode permissions are not a portable control; chmod may operate on
 * the target (including `.` / subject root via a cyclic link).
 *
 * Modes after seal:
 * - regular file 100644 → non-executable read-only (0444)
 * - regular file 100755 → executable read-only (0555)
 * - symlink 120000 → left untouched (no chmod, no follow)
 * - directories → 0555
 */
function chmodTreeReadOnly(rootAbs: string): void {
  const stack = [rootAbs];
  while (stack.length > 0) {
    const current = stack.pop()!;
    let st: fs.Stats;
    try {
      st = fs.lstatSync(current);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer snapshot materialization became unreadable",
      );
    }
    if (st.isSymbolicLink()) {
      // Identify via lstat only — never chmod or follow.
      continue;
    }
    if (st.isDirectory()) {
      fs.chmodSync(current, 0o555);
      for (const name of fs.readdirSync(current)) {
        stack.push(path.join(current, name));
      }
      continue;
    }
    if (st.isFile()) {
      // Preserve Git-significant executable bit.
      const exec = (st.mode & 0o111) !== 0;
      fs.chmodSync(current, exec ? 0o555 : 0o444);
    }
  }
}

export function parseGitArchiveTar(bytes: Uint8Array): ParsedTarEntry[] {
  const entries: ParsedTarEntry[] = [];
  let offset = 0;
  while (offset + 512 <= bytes.length) {
    const header = bytes.subarray(offset, offset + 512);
    offset += 512;
    if (isZeroBlock(header)) {
      continue;
    }
    const name = readTarString(header, 0, 100);
    const prefix = readTarString(header, 345, 155);
    const size = parseOctal(readTarString(header, 124, 12));
    const mode = parseOctal(readTarString(header, 100, 8));
    const typeFlag = header[156] ?? 0;
    const linkName = readTarString(header, 157, 100);
    const rawPath = prefix.length > 0 ? `${prefix}/${name}` : name;
    if (rawPath.length === 0) {
      offset += paddedSize(size);
      continue;
    }
    const relPath = normalizeArchiveRelPath(rawPath);

    if (typeFlag === 53 /* '5' directory */) {
      entries.push({
        relPath: relPath.replace(/\/$/, ""),
        kind: "dir",
        gitMode: 0,
        content: new Uint8Array(),
      });
      offset += paddedSize(size);
      continue;
    }

    if (typeFlag === 50 /* '2' symlink */) {
      assertSafeSymlinkTargetText(linkName);
      entries.push({
        relPath,
        kind: "symlink",
        gitMode: 0o120000,
        content: new TextEncoder().encode(linkName),
      });
      offset += paddedSize(size);
      continue;
    }

    if (
      typeFlag !== 0 &&
      typeFlag !== 48 /* '0' */ &&
      typeFlag !== 55 /* '7' contiguous */
    ) {
      offset += paddedSize(size);
      continue;
    }

    const fileBytes = bytes.subarray(offset, offset + size);
    offset += paddedSize(size);
    const executable = (mode & 0o111) !== 0;
    entries.push({
      relPath,
      kind: "file",
      gitMode: executable ? 0o100755 : 0o100644,
      content: fileBytes.slice(),
    });
  }
  return entries;
}

/**
 * Build a Git tree OID from parsed archive entries via hash-object / mktree.
 * Host umask and filesystem symlink following cannot alter tree identity.
 */
type TreeNode =
  | { kind: "file"; gitMode: number; content: Uint8Array }
  | { kind: "symlink"; content: Uint8Array }
  | { kind: "dir"; children: Map<string, TreeNode> };

function buildGitTreeFromEntries(
  entries: readonly ParsedTarEntry[],
  cwd: string,
  env: NodeJS.ProcessEnv,
): string {
  const root: TreeNode = { kind: "dir", children: new Map() };

  for (const entry of entries) {
    if (entry.kind === "dir") {
      ensureDirNode(root, entry.relPath.split("/").filter(Boolean));
      continue;
    }
    const parts = entry.relPath.split("/").filter(Boolean);
    if (parts.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive entry path empty",
      );
    }
    const fileName = parts[parts.length - 1]!;
    const parent = ensureDirNode(root, parts.slice(0, -1));
    if (parent.children.has(fileName)) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive path conflict",
      );
    }
    if (entry.kind === "symlink") {
      parent.children.set(fileName, {
        kind: "symlink",
        content: entry.content,
      });
    } else {
      parent.children.set(fileName, {
        kind: "file",
        gitMode: entry.gitMode,
        content: entry.content,
      });
    }
  }

  return writeTreeNode(root, cwd, env);
}

function ensureDirNode(
  root: TreeNode,
  parts: readonly string[],
): Extract<TreeNode, { kind: "dir" }> {
  if (root.kind !== "dir") {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive path conflict",
    );
  }
  let current = root;
  for (const part of parts) {
    let next = current.children.get(part);
    if (next === undefined) {
      next = { kind: "dir", children: new Map() };
      current.children.set(part, next);
    } else if (next.kind !== "dir") {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive path conflict",
      );
    }
    current = next;
  }
  return current;
}

function writeTreeNode(
  node: TreeNode,
  cwd: string,
  env: NodeJS.ProcessEnv,
): string {
  if (node.kind === "file" || node.kind === "symlink") {
    return hashObject(node.content, cwd, env);
  }
  const lines: string[] = [];
  const names = [...node.children.keys()].sort((a, b) =>
    a < b ? -1 : a > b ? 1 : 0,
  );
  for (const name of names) {
    const child = node.children.get(name)!;
    const oid = writeTreeNode(child, cwd, env);
    if (child.kind === "dir") {
      lines.push(`040000 tree ${oid}\t${name}`);
    } else if (child.kind === "symlink") {
      lines.push(`120000 blob ${oid}\t${name}`);
    } else {
      const mode = child.gitMode === 0o100755 ? "100755" : "100644";
      lines.push(`${mode} blob ${oid}\t${name}`);
    }
  }
  return mktree(lines.join("\n") + (lines.length > 0 ? "\n" : ""), cwd, env);
}

function hashObject(
  content: Uint8Array,
  cwd: string,
  env: NodeJS.ProcessEnv,
): string {
  const result = spawnSync("git", ["hash-object", "-w", "--stdin"], {
    cwd,
    env,
    input: Buffer.from(content),
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer isolated git hash-object failed",
    );
  }
  return (result.stdout ?? "").trim();
}

function mktree(
  treeLines: string,
  cwd: string,
  env: NodeJS.ProcessEnv,
): string {
  const result = spawnSync("git", ["mktree"], {
    cwd,
    env,
    input: treeLines,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer isolated git mktree failed",
    );
  }
  return (result.stdout ?? "").trim();
}

/**
 * Minimal ustar extractor that refuses path escape and does not follow
 * existing symlinks when creating parents/files. Symlink targets are
 * lexically confined to the destination root.
 */
export function extractTarSafely(bytes: Uint8Array, destinationAbs: string): void {
  const rootReal = fs.realpathSync(destinationAbs);
  let offset = 0;
  while (offset + 512 <= bytes.length) {
    const header = bytes.subarray(offset, offset + 512);
    offset += 512;
    if (isZeroBlock(header)) {
      continue;
    }
    const name = readTarString(header, 0, 100);
    const prefix = readTarString(header, 345, 155);
    const size = parseOctal(readTarString(header, 124, 12));
    const mode = parseOctal(readTarString(header, 100, 8));
    const typeFlag = header[156] ?? 0;
    const linkName = readTarString(header, 157, 100);
    const rawPath = prefix.length > 0 ? `${prefix}/${name}` : name;
    if (rawPath.length === 0) {
      skipPayload(size);
      continue;
    }
    const normalized = normalizeArchivePath(rawPath);
    const targetAbs = path.resolve(rootReal, normalized);
    if (!isInsideRoot(targetAbs, rootReal)) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive path escapes materialization root",
      );
    }

    if (typeFlag === 53 /* '5' directory */) {
      ensureDirNoFollow(targetAbs, rootReal);
      skipPayload(size);
      continue;
    }

    if (typeFlag === 50 /* '2' symlink */) {
      ensureParentDirNoFollow(targetAbs, rootReal);
      assertSymlinkTargetContained(targetAbs, linkName, rootReal);
      // Fail closed on cyclic directory symlinks that resolve to the subject
      // root (or any ancestor): chmodTreeReadOnly must never be able to reach
      // the root through a symlink path, and reviewers must not traverse `.`.
      const resolvedTarget = path.resolve(path.dirname(targetAbs), linkName);
      if (resolvedTarget === rootReal) {
        failBoundary(
          "orchestration_invariant_failed",
          "snapshot archive symlink to subject root rejected",
        );
      }
      try {
        fs.symlinkSync(linkName, targetAbs);
      } catch {
        failBoundary(
          "orchestration_invariant_failed",
          "snapshot archive symlink materialization failed",
        );
      }
      skipPayload(size);
      continue;
    }

    if (
      typeFlag !== 0 &&
      typeFlag !== 48 /* '0' */ &&
      typeFlag !== 55 /* '7' contiguous */
    ) {
      skipPayload(size);
      continue;
    }

    ensureParentDirNoFollow(targetAbs, rootReal);
    const fileBytes = bytes.subarray(offset, offset + size);
    offset += paddedSize(size);
    const executable = (mode & 0o111) !== 0;
    const fileMode = executable ? 0o755 : 0o644;
    try {
      const fd = fs.openSync(
        targetAbs,
        fs.constants.O_WRONLY |
          fs.constants.O_CREAT |
          fs.constants.O_EXCL |
          fs.constants.O_NOFOLLOW,
        fileMode,
      );
      try {
        fs.writeFileSync(fd, fileBytes);
        fs.fchmodSync(fd, fileMode);
      } finally {
        fs.closeSync(fd);
      }
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive file materialization failed",
      );
    }
  }

  function skipPayload(size: number): void {
    offset += paddedSize(size);
  }
}

/**
 * Interpret symlink target relative to the symlink's directory, normalize
 * lexically (no host symlink following), and prove containment in root.
 */
export function assertSymlinkTargetContained(
  linkAbs: string,
  linkName: string,
  rootReal: string,
): void {
  assertSafeSymlinkTargetText(linkName);
  const linkDir = path.dirname(linkAbs);
  const resolved = path.resolve(linkDir, linkName);
  if (!isInsideRoot(resolved, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive symlink target escapes materialization root",
    );
  }
}

export function assertSafeSymlinkTargetText(linkName: string): void {
  if (linkName.length === 0 || linkName.includes("\0")) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive symlink target rejected",
    );
  }
  if (
    linkName.startsWith("/") ||
    linkName.startsWith("\\") ||
    /^[A-Za-z]:[\\/]/.test(linkName)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive symlink target rejected",
    );
  }
}

function ensureParentDirNoFollow(fileAbs: string, rootReal: string): void {
  ensureDirNoFollow(path.dirname(fileAbs), rootReal);
}

function ensureDirNoFollow(dirAbs: string, rootReal: string): void {
  if (!isInsideRoot(dirAbs, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive directory escapes materialization root",
    );
  }
  if (dirAbs === rootReal) {
    return;
  }
  ensureDirNoFollow(path.dirname(dirAbs), rootReal);
  try {
    const st = fs.lstatSync(dirAbs);
    if (st.isSymbolicLink()) {
      failBoundary(
        "orchestration_invariant_failed",
        "refusing to write through archive/materialization symlink",
      );
    }
    if (!st.isDirectory()) {
      failBoundary(
        "orchestration_invariant_failed",
        "snapshot archive path conflict",
      );
    }
    return;
  } catch {
    // missing — create
  }
  try {
    fs.mkdirSync(dirAbs, { mode: 0o755 });
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive directory create failed",
    );
  }
}

function normalizeArchiveRelPath(raw: string): string {
  const replaced = raw.replaceAll("\\", "/");
  if (
    replaced.startsWith("/") ||
    replaced.includes("\0") ||
    replaced.split("/").some((part) => part === "..")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive path rejected",
    );
  }
  return replaced
    .split("/")
    .filter((part) => part.length > 0 && part !== ".")
    .join("/");
}

function normalizeArchivePath(raw: string): string {
  return normalizeArchiveRelPath(raw).split("/").join(path.sep);
}

function isInsideRoot(candidateAbs: string, rootReal: string): boolean {
  const rootPrefix = rootReal.endsWith(path.sep)
    ? rootReal
    : `${rootReal}${path.sep}`;
  return candidateAbs === rootReal || candidateAbs.startsWith(rootPrefix);
}

function isZeroBlock(block: Uint8Array): boolean {
  for (let i = 0; i < block.length; i += 1) {
    if (block[i] !== 0) {
      return false;
    }
  }
  return true;
}

function readTarString(
  header: Uint8Array,
  start: number,
  length: number,
): string {
  const slice = header.subarray(start, start + length);
  let end = slice.length;
  for (let i = 0; i < slice.length; i += 1) {
    if (slice[i] === 0) {
      end = i;
      break;
    }
  }
  return new TextDecoder().decode(slice.subarray(0, end)).trim();
}

function parseOctal(raw: string): number {
  const trimmed = raw.replace(/\0/g, "").trim();
  if (trimmed.length === 0) {
    return 0;
  }
  const value = Number.parseInt(trimmed, 8);
  if (!Number.isSafeInteger(value) || value < 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive size field invalid",
    );
  }
  return value;
}

function paddedSize(size: number): number {
  return Math.ceil(size / 512) * 512;
}

function runGit(
  args: string[],
  cwd: string,
  env?: NodeJS.ProcessEnv,
): string {
  const result = spawnSync("git", args, {
    cwd,
    env,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer isolated git plumbing failed",
    );
  }
  return (result.stdout ?? "").trim();
}
