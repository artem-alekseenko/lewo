/**
 * Trusted model-resource accounting contracts (TA030).
 *
 * Token totals may only come from backend-owned structured metadata.
 * Unknown/unproven usage is never treated as zero.
 */

export const MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION =
  "model-invocation-resource-usage/1" as const;

export const RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION =
  "run-task-resource-usage/1" as const;

export const CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION =
  "campaign-resource-usage/1" as const;

/** One physical provider launch attempt always contributes exactly 1. */
export const PHYSICAL_PROVIDER_INVOCATION_ATTEMPT = 1 as const;

export type TrustedTokenUsageV1 = {
  readonly status: "trusted";
  readonly totalTokens: number;
  readonly inputTokens?: number;
  readonly outputTokens?: number;
  readonly cachedInputTokens?: number;
  readonly reasoningTokens?: number;
};

export type UnavailableTokenUsageV1 = {
  readonly status: "unavailable";
};

export type TokenUsageV1 = TrustedTokenUsageV1 | UnavailableTokenUsageV1;

/**
 * Per-physical-invocation resource record.
 * `providerInvocationAttempts` is 1 for a claimed/persisted physical attempt.
 */
export interface ModelInvocationResourceUsageV1 {
  readonly schemaVersion: typeof MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION;
  readonly providerInvocationAttempts: typeof PHYSICAL_PROVIDER_INVOCATION_ATTEMPT;
  readonly tokenUsage: TokenUsageV1;
}

/**
 * Aggregated RunTask resource usage across every physical executor/reviewer
 * invocation belonging to that RunTask execution (including failed/timeout/
 * cancelled/spawn_error attempts that TA029 records).
 *
 * If any invocation may have consumed model resources but token usage is
 * unavailable, `tokenAccounting` is `"unavailable"` and `totalTokens` is null.
 * Unknown is never treated as zero.
 */
export interface RunTaskResourceUsageV1 {
  readonly schemaVersion: typeof RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION;
  readonly providerInvocationAttempts: number;
  readonly tokenAccounting: "trusted" | "unavailable";
  readonly totalTokens: number | null;
}

/**
 * Campaign-cumulative usage. Same unavailable semantics as RunTask.
 * Baseline-completed historical product tasks do not count.
 */
export interface CampaignResourceUsageV1 {
  readonly schemaVersion: typeof CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION;
  readonly providerInvocationAttempts: number;
  readonly tokenAccounting: "trusted" | "unavailable";
  readonly totalTokens: number | null;
}

export const EMPTY_CAMPAIGN_RESOURCE_USAGE: CampaignResourceUsageV1 = {
  schemaVersion: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
  providerInvocationAttempts: 0,
  tokenAccounting: "trusted",
  totalTokens: 0,
};

export const EMPTY_RUN_TASK_RESOURCE_USAGE: RunTaskResourceUsageV1 = {
  schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
  providerInvocationAttempts: 0,
  tokenAccounting: "trusted",
  totalTokens: 0,
};
