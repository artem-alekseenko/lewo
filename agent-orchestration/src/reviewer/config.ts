import type { ExecutorBackend } from "../contracts/executor.js";
import {
  ARTIFACT_ROLE_MATRIX,
  buildArtifactStoreAuthority,
} from "../runtime/artifact-authority.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { ReviewerFilesystemCapabilities } from "../runtime/role-capabilities.js";
import { failBoundary } from "../storage/errors.js";
import { MODEL_PROCESS_MAX_TIMEOUT_MS } from "../pure/model-activity-timeouts.js";

export type ReviewerBackend = ExecutorBackend;

export interface ReviewerRuntimeConfig {
  capabilities: ReviewerFilesystemCapabilities;
  backend: ReviewerBackend;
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
  /** Backend-compatible reasoning effort. */
  reasoningEffort?: string | undefined;
  processTimeoutMs: number;
  maxStdoutBytes: number;
  maxStderrBytes: number;
  codexExecutable: string;
  cursorAgentExecutable: string;
  claudeExecutable: string;
}

const DEFAULT_TIMEOUT_MS = 30 * 60 * 1000;
const DEFAULT_MAX_STREAM_BYTES = 256 * 1024;
const MIN_TIMEOUT_MS = 1_000;
// Keep the Worker-owned process deadline inside the shared Temporal Activity
// envelope so retry cannot overlap a still-settling physical invocation.
const MAX_TIMEOUT_MS = MODEL_PROCESS_MAX_TIMEOUT_MS;
const MIN_STREAM_BYTES = 1_024;
const MAX_STREAM_BYTES = 8 * 1024 * 1024;

/**
 * Fail-closed reviewer runtime configuration (TA013.1).
 *
 * No mutable implementation workspace / repository authority.
 * Snapshot authorizations + objects are read-only; sealed reviewer views are
 * role-local writable state.
 *
 * Production Codex is enabled only with the sealed `lewo-reviewer` permission
 * profile. Cursor reviewer (TA029) uses non-interactive `--mode ask` with an
 * explicit catalog model pin as defense-in-depth; filesystem confinement is
 * the LEWO bubblewrap reviewer sandbox (required in development too).
 * `--force`/`--yolo` remain forbidden. Claude reviewer uses `--restricted`
 * with read-only tools only; see reviewer/providers/claude.ts.
 */
export function loadReviewerRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): ReviewerRuntimeConfig {
  const mode = loadRuntimeMode(env);
  const backendRaw = env.LEWO_REVIEWER_BACKEND?.trim();

  if (backendRaw !== "codex" && backendRaw !== "cursor" && backendRaw !== "claude") {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REVIEWER_BACKEND must be codex, cursor or claude",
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
  const claudeExecutable = normalizeExecutable(
    env.LEWO_REVIEWER_CLAUDE_EXECUTABLE,
    "claude",
  );
  const codexModel = optionalNonEmpty(env.LEWO_REVIEWER_CODEX_MODEL);
  const cursorModel = optionalNonEmpty(env.LEWO_REVIEWER_CURSOR_MODEL);
  const claudeModel = optionalNonEmpty(env.LEWO_REVIEWER_CLAUDE_MODEL);
  const cursorInvocationModel = optionalNonEmpty(
    env.LEWO_REVIEWER_INVOCATION_MODEL,
  );
  const reasoningEffort = optionalNonEmpty(env.LEWO_REVIEWER_REASONING_EFFORT);

  const roots = resolveRequiredCapabilityRoots(
    [
      "artifacts.reviewer",
      "artifacts.validation",
      "artifacts.executor",
      "artifacts.workspace",
      "idempotency.reviewer",
      "snapshot-authorizations",
      "snapshot-objects",
      "reviewer-attempts",
      "reviewer-views",
      "reviewer-provider-state",
    ] as const,
    env,
    mode,
  );

  const artifacts = buildArtifactStoreAuthority({
    roots: {
      reviewer: roots["artifacts.reviewer"],
      validation: roots["artifacts.validation"],
      executor: roots["artifacts.executor"],
      workspace: roots["artifacts.workspace"],
    },
    writeProducer: ARTIFACT_ROLE_MATRIX.reviewer.writeProducer,
    readProducers: ARTIFACT_ROLE_MATRIX.reviewer.readProducers,
  });

  return {
    capabilities: {
      artifacts,
      idempotencyRoot: roots["idempotency.reviewer"],
      snapshotAuthorizationsRoot: roots["snapshot-authorizations"],
      snapshotObjectsRoot: roots["snapshot-objects"],
      reviewerAttemptsRoot: roots["reviewer-attempts"],
      reviewerViewsRoot: roots["reviewer-views"],
      reviewerProviderStateRoot: roots["reviewer-provider-state"],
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

/** Profile model for the configured backend (provenance `requestedModel`). */
export function reviewerRequestedModel(config: ReviewerRuntimeConfig): string | undefined {
  switch (config.backend) {
    case "cursor":
      return config.cursorModel;
    case "claude":
      return config.claudeModel;
    default:
      return config.codexModel;
  }
}

/** Argv model pin for the configured backend (provenance `invocationModel`). */
export function reviewerInvocationModel(config: ReviewerRuntimeConfig): string | undefined {
  switch (config.backend) {
    case "cursor":
      return config.cursorInvocationModel;
    case "claude":
      return config.claudeInvocationModel;
    default:
      return config.codexModel;
  }
}
