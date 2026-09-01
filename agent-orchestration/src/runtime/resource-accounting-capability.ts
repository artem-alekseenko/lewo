/**
 * Static, no-inference resource-accounting capability for intended backends.
 *
 * Capability MUST NOT spend model tokens. Discovery uses:
 * - installed CLI help (`agent --help`, `codex exec --help`);
 * - static adapter definitions proven by tests;
 * - retained historical session artifacts (read-only).
 *
 * Intended mixed runtime profile (TA030):
 *   executor = Cursor / grok-4.6 / high
 *   reviewer = Codex / gpt-5.6-terra / high
 *
 * Evidence (2026-09-01, no inference):
 *
 * Cursor CLI 2026.08.31-4057e58:
 *   Accepted invocation uses `--print --output-format text`.
 *   `--output-format json|stream-json` exists, but the envelope schema is not
 *   independently proven (TA029 already left it unproven). No backend-owned
 *   per-invocation total-token field is available through the accepted
 *   headless interface without a live model call.
 *   → tokenAccounting = unsupported
 *
 * Codex CLI 0.151.0:
 *   Historical TUI session JSONL contains backend-owned `token_count` events
 *   with `info.total_token_usage.total_tokens`. The accepted reviewer path
 *   uses `codex exec --ephemeral` (no session persist) and does not enable
 *   `--json` JSONL stdout. Help documents `--json` as "Print events to stdout
 *   as JSONL" but does not specify a token-usage schema for exec.
 *   Per-invocation usage at the accepted headless interface is therefore
 *   unproven without inference.
 *   → tokenAccounting = unsupported
 *
 * Physical invocation accounting remains trusted via TA029 attempt journals
 * and model-invocation provenance for both backends.
 */

import type { ModelRuntimeBackend } from "../contracts/model-runtime-profile.js";
import type { ModelRuntimeProfile } from "../contracts/model-runtime-profile.js";

export type TokenAccountingCapability = "trusted" | "unsupported";
export type ProviderInvocationAccountingCapability = "trusted";

export interface BackendResourceAccountingCapability {
  readonly backend: ModelRuntimeBackend;
  readonly providerInvocationAccounting: ProviderInvocationAccountingCapability;
  readonly tokenAccounting: TokenAccountingCapability;
  readonly evidence: string;
}

export const CURSOR_RESOURCE_ACCOUNTING_CAPABILITY: BackendResourceAccountingCapability =
  {
    backend: "cursor",
    providerInvocationAccounting: "trusted",
    tokenAccounting: "unsupported",
    evidence:
      "agent --print --output-format text (accepted); json envelope schema unproven; no inference",
  };

export const CODEX_RESOURCE_ACCOUNTING_CAPABILITY: BackendResourceAccountingCapability =
  {
    backend: "codex",
    providerInvocationAccounting: "trusted",
    tokenAccounting: "unsupported",
    evidence:
      "codex exec --ephemeral has no session persist; --json token schema unproven at exec interface; historical TUI token_count is not the accepted per-invocation channel",
  };

export function resourceAccountingCapabilityForBackend(
  backend: ModelRuntimeBackend,
): BackendResourceAccountingCapability {
  return backend === "cursor"
    ? CURSOR_RESOURCE_ACCOUNTING_CAPABILITY
    : CODEX_RESOURCE_ACCOUNTING_CAPABILITY;
}

export interface ProfileResourceAccountingCapability {
  readonly executor: BackendResourceAccountingCapability & {
    readonly model: string;
    readonly reasoningEffort: string;
  };
  readonly reviewer: BackendResourceAccountingCapability & {
    readonly model: string;
    readonly reasoningEffort: string;
  };
  readonly tokenAccountingUsable: boolean;
  readonly providerInvocationAccountingUsable: true;
}

export function profileResourceAccountingCapability(
  profile: ModelRuntimeProfile,
): ProfileResourceAccountingCapability {
  const executorCap = resourceAccountingCapabilityForBackend(
    profile.roles.executor.backend,
  );
  const reviewerCap = resourceAccountingCapabilityForBackend(
    profile.roles.reviewer.backend,
  );
  return {
    executor: {
      ...executorCap,
      model: profile.roles.executor.model,
      reasoningEffort: profile.roles.executor.reasoningEffort,
    },
    reviewer: {
      ...reviewerCap,
      model: profile.roles.reviewer.model,
      reasoningEffort: profile.roles.reviewer.reasoningEffort,
    },
    tokenAccountingUsable:
      executorCap.tokenAccounting === "trusted" &&
      reviewerCap.tokenAccounting === "trusted",
    providerInvocationAccountingUsable: true,
  };
}

/**
 * Optional future human-invoked bounded probe. Not part of automated
 * acceptance. Must never run from preflight/tests/start.
 */
export const OPTIONAL_TOKEN_CAPABILITY_PROBE_NOTE =
  "A future operator-invoked bounded Cursor `--output-format json` / Codex `--json` probe may prove per-invocation totals; it is not part of TA030 automated acceptance and must not run during preflight.";

export class TokenAccountingUnsupportedError extends Error {
  readonly code = "token_accounting_unsupported" as const;

  constructor(message: string) {
    super(message);
    this.name = "TokenAccountingUnsupportedError";
  }
}

/**
 * Fail closed before Temporal start when maxTotalTokens is requested but
 * either selected backend cannot prove per-invocation totals.
 */
export function assertTokenBudgetSupportedForProfile(input: {
  readonly maxTotalTokens: number | undefined;
  readonly profile: ModelRuntimeProfile;
}): void {
  if (input.maxTotalTokens === undefined) {
    return;
  }
  const capability = profileResourceAccountingCapability(input.profile);
  if (!capability.tokenAccountingUsable) {
    throw new TokenAccountingUnsupportedError(
      `maxTotalTokens requires trusted token accounting on every selected backend (executor=${capability.executor.backend}/${capability.executor.model} tokenAccounting=${capability.executor.tokenAccounting}; reviewer=${capability.reviewer.backend}/${capability.reviewer.model} tokenAccounting=${capability.reviewer.tokenAccounting})`,
    );
  }
}
