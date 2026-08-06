import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";

export interface CommitRuntimeConfig {
  storageRoot: string;
  repositoryKey: string;
  repositoryRoot: string;
  targetRef: string;
  authorName: string;
  authorEmail: string;
  committerName: string;
  committerEmail: string;
}

/**
 * Validate a fully-qualified heads ref for trusted commit CAS.
 *
 * Policy: only `refs/heads/*` is accepted.
 * Grammar: Git's own `git check-ref-format` (argument array; no shell).
 * Rejects HEAD, tags, remotes, and any ref that fails Git's format rules.
 */
export function validateCommitTargetRef(ref: string): string {
  const trimmed = ref.trim();
  if (trimmed.length === 0 || trimmed !== ref) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_TARGET_REF must be a fully-qualified refs/heads/… ref",
    );
  }
  if (
    trimmed === "HEAD" ||
    trimmed.startsWith("refs/tags/") ||
    trimmed.startsWith("refs/remotes/") ||
    !trimmed.startsWith("refs/heads/")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_TARGET_REF must be a fully-qualified refs/heads/… ref",
    );
  }
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code < 0x20 || code === 0x7f || trimmed[i] === " ") {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_COMMIT_TARGET_REF contains whitespace or control characters",
      );
    }
  }

  const result = spawnSync("git", ["check-ref-format", trimmed], {
    encoding: "utf8",
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      LANG: "C",
      LC_ALL: "C",
      GIT_TERMINAL_PROMPT: "0",
      GIT_CONFIG_NOSYSTEM: "1",
      GIT_CONFIG_GLOBAL: "/dev/null",
      GIT_CONFIG_SYSTEM: "/dev/null",
    },
  });
  if (result.error) {
    failBoundary(
      "orchestration_invariant_failed",
      "git check-ref-format invocation failed",
    );
  }
  if (result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_TARGET_REF rejected by git check-ref-format",
    );
  }
  return trimmed;
}

/**
 * Reject Git identity values that would break commit-tree headers or inject
 * control characters into author/committer lines.
 */
export function validateGitIdentityValue(value: string, label: string): string {
  if (value.trim().length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a non-empty Git identity value`,
    );
  }
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} contains forbidden control characters`,
      );
    }
  }
  return value;
}

/**
 * Fail-closed commit worker runtime config.
 *
 * Env:
 * - LEWO_STORAGE_ROOT — absolute storage root
 * - LEWO_REPOSITORY_KEY — trusted configured repositoryKey
 * - LEWO_REPOSITORY_ROOT — absolute Git repository root for that key
 * - LEWO_COMMIT_TARGET_REF — fully-qualified refs/heads/… CAS target
 * - LEWO_COMMIT_AUTHOR_NAME / LEWO_COMMIT_AUTHOR_EMAIL — required
 * - LEWO_COMMIT_COMMITTER_NAME / LEWO_COMMIT_COMMITTER_EMAIL — optional
 *   (default to author identity)
 *
 * Errors never include absolute paths.
 */
export function loadCommitRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): CommitRuntimeConfig {
  const storageRootRaw = env.LEWO_STORAGE_ROOT?.trim();
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();
  const targetRefRaw = env.LEWO_COMMIT_TARGET_REF;
  const authorNameRaw = env.LEWO_COMMIT_AUTHOR_NAME;
  const authorEmailRaw = env.LEWO_COMMIT_AUTHOR_EMAIL;

  if (!storageRootRaw || !path.isAbsolute(storageRootRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must be an absolute path",
    );
  }
  if (!repositoryKeyRaw) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_KEY must be set",
    );
  }
  try {
    assertValidRepositoryKey(repositoryKeyRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_KEY is not a valid repositoryKey",
    );
  }
  if (!repositoryRootRaw || !path.isAbsolute(repositoryRootRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be an absolute path",
    );
  }
  if (targetRefRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_TARGET_REF must be set",
    );
  }
  if (authorNameRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_AUTHOR_NAME must be set",
    );
  }
  if (authorEmailRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_COMMIT_AUTHOR_EMAIL must be set",
    );
  }

  const targetRef = validateCommitTargetRef(targetRefRaw);
  const authorName = validateGitIdentityValue(
    authorNameRaw,
    "LEWO_COMMIT_AUTHOR_NAME",
  );
  const authorEmail = validateGitIdentityValue(
    authorEmailRaw,
    "LEWO_COMMIT_AUTHOR_EMAIL",
  );
  const committerName =
    env.LEWO_COMMIT_COMMITTER_NAME === undefined
      ? authorName
      : validateGitIdentityValue(
          env.LEWO_COMMIT_COMMITTER_NAME,
          "LEWO_COMMIT_COMMITTER_NAME",
        );
  const committerEmail =
    env.LEWO_COMMIT_COMMITTER_EMAIL === undefined
      ? authorEmail
      : validateGitIdentityValue(
          env.LEWO_COMMIT_COMMITTER_EMAIL,
          "LEWO_COMMIT_COMMITTER_EMAIL",
        );

  let storageRoot: string;
  let repositoryRoot: string;
  try {
    fs.mkdirSync(storageRootRaw, { recursive: true, mode: 0o750 });
    storageRoot = fs.realpathSync(storageRootRaw);
    repositoryRoot = fs.realpathSync(repositoryRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "commit storage/repository roots unavailable",
    );
  }

  assertSafeStorageDirectory(storageRoot);

  let repoStat: fs.Stats;
  try {
    repoStat = fs.statSync(repositoryRoot);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT unavailable",
    );
  }
  if (!repoStat.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be a directory",
    );
  }
  if (!fs.existsSync(path.join(repositoryRoot, ".git"))) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be a Git repository",
    );
  }

  return {
    storageRoot,
    repositoryKey: repositoryKeyRaw,
    repositoryRoot,
    targetRef,
    authorName,
    authorEmail,
    committerName,
    committerEmail,
  };
}
