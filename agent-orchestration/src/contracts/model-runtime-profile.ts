/**
 * Versioned local operator model-runtime profile (TA029).
 *
 * Distinct concepts — never collapsed into a generic "provider":
 *   role            executor | reviewer
 *   backend         codex | cursor | claude
 *   model           backend-specific identifier (logical)
 *   reasoningEffort backend/model-compatible effort
 *
 * Cursor Grok 4.6 is routed THROUGH Cursor (catalog id cursor-grok-4.6-high
 * for effort=high). There is no xAI backend, XAI_API_KEY, or api.x.ai path.
 *
 * Credentials, URLs, executable paths, and shell snippets are forbidden.
 */

import type { ModelInvocationResourceUsageV1 } from "./resource-usage.js";

export const MODEL_RUNTIME_PROFILE_SCHEMA_VERSION =
  "model-runtime-profile/1" as const;

export const MODEL_RUNTIME_PROFILE_DIGEST_PREFIX =
  `${MODEL_RUNTIME_PROFILE_SCHEMA_VERSION}:sha256:` as const;

export const MODEL_RUNTIME_PROFILE_DIGEST_CHARS =
  MODEL_RUNTIME_PROFILE_DIGEST_PREFIX.length + 64;

export const MODEL_RUNTIME_PROFILE_DIGEST_PATTERN =
  /^model-runtime-profile\/1:sha256:[0-9a-f]{64}$/;

export type ModelRuntimeRole = "executor" | "reviewer";

export const MODEL_RUNTIME_ROLES: readonly ModelRuntimeRole[] = [
  "executor",
  "reviewer",
] as const;

export type ModelRuntimeBackend = "codex" | "cursor" | "claude";

export const MODEL_RUNTIME_BACKENDS: readonly ModelRuntimeBackend[] = [
  "codex",
  "cursor",
  "claude",
] as const;

/** Claude Code CLI `--effort <level>` values (claude 2.1.353 `--help`). */
export const CLAUDE_REASONING_EFFORTS = [
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
] as const;

export type ClaudeReasoningEffort = (typeof CLAUDE_REASONING_EFFORTS)[number];

/**
 * Closed allowlist of Claude model ids accepted as invocation pins. The
 * Claude Code CLI has no model-list command, so this list is the catalog
 * proof. Unknown ids fail closed; there is no alias or fallback mapping.
 */
export const CLAUDE_MODEL_ALLOWLIST = [
  "claude-opus-5-5",
  "claude-sonnet-5-5",
  "claude-haiku-5-5",
  "claude-fable-5-2",
] as const;

/**
 * Cursor catalog suffixes for explicit effort and speed selections. Each
 * selection still requires an exact model ID in the installed Cursor catalog.
 */
export const CURSOR_REASONING_EFFORTS = [
  "low",
  "medium",
  "high",
  "xhigh",
  "low-fast",
  "medium-fast",
  "high-fast",
  "xhigh-fast",
] as const;

export type CursorReasoningEffort = (typeof CURSOR_REASONING_EFFORTS)[number];

/**
 * Codex `-c model_reasoning_effort=` values. `high` is the currently proven
 * local Codex config (`~/.codex/config.toml`).
 */
export type CodexReasoningEffort =
  | "none"
  | "minimal"
  | "low"
  | "medium"
  | "high"
  | "xhigh";

export const CODEX_REASONING_EFFORTS: readonly CodexReasoningEffort[] = [
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
] as const;

export type ModelReasoningEffort =
  | CursorReasoningEffort
  | CodexReasoningEffort
  | ClaudeReasoningEffort;

export interface ModelRuntimeRoleSelection {
  readonly backend: ModelRuntimeBackend;
  readonly model: string;
  readonly reasoningEffort: string;
}

export interface ModelRuntimeProfile {
  readonly schemaVersion: typeof MODEL_RUNTIME_PROFILE_SCHEMA_VERSION;
  readonly roles: {
    readonly executor: ModelRuntimeRoleSelection;
    readonly reviewer: ModelRuntimeRoleSelection;
  };
}

export type ModelRuntimeProfileDigest =
  `${typeof MODEL_RUNTIME_PROFILE_SCHEMA_VERSION}:sha256:${string}` & {
    readonly __modelRuntimeProfileDigest: unique symbol;
  };

export function isModelRuntimeProfileDigest(
  value: unknown,
): value is ModelRuntimeProfileDigest {
  return (
    typeof value === "string" &&
    value.length === MODEL_RUNTIME_PROFILE_DIGEST_CHARS &&
    MODEL_RUNTIME_PROFILE_DIGEST_PATTERN.test(value)
  );
}

export function brandModelRuntimeProfileDigest(
  value: string,
): ModelRuntimeProfileDigest {
  if (!isModelRuntimeProfileDigest(value)) {
    throw new Error("model runtime profile digest is not canonical wire form");
  }
  return value;
}

export const MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION =
  "model-invocation-provenance/1" as const;

export const MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2 =
  "model-invocation-provenance/2" as const;

export type ModelInvocationRole = ModelRuntimeRole;

export type ModelInvocationOutcome =
  | "spawned"
  | "completed"
  | "failed"
  | "timeout"
  | "cancelled";

export type ModelObservationStatus = "proven" | "unproven";

/**
 * Bounded, non-secret per-invocation provenance. Never includes prompts,
 * hidden reasoning, auth tokens, or raw unrestricted provider responses.
 */
export interface ModelInvocationProvenanceV1 {
  readonly schemaVersion: typeof MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION;
  readonly taskKey: string;
  readonly role: ModelInvocationRole;
  readonly backend: ModelRuntimeBackend;
  readonly requestedModel: string;
  readonly requestedReasoningEffort: string;
  /**
   * Control-plane invocation pin (Cursor catalog id or Codex `-m` token).
   * Proven from argv/config the control plane built — not from model text.
   */
  readonly invocationModel: string;
  readonly observedModel: string | null;
  readonly observedReasoningEffort: string | null;
  readonly observedModelStatus: ModelObservationStatus;
  readonly observedReasoningEffortStatus: ModelObservationStatus;
  readonly logicalAttempt: number;
  readonly renderAttempt: number;
  readonly runtimeProfileDigest: ModelRuntimeProfileDigest;
  readonly outcome: ModelInvocationOutcome;
  readonly backendInvocationId: string | null;
  readonly usage: {
    readonly inputTokens: number | null;
    readonly outputTokens: number | null;
  };
}

/**
 * TA030 provenance: v1 fields plus bounded trusted resourceUsage.
 * Historical v1 bytes are never mutated; v1 means token accounting unrecorded.
 */
export interface ModelInvocationProvenanceV2
  extends Omit<ModelInvocationProvenanceV1, "schemaVersion"> {
  readonly schemaVersion: typeof MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2;
  readonly resourceUsage: ModelInvocationResourceUsageV1;
}

export type ModelInvocationProvenance =
  | ModelInvocationProvenanceV1
  | ModelInvocationProvenanceV2;

export type HistoricalAuditEvidenceStatus = "proven" | "unproven";

export interface HistoricalModelInvocationAuditRow {
  readonly taskKey: string;
  readonly role: ModelInvocationRole;
  readonly backend: ModelRuntimeBackend | "unknown";
  readonly requestedModel: string | null;
  readonly observedModel: string | null;
  readonly requestedReasoningEffort: string | null;
  readonly observedReasoningEffort: string | null;
  readonly logicalAttempt: number | null;
  readonly renderAttempt: number | null;
  readonly evidenceSource: string;
  readonly bindingBasis: string;
  readonly modelStatus: HistoricalAuditEvidenceStatus;
  readonly effortStatus: HistoricalAuditEvidenceStatus;
  readonly tokenAccounting?: "trusted" | "unavailable";
  readonly totalTokens?: number | null;
  readonly inputTokens?: number;
  readonly outputTokens?: number;
  readonly cachedInputTokens?: number;
  readonly reasoningTokens?: number;
}
