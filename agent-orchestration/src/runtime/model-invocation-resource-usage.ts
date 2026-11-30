import type { ModelRuntimeBackend } from "../contracts/model-runtime-profile.js";
import type { ModelInvocationResourceUsageV1, TokenUsageV1, TrustedTokenUsageV1 } from "../contracts/resource-usage.js";
import { unavailableInvocationUsage } from "../pure/resource-usage.js";

const PROVIDER_USAGE = Symbol("provider CLI usage");
const MAX_EVENT_LENGTH = 16_384;

export type ProviderTokenUsage = TrustedTokenUsageV1 & { readonly [PROVIDER_USAGE]: ModelRuntimeBackend };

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
  const { [PROVIDER_USAGE]: _source, ...usage } = metadata as ProviderTokenUsage;
  return usage;
}

export function measuredInvocationUsage(backend: ModelRuntimeBackend, metadata: unknown): ModelInvocationResourceUsageV1 {
  return {
    ...unavailableInvocationUsage(),
    tokenUsage: extractTrustedTokenUsageFromStructuredMetadata({ backend, structuredMetadata: metadata }),
  };
}
