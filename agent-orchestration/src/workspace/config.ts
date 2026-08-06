import fs from "node:fs";
import path from "node:path";
import { assertValidRepositoryKey } from "../pure/keys.js";
import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../runtime/artifact-authority.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { WorkspaceFilesystemCapabilities } from "../runtime/role-capabilities.js";
import { failBoundary } from "../storage/errors.js";

export interface WorkspaceRuntimeConfig {
  capabilities: WorkspaceFilesystemCapabilities;
}

/**
 * Fail-closed workspace/storage runtime config (TA013.1).
 *
 * Development: `LEWO_STORAGE_ROOT` derives capability roots under `<root>/cap/…`.
 * Production: explicit `LEWO_CAP_*` roots required; `LEWO_STORAGE_ROOT` alone fails.
 *
 * Also: `LEWO_REPOSITORY_KEY`, `LEWO_REPOSITORY_ROOT`.
 *
 * Errors never include absolute paths.
 */
export function loadWorkspaceRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): WorkspaceRuntimeConfig {
  const mode = loadRuntimeMode(env);
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();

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

  const roots = resolveRequiredCapabilityRoots(
    [
      "artifacts.workspace",
      "idempotency.workspace",
      "workspaces",
      "workspace-registry",
      "workspace-cleanup",
      "snapshot-authorizations",
      "snapshot-objects",
    ] as const,
    env,
    mode,
  );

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

  const artifacts = buildArtifactStoreAuthority({
    roots: { workspace: roots["artifacts.workspace"] },
    writeProducer: ARTIFACT_ROLE_MATRIX.workspace.writeProducer,
    readProducers: ARTIFACT_ROLE_MATRIX.workspace.readProducers,
  });

  return {
    capabilities: {
      artifacts,
      idempotencyRoot: roots["idempotency.workspace"],
      workspacesRoot: roots.workspaces,
      workspaceRegistryRoot: roots["workspace-registry"],
      workspaceCleanupRoot: roots["workspace-cleanup"],
      snapshotAuthorizationsRoot: roots["snapshot-authorizations"],
      snapshotObjectsRoot: roots["snapshot-objects"],
      repository: {
        repositoryKey: repositoryKeyRaw,
        repositoryRoot,
      },
    },
  };
}
