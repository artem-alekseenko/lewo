import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { failBoundary } from "../storage/errors.js";

function runGit(
  args: readonly string[],
  options: { cwd?: string; env?: NodeJS.ProcessEnv } = {},
): string {
  const result = spawnSync("git", args, {
    cwd: options.cwd,
    env: options.env,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
  });
  if (result.error) {
    failBoundary(
      "orchestration_invariant_failed",
      `git_invocation_failed:${args[0] ?? "unknown"}`,
    );
  }
  if (result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `git_command_failed:${args[0] ?? "unknown"}`,
    );
  }
  return (result.stdout ?? "").trim();
}

export function verifyCommitExists(
  repositoryRoot: string,
  revision: string,
): string {
  const resolved = runGit(
    ["rev-parse", "--verify", `${revision}^{commit}`],
    { cwd: repositoryRoot },
  );
  if (!/^[0-9a-f]{40}$|^[0-9a-f]{64}$/.test(resolved)) {
    failBoundary(
      "orchestration_invariant_failed",
      "baseRevision is not a full Git commit id",
    );
  }
  return resolved;
}

export function createDetachedWorktree(input: {
  repositoryRoot: string;
  worktreePath: string;
  baseRevision: string;
}): void {
  const commit = verifyCommitExists(input.repositoryRoot, input.baseRevision);
  if (fs.existsSync(input.worktreePath)) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path already exists",
    );
  }
  fs.mkdirSync(path.dirname(input.worktreePath), {
    recursive: true,
    mode: 0o750,
  });
  runGit(
    ["worktree", "add", "--detach", input.worktreePath, commit],
    { cwd: input.repositoryRoot },
  );
}

/**
 * Prove path is a Git worktree belonging to the configured repository.
 * Authority is the configured repositoryRoot — never derived from the worktree
 * as the sole repository selector.
 *
 * Does NOT require the worktree to still have the original HEAD content (dirty
 * workspaces remain cleanup-eligible). Optionally checks detached HEAD + exact
 * commit when `expectedHeadCommit` is provided (prepareWorkspace recovery).
 */
export function assertWorktreeOwnedByConfiguredRepository(input: {
  repositoryRoot: string;
  worktreePath: string;
  expectedHeadCommit?: string;
}): void {
  if (!fs.existsSync(input.worktreePath)) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace worktree path missing",
    );
  }
  let worktreeReal: string;
  let repoReal: string;
  try {
    worktreeReal = fs.realpathSync(input.worktreePath);
    repoReal = fs.realpathSync(input.repositoryRoot);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace worktree path unavailable",
    );
  }
  if (!fs.statSync(worktreeReal).isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace worktree path is not a directory",
    );
  }

  // Ownership proof: compare git-common-dir of worktree against configured repo.
  // Repository authority remains configuredRepositoryRoot (not worktree-selected).
  const worktreeCommon = runGit(
    ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    { cwd: worktreeReal },
  );
  const repoCommon = runGit(
    ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    { cwd: repoReal },
  );
  let worktreeCommonReal: string;
  let repoCommonReal: string;
  try {
    worktreeCommonReal = fs.realpathSync(worktreeCommon);
    repoCommonReal = fs.realpathSync(repoCommon);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "unable to resolve git common dir",
    );
  }
  if (worktreeCommonReal !== repoCommonReal) {
    failBoundary(
      "orchestration_invariant_failed",
      "worktree is not owned by configured repository",
    );
  }

  if (input.expectedHeadCommit === undefined) {
    return;
  }

  // Detached HEAD required for prepareWorkspace reuse.
  const symbolic = spawnSync("git", ["symbolic-ref", "-q", "HEAD"], {
    cwd: worktreeReal,
    encoding: "utf8",
  });
  if (symbolic.status === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "worktree HEAD is not detached",
    );
  }

  const head = runGit(["rev-parse", "HEAD"], { cwd: worktreeReal });
  if (head !== input.expectedHeadCommit) {
    failBoundary(
      "orchestration_invariant_failed",
      "worktree HEAD does not match expected baseRevision",
    );
  }
}

/**
 * Prove an existing path is a detached worktree of the configured repository
 * at the exact expected HEAD commit. Fail closed on any mismatch.
 */
export function assertOwnedDetachedWorktree(input: {
  repositoryRoot: string;
  worktreePath: string;
  expectedHeadCommit: string;
}): void {
  assertWorktreeOwnedByConfiguredRepository({
    repositoryRoot: input.repositoryRoot,
    worktreePath: input.worktreePath,
    expectedHeadCommit: input.expectedHeadCommit,
  });
}

/**
 * Resolve the configured repository's common object directory for use as a
 * read-only alternate. Never inherits ambient caller-controlled alternates.
 */
function resolveTrustedObjectsDirectory(worktreePath: string): string {
  const common = runGit(
    ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    { cwd: worktreePath },
  );
  let objectsAbs: string;
  try {
    objectsAbs = fs.realpathSync(path.join(common, "objects"));
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "trusted git object directory unavailable",
    );
  }
  if (!fs.statSync(objectsAbs).isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "trusted git object directory unavailable",
    );
  }
  return objectsAbs;
}

interface PrivateGitMeasureSession {
  readonly env: NodeJS.ProcessEnv;
  readonly cleanup: () => void;
}

/**
 * Ephemeral private Git index + object DB for trusted TreeRevision measurement.
 *
 * New blob/tree objects from `git add` / `git write-tree` land only in the
 * private object directory. The common repository object DB is attached as a
 * read-only alternate (HEAD / base trees) and is not mutated by measurement.
 */
function openPrivateGitMeasureSession(
  worktreePath: string,
): PrivateGitMeasureSession {
  const tmpRoot = fs.mkdtempSync(
    path.join(os.tmpdir(), "lewo-git-measure-"),
  );
  const tmpIndex = path.join(tmpRoot, "index");
  const tmpObjects = path.join(tmpRoot, "objects");
  fs.mkdirSync(tmpObjects, { recursive: true, mode: 0o700 });

  const trustedObjects = resolveTrustedObjectsDirectory(worktreePath);

  // Strip ambient Git object/index overrides — only trusted alternates.
  const env: NodeJS.ProcessEnv = { ...process.env };
  delete env.GIT_INDEX_FILE;
  delete env.GIT_OBJECT_DIRECTORY;
  delete env.GIT_ALTERNATE_OBJECT_DIRECTORIES;
  env.GIT_INDEX_FILE = tmpIndex;
  env.GIT_OBJECT_DIRECTORY = tmpObjects;
  env.GIT_ALTERNATE_OBJECT_DIRECTORIES = trustedObjects;

  return {
    env,
    cleanup: () => {
      try {
        fs.rmSync(tmpRoot, { recursive: true, force: true });
      } catch {
        // Best-effort cleanup of ephemeral measurement storage.
      }
    },
  };
}

function writeTreeFromWorktree(
  worktreePath: string,
  env: NodeJS.ProcessEnv,
): TreeRevision {
  // Seed temporary index from HEAD tree without touching the real index.
  runGit(["read-tree", "HEAD"], { cwd: worktreePath, env });
  runGit(["add", "-A"], { cwd: worktreePath, env });
  const tree = runGit(["write-tree"], { cwd: worktreePath, env });
  return decodeTreeRevision(tree);
}

/**
 * Trusted TreeRevision = immutable Git tree of actual committable workspace
 * contents (tracked edits, deletions, new unignored files).
 *
 * Uses a temporary GIT_INDEX_FILE and a private GIT_OBJECT_DIRECTORY with the
 * common repository objects as read-only alternates. Does not modify the real
 * workspace index and does not write measurement blob/tree objects into the
 * common repository object database.
 */
export function measureTrustedTreeRevision(
  worktreePath: string,
): TreeRevision {
  const session = openPrivateGitMeasureSession(worktreePath);
  try {
    return writeTreeFromWorktree(worktreePath, session.env);
  } finally {
    session.cleanup();
  }
}

/**
 * Re-measure the current worktree under a private object DB, prove it still
 * matches `expectedTreeRevision`, and produce a deterministic tar archive
 * while the temporary tree object remains available.
 *
 * Removes the prepareReviewSnapshot assumption that a previously measured tree
 * object was persisted into the common repository object DB. If the mutable
 * workspace changed since the trusted measurement, fail closed.
 */
export function measureAndArchiveWorktreeTree(input: {
  worktreePath: string;
  expectedTreeRevision: TreeRevision;
}): Uint8Array {
  const expected = decodeTreeRevision(input.expectedTreeRevision);
  const session = openPrivateGitMeasureSession(input.worktreePath);
  try {
    const measured = writeTreeFromWorktree(input.worktreePath, session.env);
    if (measured !== expected) {
      failBoundary(
        "orchestration_invariant_failed",
        "worktree TreeRevision changed between measurement and snapshot",
      );
    }
    return archiveTreeRevisionBytesWithEnv({
      worktreePath: input.worktreePath,
      treeRevision: measured,
      env: session.env,
    });
  } finally {
    session.cleanup();
  }
}

/** Observational: staged index listing (tests prove measurement did not mutate it). */
export function readRealIndexHash(worktreePath: string): string {
  const ls = spawnSync("git", ["ls-files", "-s"], {
    cwd: worktreePath,
    encoding: "utf8",
  });
  if (ls.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "unable to read workspace index",
    );
  }
  return ls.stdout ?? "";
}

/**
 * Assert TreeRevision is an exact Git tree object id (not a commit or other
 * tree-ish that merely resolves to a tree).
 */
export function assertExactTreeObject(input: {
  repositoryRoot: string;
  treeRevision: TreeRevision;
}): void {
  const treeRevision = decodeTreeRevision(input.treeRevision);
  const objectType = runGit(["cat-file", "-t", treeRevision], {
    cwd: input.repositoryRoot,
  });
  if (objectType !== "tree") {
    failBoundary(
      "orchestration_invariant_failed",
      "treeRevision is not a Git tree object",
    );
  }
  const resolved = runGit(
    ["rev-parse", "--verify", `${treeRevision}^{tree}`],
    { cwd: input.repositoryRoot },
  );
  if (resolved !== treeRevision) {
    failBoundary(
      "orchestration_invariant_failed",
      "treeRevision must equal its resolved tree object id",
    );
  }
}

/**
 * Deterministic uncompressed Git archive of an exact tree object.
 * Uses fixed mtime; avoids gzip timestamp-dependent headers.
 *
 * Requires the tree object to be resolvable in the process object store
 * (common DB, or a private measure session still open). Prefer
 * {@link measureAndArchiveWorktreeTree} when the measured tree exists only
 * in an ephemeral private object DB.
 */
export function archiveTreeRevisionBytes(input: {
  repositoryRoot: string;
  treeRevision: TreeRevision;
}): Uint8Array {
  return archiveTreeRevisionBytesWithEnv({
    worktreePath: input.repositoryRoot,
    treeRevision: input.treeRevision,
  });
}

function archiveTreeRevisionBytesWithEnv(input: {
  worktreePath: string;
  treeRevision: TreeRevision;
  env?: NodeJS.ProcessEnv;
}): Uint8Array {
  const treeRevision = decodeTreeRevision(input.treeRevision);
  const gitOpts: { cwd: string; env?: NodeJS.ProcessEnv } = {
    cwd: input.worktreePath,
  };
  if (input.env !== undefined) {
    gitOpts.env = input.env;
  }

  const objectType = runGit(["cat-file", "-t", treeRevision], gitOpts);
  if (objectType !== "tree") {
    failBoundary(
      "orchestration_invariant_failed",
      "treeRevision is not a Git tree object",
    );
  }
  const resolved = runGit(
    ["rev-parse", "--verify", `${treeRevision}^{tree}`],
    gitOpts,
  );
  if (resolved !== treeRevision) {
    failBoundary(
      "orchestration_invariant_failed",
      "treeRevision must equal its resolved tree object id",
    );
  }

  const spawnOpts: {
    cwd: string;
    env?: NodeJS.ProcessEnv;
    encoding: "buffer";
    maxBuffer: number;
  } = {
    cwd: input.worktreePath,
    encoding: "buffer",
    maxBuffer: 64 * 1024 * 1024,
  };
  if (input.env !== undefined) {
    spawnOpts.env = input.env;
  }

  const result = spawnSync(
    "git",
    [
      "archive",
      "--format=tar",
      "--mtime=1970-01-01T00:00:00Z",
      treeRevision,
    ],
    spawnOpts,
  );
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "git_archive_failed",
    );
  }
  return new Uint8Array(result.stdout as Buffer);
}

export function assertTreeRevisionAvailable(input: {
  repositoryRoot: string;
  treeRevision: TreeRevision;
}): void {
  assertExactTreeObject(input);
}

export function removeWorktree(input: {
  repositoryRoot: string;
  worktreePath: string;
}): void {
  if (!fs.existsSync(input.worktreePath)) {
    // Idempotent cleanup: already gone.
    runGit(["worktree", "prune"], { cwd: input.repositoryRoot });
    return;
  }
  runGit(["worktree", "remove", "--force", input.worktreePath], {
    cwd: input.repositoryRoot,
  });
  runGit(["worktree", "prune"], { cwd: input.repositoryRoot });
}

export function worktreeHeadCommit(worktreePath: string): string {
  return runGit(["rev-parse", "HEAD"], { cwd: worktreePath });
}
