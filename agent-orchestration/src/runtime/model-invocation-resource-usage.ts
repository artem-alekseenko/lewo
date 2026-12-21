import type { ModelRuntimeBackend } from "../contracts/model-runtime-profile.js";
import type { ModelInvocationResourceUsageV1, TokenUsageV1, TrustedTokenUsageV1 } from "../contracts/resource-usage.js";
import { unavailableInvocationUsage } from "../pure/resource-usage.js";

const PROVIDER_USAGE = Symbol("provider CLI usage");
const PROVIDER_OBSERVATION = Symbol("provider CLI observation");
const MAX_EVENT_LENGTH = 16_384;
const OBSERVED_TOKEN_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$/;

/**
 * CLI-owned (not model-authored) facts from a terminal result object. Only
 * the Claude JSON result carries them today.
 */
export interface ProviderInvocationObservation {
  readonly observedModel: string | null;
  readonly backendInvocationId: string | null;
}

export type ProviderTokenUsage = TrustedTokenUsageV1 & {
  readonly [PROVIDER_USAGE]: ModelRuntimeBackend;
  readonly [PROVIDER_OBSERVATION]?: ProviderInvocationObservation;
};

function tokenCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function decodeTurnUsage(value: unknown): ProviderTokenUsage | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const usage = value as Record<string, unknown>;
  const inputTokens = usage.input_tokens;
  const outputTokens = usage.output_tokens;
  if (!tokenCount(inputTokens) || !tokenCount(outputTokens)) return undefined;
  const totalTokens = inputTokens + outputTokens;
  if (!tokenCount(totalTokens)) return undefined;

  const cachedInputTokens = usage.cached_input_tokens;
  const reasoningTokens = usage.reasoning_output_tokens;
  return {
    [PROVIDER_USAGE]: "codex",
    status: "trusted",
    totalTokens,
    inputTokens,
    outputTokens,
    ...(tokenCount(cachedInputTokens) && cachedInputTokens <= inputTokens ? { cachedInputTokens } : {}),
    ...(tokenCount(reasoningTokens) && reasoningTokens <= outputTokens ? { reasoningTokens } : {}),
  };
}

/**
 * Read Codex CLI JSONL events directly from its process pipe. Tool output and
 * assistant text are strings nested inside item events. Large item events are
 * skipped so they cannot exhaust memory or hide the later terminal event.
 */
export function collectCodexTurnUsage() {
  let line = "";
  let skipped = false;
  let turnsStarted = 0;
  let turnsCompleted = 0;
  let usage: ProviderTokenUsage | undefined;

  function finishLine(): void {
    if (skipped || line.length === 0) return;
    let event: unknown;
    try {
      event = JSON.parse(line);
    } catch {
      return;
    }
    if (typeof event !== "object" || event === null || !("type" in event)) return;
    if (event.type === "turn.started") turnsStarted += 1;
    if (event.type === "turn.completed") {
      turnsCompleted += 1;
      usage = "usage" in event ? decodeTurnUsage(event.usage) : undefined;
    }
  }

  return {
    push(chunk: Buffer): void {
      // Only ASCII event keys and numeric fields are read. Latin-1 keeps byte
      // boundaries intact without incremental Unicode decoding of item bodies.
      const fragments = chunk.toString("latin1").split("\n");
      for (const [index, fragment] of fragments.entries()) {
        if (!skipped && line.length + fragment.length <= MAX_EVENT_LENGTH) {
          line += fragment;
        } else {
          skipped = true;
        }
        if (index < fragments.length - 1) {
          finishLine();
          line = "";
          skipped = false;
        }
      }
    },
    finish(): ProviderTokenUsage | undefined {
      return turnsStarted === 1 && turnsCompleted === 1 ? usage : undefined;
    },
  };
}

/** Cursor headless JSON v2026.11.22 reports uncached input and cache counts separately. */
export function readCursorPrintResult(bytes: Uint8Array): Record<string, unknown> | undefined {
  let value: unknown;
  try {
    value = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
  } catch {
    return undefined;
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
  const result = value as Record<string, unknown>;
  return result.type === "result" && result.subtype === "success" && result.is_error === false
    ? result : undefined;
}

/** Collect the final Cursor message and usage without storing earlier tool output. */
export function collectCursorReviewOutput(maxEventBytes: number) {
  let line = "";
  let oversized = false;
  let lastMessage: string | undefined;
  let result: { message: Uint8Array; usage: ProviderTokenUsage | undefined } | undefined;

  function finishLine(): void {
    if (!oversized && line.length === 0) return;
    result = undefined;
    let event: Record<string, unknown>;
    const bytes = Buffer.from(line, "latin1");
    try {
      const value: unknown = oversized ? null : JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
      if (typeof value !== "object" || value === null || Array.isArray(value)) {
        lastMessage = undefined;
        return;
      }
      event = value as Record<string, unknown>;
    } catch {
      lastMessage = undefined;
      return;
    }

    if (event.type === "assistant") {
      const message = event.message as { content?: unknown } | undefined;
      lastMessage = Array.isArray(message?.content)
        ? message.content.flatMap((part: unknown) => {
            if (typeof part === "object" && part !== null && "type" in part &&
                part.type === "text" && "text" in part && typeof part.text === "string") {
              return [part.text];
            }
            return [];
          }).join("")
        : undefined;
    } else if (event.type === "tool_call" || event.type === "user") {
      lastMessage = undefined;
    } else if (event.type === "result") {
      if (readCursorPrintResult(bytes) !== undefined) {
        result = {
          message: new TextEncoder().encode(lastMessage ?? ""),
          usage: readCursorTokenUsage(bytes),
        };
      }
      lastMessage = undefined;
    }
  }

  return {
    push(chunk: Buffer): void {
      // Latin-1 preserves byte boundaries until each full JSON line is decoded.
      const fragments = chunk.toString("latin1").split("\n");
      for (const [index, fragment] of fragments.entries()) {
        if (!oversized && line.length + fragment.length <= maxEventBytes) {
          line += fragment;
        } else {
          oversized = true;
        }
        if (index < fragments.length - 1) {
          finishLine();
          line = "";
          oversized = false;
        }
      }
    },
    finish() {
      finishLine();
      return result;
    },
  };
}

export function readCursorTokenUsage(bytes: Uint8Array): ProviderTokenUsage | undefined {
  const value = readCursorPrintResult(bytes)?.usage;
  if (typeof value !== "object" || value === null) return undefined;
  const usage = value as Record<string, unknown>;
  const { inputTokens: uncachedInput, outputTokens, cacheReadTokens, cacheWriteTokens, reasoningTokens } = usage;
  if (!tokenCount(uncachedInput) || !tokenCount(outputTokens) ||
      !tokenCount(cacheReadTokens) || !tokenCount(cacheWriteTokens)) return undefined;
  const inputTokens = uncachedInput + cacheReadTokens + cacheWriteTokens;
  const totalTokens = inputTokens + outputTokens;
  if (!tokenCount(totalTokens)) return undefined;
  return {
    [PROVIDER_USAGE]: "cursor",
    status: "trusted",
    totalTokens,
    inputTokens,
    outputTokens,
    cachedInputTokens: cacheReadTokens,
    ...(tokenCount(reasoningTokens) && reasoningTokens <= outputTokens ? { reasoningTokens } : {}),
  };
}

/**
 * Claude Code `-p --output-format json` terminal object (claude 2.1.353).
 * Accepted only as a successful, complete result.
 */
export function readClaudePrintResult(bytes: Uint8Array): Record<string, unknown> | undefined {
  // Same terminal-object shape as Cursor's print mode.
  return readCursorPrintResult(bytes);
}

/**
 * Parsed Claude JSON result. Fields that are absent or malformed are `null`
 * (unavailable), never zero or invented.
 */
export interface ClaudePrintResultSummary {
  readonly finalMessage: string | null;
  readonly usage: ProviderTokenUsage | undefined;
  readonly observedModel: string | null;
  readonly sessionId: string | null;
  readonly totalCostUsd: number | null;
  readonly durationMs: number | null;
  readonly durationApiMs: number | null;
  readonly numTurns: number | null;
}

function nonNegativeNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : null;
}

function observedToken(value: unknown): string | null {
  return typeof value === "string" && OBSERVED_TOKEN_PATTERN.test(value) ? value : null;
}

/**
 * The model that produced most output tokens. `modelUsage` keys are written by
 * the CLI; helper models (for example a small model for titles) may appear too.
 */
function observeClaudeModel(modelUsage: unknown): string | null {
  if (typeof modelUsage !== "object" || modelUsage === null || Array.isArray(modelUsage)) {
    return null;
  }
  let best: { model: string; outputTokens: number } | null = null;
  for (const [model, entry] of Object.entries(modelUsage as Record<string, unknown>)) {
    const outputTokens = typeof entry === "object" && entry !== null
      ? (entry as Record<string, unknown>).outputTokens
      : undefined;
    if (observedToken(model) === null || !tokenCount(outputTokens)) continue;
    if (best === null || outputTokens > best.outputTokens) {
      best = { model, outputTokens };
    }
  }
  return best?.model ?? null;
}

function decodeClaudeUsage(value: unknown): TrustedTokenUsageV1 | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const usage = value as Record<string, unknown>;
  const {
    input_tokens: uncachedInput,
    output_tokens: outputTokens,
    cache_read_input_tokens: cacheRead,
    cache_creation_input_tokens: cacheWrite,
  } = usage;
  if (!tokenCount(uncachedInput) || !tokenCount(outputTokens) ||
      !tokenCount(cacheRead) || !tokenCount(cacheWrite)) return undefined;
  const inputTokens = uncachedInput + cacheRead + cacheWrite;
  const totalTokens = inputTokens + outputTokens;
  if (!tokenCount(inputTokens) || !tokenCount(totalTokens)) return undefined;
  const details = usage.output_tokens_details;
  const thinking = typeof details === "object" && details !== null
    ? (details as Record<string, unknown>).thinking_tokens
    : undefined;
  return {
    status: "trusted",
    totalTokens,
    inputTokens,
    outputTokens,
    cachedInputTokens: cacheRead,
    ...(tokenCount(thinking) && thinking <= outputTokens ? { reasoningTokens: thinking } : {}),
  };
}

export function summarizeClaudePrintResult(bytes: Uint8Array): ClaudePrintResultSummary | undefined {
  const result = readClaudePrintResult(bytes);
  if (result === undefined) return undefined;
  const observedModel = observeClaudeModel(result.modelUsage);
  const sessionId = observedToken(result.session_id);
  const decoded = decodeClaudeUsage(result.usage);
  const usage: ProviderTokenUsage | undefined = decoded === undefined ? undefined : {
    ...decoded,
    [PROVIDER_USAGE]: "claude",
    [PROVIDER_OBSERVATION]: { observedModel, backendInvocationId: sessionId },
  };
  const numTurns = result.num_turns;
  return {
    finalMessage: typeof result.result === "string" ? result.result : null,
    usage,
    observedModel,
    sessionId,
    totalCostUsd: nonNegativeNumber(result.total_cost_usd),
    durationMs: nonNegativeNumber(result.duration_ms),
    durationApiMs: nonNegativeNumber(result.duration_api_ms),
    numTurns: tokenCount(numTurns) ? numTurns : null,
  };
}

export function readClaudeTokenUsage(bytes: Uint8Array): ProviderTokenUsage | undefined {
  return summarizeClaudePrintResult(bytes)?.usage;
}

/** CLI-owned observation attached to trusted usage metadata, if any. */
export function extractProviderObservation(input: {
  readonly backend: ModelRuntimeBackend;
  readonly structuredMetadata: unknown;
}): ProviderInvocationObservation | null {
  const metadata = input.structuredMetadata;
  if (
    typeof metadata !== "object" ||
    metadata === null ||
    !(PROVIDER_USAGE in metadata) ||
    metadata[PROVIDER_USAGE] !== input.backend ||
    !(PROVIDER_OBSERVATION in metadata)
  ) {
    return null;
  }
  return (metadata as ProviderTokenUsage)[PROVIDER_OBSERVATION] ?? null;
}

export function extractTrustedTokenUsageFromStructuredMetadata(input: {
  readonly backend: ModelRuntimeBackend;
  readonly structuredMetadata: unknown;
}): TokenUsageV1 {
  const metadata = input.structuredMetadata;
  if (
    typeof metadata !== "object" ||
    metadata === null ||
    !(PROVIDER_USAGE in metadata) ||
    metadata[PROVIDER_USAGE] !== input.backend
  ) {
    return { status: "unavailable" };
  }
  const {
    [PROVIDER_USAGE]: _source,
    [PROVIDER_OBSERVATION]: _observation,
    ...usage
  } = metadata as ProviderTokenUsage;
  return usage;
}

export function measuredInvocationUsage(backend: ModelRuntimeBackend, metadata: unknown): ModelInvocationResourceUsageV1 {
  return {
    ...unavailableInvocationUsage(),
    tokenUsage: extractTrustedTokenUsageFromStructuredMetadata({ backend, structuredMetadata: metadata }),
  };
}
