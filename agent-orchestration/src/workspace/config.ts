import fs from "node:fs";
import path from "node:path";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";

export interface WorkspaceRuntimeConfig {
  storageRoot: string;
  repositoryKey: string;
  repositoryRoot: string;
}

/**
 * Fail-closed workspace/storage runtime config.
 *
 * Env:
 * - LEWO_STORAGE_ROOT — absolute storage root
 * - LEWO_REPOSITORY_KEY — trusted configured repositoryKey
 * - LEWO_REPOSITORY_ROOT — absolute Git repository root for that key
 *
 * Storage root permissions (no shared-group write in current deployment model):
 * - must be a directory
 * - (mode & 0o022) === 0  — reject group-writable and world-writable
 * - mode 0750 is accepted; mode 0777 fails closed
 *
 * Errors never include absolute paths.
 */
export function loadWorkspaceRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): WorkspaceRuntimeConfig {
  const storageRootRaw = env.LEWO_STORAGE_ROOT?.trim();
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();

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

  let storageRoot: string;
  let repositoryRoot: string;
  try {
    fs.mkdirSync(storageRootRaw, { recursive: true, mode: 0o750 });
    storageRoot = fs.realpathSync(storageRootRaw);
    repositoryRoot = fs.realpathSync(repositoryRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace storage/repository roots unavailable",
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
  };
}
