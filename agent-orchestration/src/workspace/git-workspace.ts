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
 * Trusted TreeRevision = immutable Git tree of actual committable workspace
 * contents (tracked edits, deletions, new unignored files) via a temporary
 * GIT_INDEX_FILE. Does not modify the real workspace index.
 */
export function measureTrustedTreeRevision(
  worktreePath: string,
): TreeRevision {
  const tmpIndex = path.join(
    os.tmpdir(),
    `lewo-git-index-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2)}`,
  );
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    GIT_INDEX_FILE: tmpIndex,
  };
  try {
    // Seed temporary index from HEAD tree without touching the real index.
    runGit(["read-tree", "HEAD"], { cwd: worktreePath, env });
    runGit(["add", "-A"], { cwd: worktreePath, env });
    const tree = runGit(["write-tree"], { cwd: worktreePath, env });
    return decodeTreeRevision(tree);
  } finally {
    try {
      if (fs.existsSync(tmpIndex)) {
        fs.unlinkSync(tmpIndex);
      }
    } catch {
      // ignore
    }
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
 */
export function archiveTreeRevisionBytes(input: {
  repositoryRoot: string;
  treeRevision: TreeRevision;
}): Uint8Array {
  assertExactTreeObject(input);
  const treeRevision = decodeTreeRevision(input.treeRevision);

  const result = spawnSync(
    "git",
    [
      "archive",
      "--format=tar",
      "--mtime=1970-01-01T00:00:00Z",
      treeRevision,
    ],
    {
      cwd: input.repositoryRoot,
      encoding: "buffer",
      maxBuffer: 64 * 1024 * 1024,
    },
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
