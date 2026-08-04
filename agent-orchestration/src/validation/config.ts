import fs from "node:fs";
import path from "node:path";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";

export interface ValidationRuntimeConfig {
  storageRoot: string;
  repositoryKey: string;
  repositoryRoot: string;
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
 * Fail-closed validation Worker runtime configuration.
 *
 * Env (shared storage/repo roots with workspace/executor):
 * - LEWO_STORAGE_ROOT
 * - LEWO_REPOSITORY_KEY
 * - LEWO_REPOSITORY_ROOT
 * - LEWO_VALIDATION_TIMEOUT_MS — per-gate wall-clock timeout
 * - LEWO_VALIDATION_MAX_STDOUT_BYTES / LEWO_VALIDATION_MAX_STDERR_BYTES
 *
 * Temporal Activity inputs MUST NOT supply executables/args/env/paths.
 * Validation Worker MUST NOT consume model credentials.
 */
export function loadValidationRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ValidationRuntimeConfig {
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

  let storageRoot: string;
  let repositoryRoot: string;
  try {
    fs.mkdirSync(storageRootRaw, { recursive: true, mode: 0o750 });
    storageRoot = fs.realpathSync(storageRootRaw);
    repositoryRoot = fs.realpathSync(repositoryRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "validation storage/repository roots unavailable",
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

  // Model credentials MAY exist in the host shell; this Worker must never
  // consume or forward them (see buildValidationChildEnvironment).

  return {
    storageRoot,
    repositoryKey: repositoryKeyRaw,
    repositoryRoot,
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
