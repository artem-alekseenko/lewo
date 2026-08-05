import fs from "node:fs";
import path from "node:path";
import type { ExecutorBackend } from "../contracts/executor.js";
import { failBoundary } from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";

export type ReviewerBackend = ExecutorBackend;

export interface ReviewerRuntimeConfig {
  storageRoot: string;
  backend: ReviewerBackend;
  /** Optional Codex `-m` model when backend is codex. */
  codexModel?: string | undefined;
  /** Optional Cursor `agent --model` when backend is cursor. */
  cursorModel?: string | undefined;
  processTimeoutMs: number;
  maxStdoutBytes: number;
  maxStderrBytes: number;
  codexExecutable: string;
  cursorAgentExecutable: string;
}

const DEFAULT_TIMEOUT_MS = 30 * 60 * 1000;
const DEFAULT_MAX_STREAM_BYTES = 256 * 1024;
const MIN_TIMEOUT_MS = 1_000;
const MAX_TIMEOUT_MS = 6 * 60 * 60 * 1000;
const MIN_STREAM_BYTES = 1_024;
const MAX_STREAM_BYTES = 8 * 1024 * 1024;

/**
 * Fail-closed reviewer runtime configuration.
 *
 * Env:
 * - LEWO_STORAGE_ROOT — absolute ArtifactStore / snapshot root
 * - LEWO_REVIEWER_BACKEND — `codex` | `cursor`
 * - LEWO_REVIEWER_CODEX_MODEL / LEWO_REVIEWER_CURSOR_MODEL — optional
 * - LEWO_REVIEWER_TIMEOUT_MS / MAX_STDOUT / MAX_STDERR
 * - LEWO_REVIEWER_CODEX_EXECUTABLE / LEWO_REVIEWER_CURSOR_EXECUTABLE
 *
 * Production Codex is enabled only with the sealed `lewo-reviewer` permission
 * profile (exact reviewer-view filesystem reads; sandbox network disabled;
 * `web_search = "disabled"`). Cursor remains a recognized backend/config
 * surface but is production-disabled in TA010 (Worker startup fails closed if
 * selected). Temporal Activity inputs MUST NOT supply executables/args/env.
 * OS/container/cgroup containment remains TA013.
 */
export function loadReviewerRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ReviewerRuntimeConfig {
  const storageRootRaw = env.LEWO_STORAGE_ROOT?.trim();
  const backendRaw = env.LEWO_REVIEWER_BACKEND?.trim();

  if (!storageRootRaw || !path.isAbsolute(storageRootRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must be an absolute path",
    );
  }
  if (backendRaw !== "codex" && backendRaw !== "cursor") {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REVIEWER_BACKEND must be codex or cursor",
    );
  }

  const processTimeoutMs = parseBoundedInt(
    env.LEWO_REVIEWER_TIMEOUT_MS,
    DEFAULT_TIMEOUT_MS,
    MIN_TIMEOUT_MS,
    MAX_TIMEOUT_MS,
    "LEWO_REVIEWER_TIMEOUT_MS",
  );
  const maxStdoutBytes = parseBoundedInt(
    env.LEWO_REVIEWER_MAX_STDOUT_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_REVIEWER_MAX_STDOUT_BYTES",
  );
  const maxStderrBytes = parseBoundedInt(
    env.LEWO_REVIEWER_MAX_STDERR_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_REVIEWER_MAX_STDERR_BYTES",
  );

  const codexExecutable = normalizeExecutable(
    env.LEWO_REVIEWER_CODEX_EXECUTABLE,
    "codex",
  );
  const cursorAgentExecutable = normalizeExecutable(
    env.LEWO_REVIEWER_CURSOR_EXECUTABLE,
    "agent",
  );
  const codexModel = optionalNonEmpty(env.LEWO_REVIEWER_CODEX_MODEL);
  const cursorModel = optionalNonEmpty(env.LEWO_REVIEWER_CURSOR_MODEL);

  let storageRoot: string;
  try {
    fs.mkdirSync(storageRootRaw, { recursive: true, mode: 0o750 });
    storageRoot = fs.realpathSync(storageRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer storage root unavailable",
    );
  }
  assertSafeStorageDirectory(storageRoot);

  return {
    storageRoot,
    backend: backendRaw,
    codexModel,
    cursorModel,
    processTimeoutMs,
    maxStdoutBytes,
    maxStderrBytes,
    codexExecutable,
    cursorAgentExecutable,
  };
}

function optionalNonEmpty(value: string | undefined): string | undefined {
  const trimmed = value?.trim();
  if (trimmed === undefined || trimmed.length === 0) {
    return undefined;
  }
  if (trimmed.includes("\0") || trimmed.includes("\n") || trimmed.includes("\r")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer model selection contains illegal characters",
    );
  }
  return trimmed;
}

function normalizeExecutable(
  raw: string | undefined,
  fallback: string,
): string {
  const trimmed = raw?.trim();
  const value = trimmed && trimmed.length > 0 ? trimmed : fallback;
  if (
    value.includes("\0") ||
    value.includes("\n") ||
    value.includes("\r") ||
    value.includes(" ") ||
    value.includes(";") ||
    value.includes("|") ||
    value.includes("&") ||
    value.includes("`") ||
    value.includes("$")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer executable path is invalid",
    );
  }
  return value;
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
