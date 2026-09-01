/**
 * Checked aggregation of trusted resource usage (TA030).
 *
 * Overflow and unproven token holes fail closed. Model text cannot enter.
 */

import {
  CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
  EMPTY_CAMPAIGN_RESOURCE_USAGE,
  EMPTY_RUN_TASK_RESOURCE_USAGE,
  MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION,
  PHYSICAL_PROVIDER_INVOCATION_ATTEMPT,
  RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
  type CampaignResourceUsageV1,
  type ModelInvocationResourceUsageV1,
  type RunTaskResourceUsageV1,
} from "../contracts/resource-usage.js";

export class ResourceUsageAggregationError extends Error {
  readonly kind = "resource_usage_aggregation_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "ResourceUsageAggregationError";
  }
}

function fail(message: string): never {
  throw new ResourceUsageAggregationError(message);
}

export function checkedAddNonNegative(
  left: number,
  right: number,
  label: string,
): number {
  if (
    !Number.isSafeInteger(left) ||
    !Number.isSafeInteger(right) ||
    left < 0 ||
    right < 0
  ) {
    fail(`${label}: operands must be non-negative safe integers`);
  }
  const sum = left + right;
  if (!Number.isSafeInteger(sum) || sum < left || sum < right) {
    fail(`${label}: checked addition overflow`);
  }
  return sum;
}

export function unavailableInvocationUsage(): ModelInvocationResourceUsageV1 {
  return {
    schemaVersion: MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: PHYSICAL_PROVIDER_INVOCATION_ATTEMPT,
    tokenUsage: { status: "unavailable" },
  };
}

export function trustedInvocationUsage(input: {
  readonly totalTokens: number;
  readonly inputTokens?: number;
  readonly outputTokens?: number;
  readonly cachedInputTokens?: number;
  readonly reasoningTokens?: number;
}): ModelInvocationResourceUsageV1 {
  if (
    !Number.isSafeInteger(input.totalTokens) ||
    input.totalTokens < 0
  ) {
    fail("trusted totalTokens must be a non-negative safe integer");
  }
  return {
    schemaVersion: MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: PHYSICAL_PROVIDER_INVOCATION_ATTEMPT,
    tokenUsage: {
      status: "trusted",
      totalTokens: input.totalTokens,
      ...(input.inputTokens !== undefined
        ? { inputTokens: input.inputTokens }
        : {}),
      ...(input.outputTokens !== undefined
        ? { outputTokens: input.outputTokens }
        : {}),
      ...(input.cachedInputTokens !== undefined
        ? { cachedInputTokens: input.cachedInputTokens }
        : {}),
      ...(input.reasoningTokens !== undefined
        ? { reasoningTokens: input.reasoningTokens }
        : {}),
    },
  };
}

export function aggregateInvocationUsages(
  invocations: readonly ModelInvocationResourceUsageV1[],
): RunTaskResourceUsageV1 {
  let attempts = 0;
  let trusted = true;
  let totalTokens = 0;
  for (const invocation of invocations) {
    if (
      invocation.schemaVersion !== MODEL_INVOCATION_RESOURCE_USAGE_SCHEMA_VERSION
    ) {
      fail("invocation schemaVersion unsupported");
    }
    if (
      invocation.providerInvocationAttempts !== PHYSICAL_PROVIDER_INVOCATION_ATTEMPT
    ) {
      fail("invocation providerInvocationAttempts must be 1");
    }
    attempts = checkedAddNonNegative(
      attempts,
      invocation.providerInvocationAttempts,
      "providerInvocationAttempts",
    );
    if (invocation.tokenUsage.status === "unavailable") {
      trusted = false;
      continue;
    }
    totalTokens = checkedAddNonNegative(
      totalTokens,
      invocation.tokenUsage.totalTokens,
      "totalTokens",
    );
  }
  if (!trusted) {
    return {
      schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
      providerInvocationAttempts: attempts,
      tokenAccounting: "unavailable",
      totalTokens: null,
    };
  }
  return {
    schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: attempts,
    tokenAccounting: "trusted",
    totalTokens,
  };
}

export function addRunTaskUsage(
  left: RunTaskResourceUsageV1,
  right: ModelInvocationResourceUsageV1,
): RunTaskResourceUsageV1 {
  const attempts = checkedAddNonNegative(
    left.providerInvocationAttempts,
    right.providerInvocationAttempts,
    "runTask.providerInvocationAttempts",
  );
  if (
    left.tokenAccounting === "unavailable" ||
    right.tokenUsage.status === "unavailable"
  ) {
    return {
      schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
      providerInvocationAttempts: attempts,
      tokenAccounting: "unavailable",
      totalTokens: null,
    };
  }
  const totalTokens = checkedAddNonNegative(
    left.totalTokens ?? 0,
    right.tokenUsage.totalTokens,
    "runTask.totalTokens",
  );
  return {
    schemaVersion: RUN_TASK_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: attempts,
    tokenAccounting: "trusted",
    totalTokens,
  };
}

export function addCampaignUsage(
  current: CampaignResourceUsageV1,
  addition: RunTaskResourceUsageV1,
): CampaignResourceUsageV1 {
  const attempts = checkedAddNonNegative(
    current.providerInvocationAttempts,
    addition.providerInvocationAttempts,
    "campaign.providerInvocationAttempts",
  );
  if (
    current.tokenAccounting === "unavailable" ||
    addition.tokenAccounting === "unavailable"
  ) {
    return {
      schemaVersion: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
      providerInvocationAttempts: attempts,
      tokenAccounting: "unavailable",
      totalTokens: null,
    };
  }
  const totalTokens = checkedAddNonNegative(
    current.totalTokens ?? 0,
    addition.totalTokens ?? 0,
    "campaign.totalTokens",
  );
  return {
    schemaVersion: CAMPAIGN_RESOURCE_USAGE_SCHEMA_VERSION,
    providerInvocationAttempts: attempts,
    tokenAccounting: "trusted",
    totalTokens,
  };
}

export function emptyRunTaskResourceUsage(): RunTaskResourceUsageV1 {
  return { ...EMPTY_RUN_TASK_RESOURCE_USAGE };
}

export function emptyCampaignResourceUsage(): CampaignResourceUsageV1 {
  return { ...EMPTY_CAMPAIGN_RESOURCE_USAGE };
}
