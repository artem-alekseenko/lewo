/**
 * Extract trusted per-invocation token usage from backend-owned structured
 * metadata only. Never parse model stdout/stderr/prose.
 *
 * Cursor: no proven schema → always unavailable.
 * Codex: historical TUI `token_count` events are documented as evidence that
 * the CLI *can* emit totals, but the accepted `codex exec` path does not
 * currently capture that channel. Extraction therefore returns unavailable
 * unless a future proven exec JSONL decoder is added.
 */

import type { ModelRuntimeBackend } from "../contracts/model-runtime-profile.js";
import type { TokenUsageV1 } from "../contracts/resource-usage.js";
import { resourceAccountingCapabilityForBackend } from "./resource-accounting-capability.js";

export function extractTrustedTokenUsageFromStructuredMetadata(input: {
  readonly backend: ModelRuntimeBackend;
  readonly structuredMetadata: unknown;
}): TokenUsageV1 {
  void input.structuredMetadata;
  const capability = resourceAccountingCapabilityForBackend(input.backend);
  if (capability.tokenAccounting !== "trusted") {
    return { status: "unavailable" };
  }
  return { status: "unavailable" };
}
