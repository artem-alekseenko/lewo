import fs from "node:fs";
import path from "node:path";
import type { ExecutorBackend } from "../contracts/executor.js";
import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../runtime/artifact-authority.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { ExecutorFilesystemCapabilities } from "../runtime/role-capabilities.js";
import { failBoundary } from "../storage/errors.js";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { MODEL_PROCESS_MAX_TIMEOUT_MS } from "../pure/model-activity-timeouts.js";

export interface ExecutorRuntimeConfig {
  capabilities: ExecutorFilesystemCapabilities;
  backend: ExecutorBackend;
  /** Optional Codex `-m` model when backend is codex. */
  codexModel?: string | undefined;
  /** Optional Cursor logical model when backend is cursor. */
  cursorModel?: string | undefined;
  /** Catalog/CLI `--model` token that pins model+effort (required for cursor). */
  cursorInvocationModel?: string | undefined;
  /** Claude model id when backend is claude (allowlist-proven pin). */
  claudeModel?: string | undefined;
  /** Proven `--model` pin for claude; must equal claudeModel. */
  claudeInvocationModel?: string | undefined;
  /** Explicit CLI protocol; defaults to the historical Cursor protocol. */
  cursorCliProtocol?: "cursor" | "grok" | undefined;
  /** Backend-compatible reasoning effort (Codex `-c model_reasoning_effort=`). */
  reasoningEffort?: string | undefined;
  /** Wall-clock timeout for the single child process. */
  processTimeoutMs: number;
  maxStdoutBytes: number;
  maxStderrBytes: number;
  /** Executable basename or absolute path (Worker config only). */
  codexExecutable: string;
  /** Cursor Agent CLI executable (installed as `agent`). */
  cursorAgentExecutable: string;
  /** Claude Code CLI executable (installed as `claude`). */
  claudeExecutable: string;
}

const DEFAULT_TIMEOUT_MS = MODEL_PROCESS_MAX_TIMEOUT_MS;
const DEFAULT_MAX_STREAM_BYTES = 256 * 1024;
const MIN_TIMEOUT_MS = 1_000;
// Must remain below the Temporal model Activity deadline; see the shared
// timeout envelope.  Otherwise Temporal can retry while the first process
// still owns its durable physical-attempt claim.
const MAX_TIMEOUT_MS = MODEL_PROCESS_MAX_TIMEOUT_MS;
const MIN_STREAM_BYTES = 1_024;
const MAX_STREAM_BYTES = 8 * 1024 * 1024;

/**
 * Fail-closed executor runtime configuration (TA013.1).
 *
 * No snapshot authority. No commit/ref authority.
 * Artifact writes: executor producer only; reads: executor + validation + reviewer.
 */
export function loadExecutorRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ExecutorRuntimeConfig {
  const mode = loadRuntimeMode(env);
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();
  const backendRaw = env.LEWO_EXECUTOR_BACKEND?.trim();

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
  if (backendRaw !== "codex" && backendRaw !== "cursor" && backendRaw !== "claude") {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_EXECUTOR_BACKEND must be codex, cursor or claude",
    );
  }

  const processTimeoutMs = parseBoundedInt(
    env.LEWO_EXECUTOR_TIMEOUT_MS,
    DEFAULT_TIMEOUT_MS,
    MIN_TIMEOUT_MS,
    MAX_TIMEOUT_MS,
    "LEWO_EXECUTOR_TIMEOUT_MS",
  );
  const maxStdoutBytes = parseBoundedInt(
    env.LEWO_EXECUTOR_MAX_STDOUT_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_EXECUTOR_MAX_STDOUT_BYTES",
  );
  const maxStderrBytes = parseBoundedInt(
    env.LEWO_EXECUTOR_MAX_STDERR_BYTES,
    DEFAULT_MAX_STREAM_BYTES,
    MIN_STREAM_BYTES,
    MAX_STREAM_BYTES,
    "LEWO_EXECUTOR_MAX_STDERR_BYTES",
  );

  const codexExecutable = normalizeExecutable(
    env.LEWO_EXECUTOR_CODEX_EXECUTABLE,
    "codex",
  );
  const cursorAgentExecutable = normalizeExecutable(
    env.LEWO_EXECUTOR_CURSOR_EXECUTABLE,
    "agent",
  );
  const claudeExecutable = normalizeExecutable(
    env.LEWO_EXECUTOR_CLAUDE_EXECUTABLE,
    "claude",
  );

  const codexModel = optionalNonEmpty(env.LEWO_EXECUTOR_CODEX_MODEL);
  const cursorModel = optionalNonEmpty(env.LEWO_EXECUTOR_CURSOR_MODEL);
  const claudeModel = optionalNonEmpty(env.LEWO_EXECUTOR_CLAUDE_MODEL);
  const cursorInvocationModel = optionalNonEmpty(
    env.LEWO_EXECUTOR_INVOCATION_MODEL,
  );
  const reasoningEffort = optionalNonEmpty(env.LEWO_EXECUTOR_REASONING_EFFORT);

  const roots = resolveRequiredCapabilityRoots(
    [
      "artifacts.executor",
      "artifacts.validation",
      "artifacts.reviewer",
      "idempotency.executor",
      "workspaces",
      "workspace-registry",
      "executor-attempts",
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
      "executor storage/repository roots unavailable",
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
      executor: roots["artifacts.executor"],
      validation: roots["artifacts.validation"],
      reviewer: roots["artifacts.reviewer"],
    },
    writeProducer: ARTIFACT_ROLE_MATRIX.executor.writeProducer,
    readProducers: ARTIFACT_ROLE_MATRIX.executor.readProducers,
  });

  return {
    capabilities: {
      artifacts,
      idempotencyRoot: roots["idempotency.executor"],
      workspacesRoot: roots.workspaces,
      workspaceRegistryRoot: roots["workspace-registry"],
      executorAttemptsRoot: roots["executor-attempts"],
      repository: {
        repositoryKey: repositoryKeyRaw,
        repositoryRoot,
      },
    },
    backend: backendRaw,
    codexModel,
    cursorModel,
    cursorInvocationModel,
    claudeModel,
    claudeInvocationModel: cursorInvocationModel,
    cursorCliProtocol: env.LEWO_CURSOR_CLI_PROTOCOL === "grok" ? "grok" : "cursor",
    reasoningEffort,
    processTimeoutMs,
    maxStdoutBytes,
    maxStderrBytes,
    codexExecutable,
    cursorAgentExecutable,
    claudeExecutable,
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
      "executor model selection contains illegal characters",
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
      "executor executable path is invalid",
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
