import { spawnSync } from "node:child_process";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeTreeRevision } from "../decode/stages.js";
import {
  failBoundary,
  isOrchestrationBoundaryError,
} from "../storage/errors.js";
import { assertExactTreeObject } from "../workspace/git-workspace.js";
import { failCommit } from "./errors.js";
import { importVerifiedArchiveTreeIntoRepository } from "./import-tree.js";

const MAX_GIT_BUFFER = 32 * 1024 * 1024;

function baseTrustedGitEnv(): NodeJS.ProcessEnv {
  return {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
}

function runGitTrusted(
  args: readonly string[],
  options: {
    cwd: string;
    env?: NodeJS.ProcessEnv;
    input?: string | Buffer;
    /** When true (default), trim stdout/stderr. Disable for cat-file payloads. */
    trimOutput?: boolean;
  },
): {
  stdout: string;
  stderr: string;
  status: number | null;
  error: Error | undefined;
} {
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", ...args],
    {
      cwd: options.cwd,
      env: { ...baseTrustedGitEnv(), ...options.env },
      input: options.input,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  const trim = options.trimOutput !== false;
  const stdoutRaw = result.stdout ?? "";
  const stderrRaw = result.stderr ?? "";
  return {
    stdout: trim ? stdoutRaw.trim() : stdoutRaw,
    stderr: trim ? stderrRaw.trim() : stderrRaw,
    status: result.status,
    error: result.error,
  };
}

/**
 * Read the commit OID currently pointed to by a fully-qualified ref.
 * Returns null when the ref is missing.
 */
export function readRefCommit(
  repositoryRoot: string,
  ref: string,
): string | null {
  const result = spawnSync(
    "git",
    [
      "-c",
      "core.hooksPath=/dev/null",
      "rev-parse",
      "--verify",
      "--quiet",
      `${ref}^{commit}`,
    ],
    {
      cwd: repositoryRoot,
      env: baseTrustedGitEnv(),
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error) {
    failBoundary(
      "orchestration_invariant_failed",
      "git_rev_parse_ref_invocation_failed",
    );
  }
  if (result.status !== 0) {
    return null;
  }
  const oid = (result.stdout ?? "").trim();
  if (!/^[0-9a-f]{40}$|^[0-9a-f]{64}$/.test(oid)) {
    failBoundary(
      "orchestration_invariant_failed",
      "git_rev_parse_ref_returned_non_commit_oid",
    );
  }
  return oid;
}

export interface CreateCommitTreeObjectInput {
  repositoryRoot: string;
  tree: TreeRevision;
  parent: string;
  message: string;
  authorName: string;
  authorEmail: string;
  committerName: string;
  committerEmail: string;
  /** Deterministic Unix seconds from Workflow; never Date.now(). */
  timestampUnixSeconds: number;
}

/**
 * Create a commit object via `git commit-tree` with fixed +0000 timezone.
 * Returns the new commit OID. Ambient aliases/hooks disabled.
 */
export function createCommitTreeObject(
  input: CreateCommitTreeObjectInput,
): string {
  const tree = decodeTreeRevision(input.tree);
  if (!Number.isSafeInteger(input.timestampUnixSeconds) || input.timestampUnixSeconds < 0) {
    failCommit(
      "orchestration_invariant_failed",
      "commit timestamp must be a non-negative Unix seconds integer",
    );
  }
  const date = `@${input.timestampUnixSeconds} +0000`;
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "commit-tree", tree, "-p", input.parent],
    {
      cwd: input.repositoryRoot,
      env: {
        ...baseTrustedGitEnv(),
        GIT_AUTHOR_NAME: input.authorName,
        GIT_AUTHOR_EMAIL: input.authorEmail,
        GIT_AUTHOR_DATE: date,
        GIT_COMMITTER_NAME: input.committerName,
        GIT_COMMITTER_EMAIL: input.committerEmail,
        GIT_COMMITTER_DATE: date,
      },
      input: input.message,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error || result.status !== 0) {
    failCommit(
      "commit_failed_technical",
      "git_commit_tree_failed",
    );
  }
  const oid = (result.stdout ?? "").trim();
  if (!/^[0-9a-f]{40}$|^[0-9a-f]{64}$/.test(oid)) {
    failCommit(
      "commit_failed_technical",
      "git_commit_tree_returned_non_commit_oid",
    );
  }
  return oid;
}

export interface UpdateRefCasInput {
  repositoryRoot: string;
  ref: string;
  newCommit: string;
  expectedOldCommit: string;
}

/**
 * Compare-and-swap ref update: `git update-ref <ref> <new> <old>`.
 *
 * On failure, classify from trusted state (reread exact configured ref):
 * - current ref != expected old → commit_ref_conflict
 * - otherwise → commit_failed_technical
 *
 * Stable C-locale stderr may be used as an additional diagnostic signal, but
 * a localized host must never change stale-ref classification.
 */
export function updateRefCas(input: UpdateRefCasInput): void {
  const result = runGitTrusted(
    ["update-ref", input.ref, input.newCommit, input.expectedOldCommit],
    { cwd: input.repositoryRoot },
  );
  if (result.error) {
    failCommit(
      "commit_failed_technical",
      "git_update_ref_invocation_failed",
    );
  }
  if (result.status === 0) {
    return;
  }

  const current = readRefCommit(input.repositoryRoot, input.ref);
  if (current !== input.expectedOldCommit) {
    failCommit(
      "commit_ref_conflict",
      "git update-ref CAS rejected: target ref does not match expected old commit",
    );
  }
  failCommit(
    "commit_failed_technical",
    "git_update_ref_failed",
  );
}

export interface CommitMetadata {
  tree: string;
  parents: string[];
  message: string;
  author: string;
  committer: string;
}

/**
 * Parse `git cat-file -p <commit>` into structured commit metadata.
 */
export function readCommitMetadata(
  repositoryRoot: string,
  commitOid: string,
): CommitMetadata {
  const result = runGitTrusted(["cat-file", "-p", commitOid], {
    cwd: repositoryRoot,
    trimOutput: false,
  });
  if (result.error || result.status !== 0) {
    failCommit(
      "commit_failed_technical",
      "git_cat_file_commit_failed",
    );
  }
  // Preserve message bytes exactly (including trailing newlines) for recovery CAS.
  const raw = result.stdout;
  const headerEnd = raw.indexOf("\n\n");
  const header = headerEnd === -1 ? raw : raw.slice(0, headerEnd);
  const message = headerEnd === -1 ? "" : raw.slice(headerEnd + 2);

  let tree: string | undefined;
  const parents: string[] = [];
  let author: string | undefined;
  let committer: string | undefined;

  for (const line of header.split("\n")) {
    if (line.startsWith("tree ")) {
      tree = line.slice("tree ".length).trim();
    } else if (line.startsWith("parent ")) {
      parents.push(line.slice("parent ".length).trim());
    } else if (line.startsWith("author ")) {
      author = line.slice("author ".length);
    } else if (line.startsWith("committer ")) {
      committer = line.slice("committer ".length);
    }
  }

  if (
    tree === undefined ||
    author === undefined ||
    committer === undefined ||
    !/^[0-9a-f]{40}$|^[0-9a-f]{64}$/.test(tree)
  ) {
    failCommit(
      "commit_failed_technical",
      "git_cat_file_commit_metadata_malformed",
    );
  }

  return { tree, parents, message, author, committer };
}

export interface EnsureTreeInRepositoryInput {
  repositoryRoot: string;
  acceptedRevision: TreeRevision;
  archiveBytes: Uint8Array;
}

/**
 * Ensure acceptedRevision exists as an exact tree object in the repository.
 * Tries local ODB first; otherwise imports from the verified snapshot archive.
 */
export function ensureTreeInRepository(
  input: EnsureTreeInRepositoryInput,
): TreeRevision {
  const accepted = decodeTreeRevision(input.acceptedRevision);
  try {
    assertExactTreeObject({
      repositoryRoot: input.repositoryRoot,
      treeRevision: accepted,
    });
    return accepted;
  } catch (error) {
    if (!isOrchestrationBoundaryError(error)) {
      throw error;
    }
  }

  try {
    return importVerifiedArchiveTreeIntoRepository({
      repositoryRoot: input.repositoryRoot,
      archiveBytes: input.archiveBytes,
      expectedTreeRevision: accepted,
    });
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      failCommit(
        "commit_tree_unavailable",
        "accepted TreeRevision unavailable in repository",
      );
    }
    throw error;
  }
}
