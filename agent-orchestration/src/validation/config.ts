import fs from "node:fs";
import path from "node:path";
import { assertValidRepositoryKey } from "../pure/keys.js";
import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../runtime/artifact-authority.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { ValidationFilesystemCapabilities } from "../runtime/role-capabilities.js";
import { failBoundary } from "../storage/errors.js";

export interface ValidationRuntimeConfig {
  capabilities: ValidationFilesystemCapabilities;
  /** Wall-clock timeout per validation gate subprocess. */
  processTimeoutMs: number;
  maxStdoutBytes: number;
  maxStderrBytes: number;
}

const DEFAULT_TIMEOUT_MS = 15 * 60 * 1000;
const DEFAULT_MAX_STREAM_BYTES = 256 * 1024;
const MIN_TIMEOUT_MS = 1_000;
const MAX_TIMEOUT_MS = 6 * 60 * 60 * 1000;
const MIN_STREAM_BYTES = 1_024;
const MAX_STREAM_BYTES = 8 * 1024 * 1024;

/**
 * Fail-closed validation Worker runtime configuration (TA013.1).
 *
 * No model credentials. Artifact writes: validation; reads: validation +
 * executor + workspace.
 */
export function loadValidationRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ValidationRuntimeConfig {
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

  const processTimeoutMs = parseBoundedInt(
    env.LEWO_VALIDATION_TIMEOUT_MS,
    DEFAULT_TIMEOUT_MS,
    MIN_TIMEOUT_MS,
    MAX_TIMEOUT_MS,
    "LEWO_VALIDATION_TIMEOUT_MS",
  );
  const maxStdoutBytes = parseBoundedInt(
    env.LEWO_VALIDATION_MAX_STDOUT_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_VALIDATION_MAX_STDOUT_BYTES",
  );
  const maxStderrBytes = parseBoundedInt(
    env.LEWO_VALIDATION_MAX_STDERR_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_VALIDATION_MAX_STDERR_BYTES",
  );

  const roots = resolveRequiredCapabilityRoots(
    [
      "artifacts.validation",
      "artifacts.executor",
      "artifacts.workspace",
      "idempotency.validation",
      "workspaces",
      "workspace-registry",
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
      "validation storage/repository roots unavailable",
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
    roots: {
      validation: roots["artifacts.validation"],
      executor: roots["artifacts.executor"],
      workspace: roots["artifacts.workspace"],
    },
    writeProducer: ARTIFACT_ROLE_MATRIX.validation.writeProducer,
    readProducers: ARTIFACT_ROLE_MATRIX.validation.readProducers,
  });

  return {
    capabilities: {
      artifacts,
      idempotencyRoot: roots["idempotency.validation"],
      workspacesRoot: roots.workspaces,
      workspaceRegistryRoot: roots["workspace-registry"],
      repository: {
        repositoryKey: repositoryKeyRaw,
        repositoryRoot,
      },
    },
    processTimeoutMs,
    maxStdoutBytes,
    maxStderrBytes,
  };
}

function parseBoundedInt(
  raw: string | undefined,
  fallback: number,
  min: number,
  max: number,
  label: string,
): number {
  if (raw === undefined || raw.trim().length === 0) {
    return fallback;
  }
  const trimmed = raw.trim();
  if (!/^[0-9]+$/.test(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a positive integer`,
    );
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value < min || value > max) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} out of allowed range`,
    );
  }
  return value;
}
