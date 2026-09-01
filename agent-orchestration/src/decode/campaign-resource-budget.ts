import {
  CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
  MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
  MAX_STOP_THRESHOLD_BASIS_POINTS,
  MAX_TOTAL_TOKENS_BOUND,
  MIN_STOP_THRESHOLD_BASIS_POINTS,
  brandCampaignResourceBudgetDigest,
  isCampaignResourceBudgetDigest,
  type CampaignResourceBudgetPolicyV1,
  type CampaignResourceBudgetStateV1,
  type DevelopmentRunResourceBudgetStatus,
  type ResourceBudgetAccountingStatus,
  type ResourceBudgetExhaustedDimension,
  type ResourceBudgetThresholdDimension,
  type SetDevelopmentRunBudgetCapInput,
} from "../contracts/campaign-resource-budget.js";
import {
  assertCampaignResourceBudgetPolicy,
  continuationThresholdUnits,
  remainingToHardCap,
  remainingToThreshold,
} from "../pure/campaign-resource-budget.js";
import { CampaignResourceBudgetError } from "../pure/campaign-resource-budget.js";
import { decodeCampaignResourceUsage } from "./resource-usage.js";
import { decodeSafeNonNegativeInteger } from "./resource-usage.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

const POLICY_ALLOWED_KEYS = [
  "schemaVersion",
  "maxProviderInvocationAttempts",
  "maxTotalTokens",
  "stopThresholdBasisPoints",
] as const;

const FORBIDDEN_POLICY_KEYS = [
  "providerInvocationAttempts",
  "totalTokens",
  "tokenAccounting",
  "usage",
  "consumed",
  "exhaustedDimensions",
  "thresholdReachedDimensions",
  "accountingStatus",
  "planDigest",
  "taskKey",
  "phaseKey",
  "runtimeIdentity",
  "requiredRuntimeIdentity",
  "prompt",
  "credentials",
] as const;

function decodeOptionalPositiveCap(
  value: unknown,
  label: string,
  max: number,
): number {
  if (typeof value === "string" || typeof value === "boolean") {
    failDecode(`${label}: must be a number, not a string/boolean`);
  }
  if (typeof value !== "number" || Number.isNaN(value) || !Number.isFinite(value)) {
    failDecode(`${label}: must be a finite number`);
  }
  if (!Number.isInteger(value) || !Number.isSafeInteger(value)) {
    failDecode(`${label}: must be a safe integer`);
  }
  if (value <= 0) {
    failDecode(`${label}: must be >= 1`);
  }
  if (value > max) {
    failDecode(`${label}: must be <= ${max}`);
  }
  return value;
}

function decodeStopThresholdBasisPoints(
  value: unknown,
  label: string,
): number {
  if (typeof value === "string" || typeof value === "boolean") {
    failDecode(`${label}: must be a number, not a string/boolean`);
  }
  if (typeof value !== "number" || Number.isNaN(value) || !Number.isFinite(value)) {
    failDecode(`${label}: must be a finite number`);
  }
  if (!Number.isInteger(value) || !Number.isSafeInteger(value)) {
    failDecode(`${label}: must be a safe integer`);
  }
  if (value < MIN_STOP_THRESHOLD_BASIS_POINTS) {
    failDecode(
      `${label}: must be >= ${MIN_STOP_THRESHOLD_BASIS_POINTS}`,
    );
  }
  if (value > MAX_STOP_THRESHOLD_BASIS_POINTS) {
    failDecode(
      `${label}: must be <= ${MAX_STOP_THRESHOLD_BASIS_POINTS}`,
    );
  }
  return value;
}

function decodeNullableNonNegativeInteger(
  value: unknown,
  label: string,
): number | null {
  if (value === null) {
    return null;
  }
  return decodeSafeNonNegativeInteger(value, label);
}

export function decodeCampaignResourceBudgetPolicy(
  value: unknown,
  label = "CampaignResourceBudgetPolicyV1",
): CampaignResourceBudgetPolicyV1 {
  assertObject(value, label);
  for (const banned of FORBIDDEN_POLICY_KEYS) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  for (const key of Object.keys(value)) {
    if (!(POLICY_ALLOWED_KEYS as readonly string[]).includes(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  if (!("schemaVersion" in value)) {
    failDecode(`${label}: missing field schemaVersion`);
  }
  if (value.schemaVersion !== CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION) {
    failDecode(
      `${label}.schemaVersion: must be ${CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION}`,
    );
  }
  if (!("stopThresholdBasisPoints" in value)) {
    failDecode(`${label}: missing field stopThresholdBasisPoints`);
  }
  const policy: CampaignResourceBudgetPolicyV1 = {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    ...(value.maxProviderInvocationAttempts !== undefined
      ? {
          maxProviderInvocationAttempts: decodeOptionalPositiveCap(
            value.maxProviderInvocationAttempts,
            `${label}.maxProviderInvocationAttempts`,
            MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
          ),
        }
      : {}),
    ...(value.maxTotalTokens !== undefined
      ? {
          maxTotalTokens: decodeOptionalPositiveCap(
            value.maxTotalTokens,
            `${label}.maxTotalTokens`,
            MAX_TOTAL_TOKENS_BOUND,
          ),
        }
      : {}),
    stopThresholdBasisPoints: decodeStopThresholdBasisPoints(
      value.stopThresholdBasisPoints,
      `${label}.stopThresholdBasisPoints`,
    ),
  };
  try {
    assertCampaignResourceBudgetPolicy(policy);
  } catch (error) {
    failDecode(
      `${label}: ${error instanceof CampaignResourceBudgetError ? error.message : "invalid policy"}`,
    );
  }
  return policy;
}

export function decodeOptionalCampaignResourceBudgetPolicy(
  value: Record<string, unknown>,
  label: string,
): CampaignResourceBudgetPolicyV1 | null | undefined {
  if (!("resourceBudgetPolicy" in value)) {
    return undefined;
  }
  if (value.resourceBudgetPolicy === null) {
    return null;
  }
  return decodeCampaignResourceBudgetPolicy(
    value.resourceBudgetPolicy,
    `${label}.resourceBudgetPolicy`,
  );
}

const STATE_KEYS = [
  "schemaVersion",
  "initialPolicy",
  "currentPolicy",
  "policyRevision",
  "policyDigest",
  "usage",
  "lastCountedChild",
] as const;

export function decodeCampaignResourceBudgetState(
  value: unknown,
  label = "CampaignResourceBudgetStateV1",
): CampaignResourceBudgetStateV1 {
  assertObject(value, label);
  for (const banned of [
    "planDigest",
    "taskKey",
    "phaseKey",
    "requiredRuntimeIdentity",
    "consumed",
    "prompt",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  assertExactKeys(value, STATE_KEYS, label);
  if (value.schemaVersion !== CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION) {
    failDecode(
      `${label}.schemaVersion: must be ${CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION}`,
    );
  }
  const policyRevision = decodeSafeNonNegativeInteger(
    value.policyRevision,
    `${label}.policyRevision`,
  );
  if (!isCampaignResourceBudgetDigest(value.policyDigest)) {
    failDecode(`${label}.policyDigest: not canonical campaign-resource-budget digest`);
  }
  let lastCountedChild: CampaignResourceBudgetStateV1["lastCountedChild"] = null;
  if (value.lastCountedChild !== null) {
    assertObject(value.lastCountedChild, `${label}.lastCountedChild`);
    assertExactKeys(
      value.lastCountedChild,
      ["workflowId", "firstExecutionRunId"],
      `${label}.lastCountedChild`,
    );
    if (typeof value.lastCountedChild.workflowId !== "string") {
      failDecode(`${label}.lastCountedChild.workflowId: must be string`);
    }
    if (typeof value.lastCountedChild.firstExecutionRunId !== "string") {
      failDecode(
        `${label}.lastCountedChild.firstExecutionRunId: must be string`,
      );
    }
    lastCountedChild = {
      workflowId: value.lastCountedChild.workflowId,
      firstExecutionRunId: value.lastCountedChild.firstExecutionRunId,
    };
  }
  return {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
    initialPolicy: decodeCampaignResourceBudgetPolicy(
      value.initialPolicy,
      `${label}.initialPolicy`,
    ),
    currentPolicy: decodeCampaignResourceBudgetPolicy(
      value.currentPolicy,
      `${label}.currentPolicy`,
    ),
    policyRevision,
    policyDigest: brandCampaignResourceBudgetDigest(value.policyDigest),
    usage: decodeCampaignResourceUsage(value.usage, `${label}.usage`),
    lastCountedChild,
  };
}

const POLICY_UPDATE_KEYS = [
  "schemaVersion",
  "maxProviderInvocationAttempts",
  "maxTotalTokens",
  "stopThresholdBasisPoints",
] as const;

export function decodeSetDevelopmentRunBudgetCapInput(
  value: unknown,
  label = "SetDevelopmentRunBudgetCapInput",
): SetDevelopmentRunBudgetCapInput {
  assertObject(value, label);
  for (const banned of [
    "usage",
    "consumed",
    "providerInvocationAttempts",
    "totalTokens",
    "tokenAccounting",
    "planDigest",
    "taskKey",
    "phaseKey",
    "requiredRuntimeIdentity",
    "orchestrationPolicyVersion",
    "policyVersion",
    "completed",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: forbidden field ${banned}`);
    }
  }
  for (const key of Object.keys(value)) {
    if (!(POLICY_UPDATE_KEYS as readonly string[]).includes(key)) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  if (value.schemaVersion !== CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION) {
    failDecode(
      `${label}.schemaVersion: must be ${CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION}`,
    );
  }
  const update: SetDevelopmentRunBudgetCapInput = {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
    ...(value.maxProviderInvocationAttempts !== undefined
      ? {
          maxProviderInvocationAttempts: decodeOptionalPositiveCap(
            value.maxProviderInvocationAttempts,
            `${label}.maxProviderInvocationAttempts`,
            MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
          ),
        }
      : {}),
    ...(value.maxTotalTokens !== undefined
      ? {
          maxTotalTokens: decodeOptionalPositiveCap(
            value.maxTotalTokens,
            `${label}.maxTotalTokens`,
            MAX_TOTAL_TOKENS_BOUND,
          ),
        }
      : {}),
    ...(value.stopThresholdBasisPoints !== undefined
      ? {
          stopThresholdBasisPoints: decodeStopThresholdBasisPoints(
            value.stopThresholdBasisPoints,
            `${label}.stopThresholdBasisPoints`,
          ),
        }
      : {}),
  };
  if (
    update.maxProviderInvocationAttempts === undefined &&
    update.maxTotalTokens === undefined &&
    update.stopThresholdBasisPoints === undefined
  ) {
    failDecode(`${label}: at least one mutable policy field is required`);
  }
  return update;
}

const BUDGET_DIMENSIONS = new Set<ResourceBudgetExhaustedDimension>([
  "provider_invocations",
  "total_tokens",
]);

function decodeBudgetDimensions(
  value: unknown,
  label: string,
): readonly ResourceBudgetExhaustedDimension[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be array`);
  }
  const dims: ResourceBudgetExhaustedDimension[] = [];
  for (const dim of value) {
    if (
      typeof dim !== "string" ||
      !BUDGET_DIMENSIONS.has(dim as ResourceBudgetExhaustedDimension)
    ) {
      failDecode(`${label}: unknown dimension`);
    }
    dims.push(dim as ResourceBudgetExhaustedDimension);
  }
  return dims;
}

function decodeNullableCap(
  value: unknown,
  label: string,
  max: number,
): number | null {
  if (value === null) {
    return null;
  }
  return decodeOptionalPositiveCap(value, label, max);
}

export function decodeDevelopmentRunResourceBudgetStatus(
  value: unknown,
  label = "resourceBudget",
): DevelopmentRunResourceBudgetStatus {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "policy",
      "usage",
      "continuationThreshold",
      "remainingToThreshold",
      "remainingToHardCap",
      "thresholdReachedDimensions",
      "exhaustedDimensions",
      "accountingStatus",
    ],
    label,
  );
  assertObject(value.policy, `${label}.policy`);
  assertExactKeys(
    value.policy,
    [
      "maxProviderInvocationAttempts",
      "maxTotalTokens",
      "stopThresholdBasisPoints",
      "digest",
      "policyRevision",
    ],
    `${label}.policy`,
  );
  const maxInv = decodeNullableCap(
    value.policy.maxProviderInvocationAttempts,
    `${label}.policy.maxProviderInvocationAttempts`,
    MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
  );
  const maxTokens = decodeNullableCap(
    value.policy.maxTotalTokens,
    `${label}.policy.maxTotalTokens`,
    MAX_TOTAL_TOKENS_BOUND,
  );
  const stopThresholdBasisPoints = decodeStopThresholdBasisPoints(
    value.policy.stopThresholdBasisPoints,
    `${label}.policy.stopThresholdBasisPoints`,
  );
  if (!isCampaignResourceBudgetDigest(value.policy.digest)) {
    failDecode(`${label}.policy.digest: not canonical`);
  }
  const policyRevision = decodeSafeNonNegativeInteger(
    value.policy.policyRevision,
    `${label}.policy.policyRevision`,
  );
  assertObject(value.usage, `${label}.usage`);
  assertExactKeys(
    value.usage,
    ["providerInvocationAttempts", "tokenAccounting", "totalTokens"],
    `${label}.usage`,
  );
  const providerInvocationAttempts = decodeSafeNonNegativeInteger(
    value.usage.providerInvocationAttempts,
    `${label}.usage.providerInvocationAttempts`,
  );
  if (
    value.usage.tokenAccounting !== "trusted" &&
    value.usage.tokenAccounting !== "unavailable"
  ) {
    failDecode(`${label}.usage.tokenAccounting: must be trusted or unavailable`);
  }
  const totalTokens =
    value.usage.totalTokens === null
      ? null
      : decodeSafeNonNegativeInteger(
          value.usage.totalTokens,
          `${label}.usage.totalTokens`,
        );
  if (value.usage.tokenAccounting === "trusted" && totalTokens === null) {
    failDecode(`${label}.usage: trusted requires non-null totalTokens`);
  }
  if (value.usage.tokenAccounting === "unavailable" && totalTokens !== null) {
    failDecode(`${label}.usage: unavailable requires totalTokens=null`);
  }

  function decodePair(
    raw: unknown,
    pairLabel: string,
  ): { providerInvocationAttempts: number | null; totalTokens: number | null } {
    assertObject(raw, pairLabel);
    assertExactKeys(
      raw,
      ["providerInvocationAttempts", "totalTokens"],
      pairLabel,
    );
    const inv = decodeNullableNonNegativeInteger(
      raw.providerInvocationAttempts,
      `${pairLabel}.providerInvocationAttempts`,
    );
    const tok = decodeNullableNonNegativeInteger(
      raw.totalTokens,
      `${pairLabel}.totalTokens`,
    );
    return { providerInvocationAttempts: inv, totalTokens: tok };
  }

  const continuationThreshold = decodePair(
    value.continuationThreshold,
    `${label}.continuationThreshold`,
  );
  const remainingToThresholdStatus = decodePair(
    value.remainingToThreshold,
    `${label}.remainingToThreshold`,
  );
  const remainingToHardCapStatus = decodePair(
    value.remainingToHardCap,
    `${label}.remainingToHardCap`,
  );
  const exhausted = decodeBudgetDimensions(
    value.exhaustedDimensions,
    `${label}.exhaustedDimensions`,
  );
  const thresholdReached = decodeBudgetDimensions(
    value.thresholdReachedDimensions,
    `${label}.thresholdReachedDimensions`,
  ) as readonly ResourceBudgetThresholdDimension[];
  if (
    value.accountingStatus !== "ok" &&
    value.accountingStatus !== "unproven"
  ) {
    failDecode(`${label}.accountingStatus: must be ok or unproven`);
  }
  void continuationThresholdUnits;
  void remainingToThreshold;
  void remainingToHardCap;
  return {
    policy: {
      maxProviderInvocationAttempts: maxInv,
      maxTotalTokens: maxTokens,
      stopThresholdBasisPoints,
      digest: brandCampaignResourceBudgetDigest(value.policy.digest),
      policyRevision,
    },
    usage: {
      providerInvocationAttempts,
      tokenAccounting: value.usage.tokenAccounting,
      totalTokens,
    },
    continuationThreshold,
    remainingToThreshold: remainingToThresholdStatus,
    remainingToHardCap: remainingToHardCapStatus,
    thresholdReachedDimensions: thresholdReached,
    exhaustedDimensions: exhausted,
    accountingStatus: value.accountingStatus as ResourceBudgetAccountingStatus,
  };
}
