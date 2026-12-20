/**
 * Budget capability for intended backends. Provider-spawn counts come from
 * the attempt journals. Successful headless JSON results provide usage for
 * audit. The cap requires coverage of interrupted calls too, where neither
 * CLI guarantees a terminal usage event.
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
      "Cursor headless JSON reports terminal usage; interrupted calls can lack usage",
  };

export const CODEX_RESOURCE_ACCOUNTING_CAPABILITY: BackendResourceAccountingCapability =
  {
    backend: "codex",
    providerInvocationAccounting: "trusted",
    tokenAccounting: "unsupported",
    evidence:
      "codex exec --json reports terminal usage; interrupted calls can lack usage",
  };

export const CLAUDE_RESOURCE_ACCOUNTING_CAPABILITY: BackendResourceAccountingCapability =
  {
    backend: "claude",
    providerInvocationAccounting: "trusted",
    tokenAccounting: "unsupported",
    evidence:
      "claude -p --output-format json reports terminal usage; interrupted calls can lack usage",
  };

export function resourceAccountingCapabilityForBackend(
  backend: ModelRuntimeBackend,
): BackendResourceAccountingCapability {
  switch (backend) {
    case "cursor":
      return CURSOR_RESOURCE_ACCOUNTING_CAPABILITY;
    case "claude":
      return CLAUDE_RESOURCE_ACCOUNTING_CAPABILITY;
    default:
      return CODEX_RESOURCE_ACCOUNTING_CAPABILITY;
  }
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
