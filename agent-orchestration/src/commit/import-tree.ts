import { spawnSync } from "node:child_process";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeTreeRevision } from "../decode/stages.js";
import {
  observeTreeRevisionFromGitArchiveTar,
  writeGitTreeFromArchiveBytes,
} from "../reviewer/snapshot-observe.js";
import {
  failBoundary,
  isOrchestrationBoundaryError,
} from "../storage/errors.js";
import { assertExactTreeObject } from "../workspace/git-workspace.js";
import { failCommit } from "./errors.js";

const MAX_GIT_BUFFER = 32 * 1024 * 1024;

function trustedGitEnv(gitDir: string): NodeJS.ProcessEnv {
  return {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    LANG: process.env.LANG ?? "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_DIR: gitDir,
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
}

function resolveAbsoluteGitDir(repositoryRoot: string): string {
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "rev-parse", "--path-format=absolute", "--git-dir"],
    {
      cwd: repositoryRoot,
      env: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        LANG: process.env.LANG ?? "C",
        GIT_TERMINAL_PROMPT: "0",
        GIT_CONFIG_NOSYSTEM: "1",
        GIT_CONFIG_GLOBAL: "/dev/null",
        GIT_CONFIG_SYSTEM: "/dev/null",
      },
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "git_rev_parse_git_dir_failed",
    );
  }
  const gitDir = (result.stdout ?? "").trim();
  if (gitDir.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "git_rev_parse_git_dir_empty",
    );
  }
  return gitDir;
}

function tryAssertExactTreeObject(input: {
  repositoryRoot: string;
  treeRevision: TreeRevision;
}): boolean {
  try {
    assertExactTreeObject(input);
    return true;
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      return false;
    }
    throw error;
  }
}

/**
 * Ensure the exact expected TreeRevision exists in the configured repository
 * object database, importing from a verified git-archive tar when needed.
 *
 * Content-addressed object writes only — never extracts the archive as a
 * commit subject worktree.
 */
export function importVerifiedArchiveTreeIntoRepository(input: {
  repositoryRoot: string;
  archiveBytes: Uint8Array;
  expectedTreeRevision: TreeRevision;
}): TreeRevision {
  const expected = decodeTreeRevision(input.expectedTreeRevision);

  let observed: TreeRevision;
  try {
    observed = observeTreeRevisionFromGitArchiveTar(input.archiveBytes);
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      failCommit(
        "commit_tree_unavailable",
        "accepted snapshot archive could not be observed as a TreeRevision",
      );
    }
    throw error;
  }
  if (observed !== expected) {
    failCommit(
      "review_revision_mismatch",
      "snapshot archive TreeRevision does not match expected acceptedRevision",
    );
  }

  if (
    tryAssertExactTreeObject({
      repositoryRoot: input.repositoryRoot,
      treeRevision: expected,
    })
  ) {
    return expected;
  }

  const gitDir = resolveAbsoluteGitDir(input.repositoryRoot);
  const env = trustedGitEnv(gitDir);
  let written: string;
  try {
    written = writeGitTreeFromArchiveBytes(input.archiveBytes, {
      cwd: input.repositoryRoot,
      env,
    });
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      failCommit(
        "commit_tree_unavailable",
        "accepted TreeRevision could not be imported into repository odb",
      );
    }
    throw error;
  }

  const imported = decodeTreeRevision(written);
  if (imported !== expected) {
    failCommit(
      "commit_tree_unavailable",
      "imported TreeRevision does not match expected acceptedRevision",
    );
  }

  if (
    !tryAssertExactTreeObject({
      repositoryRoot: input.repositoryRoot,
      treeRevision: expected,
    })
  ) {
    failCommit(
      "commit_tree_unavailable",
      "accepted TreeRevision unavailable in repository after import",
    );
  }

  return expected;
}
