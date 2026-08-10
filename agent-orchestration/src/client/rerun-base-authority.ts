import fs from "node:fs";
import path from "node:path";
import { validateCommitTargetRef } from "../commit/config.js";
import { readRefCommit } from "../commit/git-commit.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";

/**
 * Narrow trusted tip-resolution authority for authorizeRerun (TA014).
 *
 * Reuses the same env binding surface as TA012 commit (`LEWO_REPOSITORY_KEY`,
 * `LEWO_REPOSITORY_ROOT`, `LEWO_COMMIT_TARGET_REF`) and the existing read-only
 * `readRefCommit` Git helper. Does **not** load commit Worker artifact/capability
 * roots, author identity, or any Git mutation APIs.
 */
export interface AuthorizedRerunBaseAuthority {
  readonly repositoryKey: string;
  readonly repositoryRoot: string;
  readonly targetRef: string;
}

/**
 * Load the minimal repository + configured target-ref binding for tip resolution.
 * Fail-closed: unknown/missing/invalid bindings never fall back to HEAD/main/caller SHA.
 */
export function loadAuthorizedRerunBaseAuthority(
  env: NodeJS.ProcessEnv = process.env,
): AuthorizedRerunBaseAuthority {
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();
  const targetRefRaw = env.LEWO_COMMIT_TARGET_REF;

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

  const targetRef = validateCommitTargetRef(targetRefRaw);

  let repositoryRoot: string;
  try {
    repositoryRoot = fs.realpathSync(repositoryRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT unavailable",
    );
  }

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
    repositoryKey: repositoryKeyRaw,
    repositoryRoot,
    targetRef,
  };
}

/**
 * Resolve `baseRevision` as the current tip commit of the configured trusted
 * target ref for the configured repository. Caller cannot supply SHA or ref.
 */
export function resolveTrustedBaseRevision(input: {
  authority: AuthorizedRerunBaseAuthority;
  repositoryKey: string;
}): string {
  const registry = new ConfigRepositoryRegistry({
    repositoryKey: input.authority.repositoryKey,
    repositoryRoot: input.authority.repositoryRoot,
  });
  // Unknown / mismatched repositoryKey → failBoundary via registry.
  const repositoryRoot = registry.resolve(input.repositoryKey);
  const tip = readRefCommit(repositoryRoot, input.authority.targetRef);
  if (tip === null) {
    failBoundary(
      "orchestration_invariant_failed",
      "configured commit target ref is absent or does not resolve to a commit",
    );
  }
  return decodeTreeRevision(tip, "authorizedRerun.baseRevision");
}
