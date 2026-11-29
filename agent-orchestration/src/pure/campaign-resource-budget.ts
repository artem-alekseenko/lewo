/**
 * Campaign resource-budget policy decode, digest, exhaustion, threshold,
 * and absolute policy mutation.
 *
 * Workflow-sandbox safe (pure + @noble/hashes). No filesystem / provider
 * calls. Never reads control-plane default constants.
 */

import { sha256 } from "@noble/hashes/sha2.js";
import {
  CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS,
  CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX,
  CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
  MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
  MAX_STOP_THRESHOLD_BASIS_POINTS,
  MAX_TOTAL_TOKENS_BOUND,
  MIN_STOP_THRESHOLD_BASIS_POINTS,
  brandCampaignResourceBudgetDigest,
  type CampaignResourceBudgetDigest,
  type CampaignResourceBudgetPolicyV1,
  type CampaignResourceBudgetStateV1,
  type ResourceBudgetAccountingStatus,
  type ResourceBudgetExhaustedDimension,
  type ResourceBudgetThresholdDimension,
  type SetDevelopmentRunBudgetCapInput,
  type SetDevelopmentRunBudgetCapResult,
  type DevelopmentRunResourceBudgetStatus,
} from "../contracts/campaign-resource-budget.js";
import {
  EMPTY_CAMPAIGN_RESOURCE_USAGE,
  type CampaignResourceUsageV1,
  type RunTaskResourceUsageV1,
} from "../contracts/resource-usage.js";
import { addCampaignUsage } from "./resource-usage.js";

export class CampaignResourceBudgetError extends Error {
  readonly kind = "campaign_resource_budget_invalid" as const;

  constructor(message: string) {
    super(message);
    this.name = "CampaignResourceBudgetError";
  }
}

function fail(message: string): never {
  throw new CampaignResourceBudgetError(message);
}

function toHex(bytes: Uint8Array): string {
  let out = "";
  for (const b of bytes) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

function assertPositiveSafeIntegerInRange(
  value: number,
  min: number,
  max: number,
  label: string,
): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value)
  ) {
    fail(`${label}: must be a safe integer`);
  }
  if (value < min || value > max) {
    fail(`${label}: must be in ${min}..${max}`);
  }
  return value;
}

/**
 * Fail-closed multiplication for threshold arithmetic.
 * Canonical cap/bps bounds stay inside Number.MAX_SAFE_INTEGER; overflow
 * of unexpected operands is never wrapped.
 */
export function checkedMultiply(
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
  if (left === 0 || right === 0) {
    return 0;
  }
  if (right > 0 && left > Math.floor(Number.MAX_SAFE_INTEGER / right)) {
    fail(`${label}: checked multiplication overflow`);
  }
  const product = left * right;
  if (!Number.isSafeInteger(product)) {
    fail(`${label}: checked multiplication overflow`);
  }
  return product;
}

export function assertStopThresholdBasisPoints(value: number): number {
  return assertPositiveSafeIntegerInRange(
    value,
    MIN_STOP_THRESHOLD_BASIS_POINTS,
    MAX_STOP_THRESHOLD_BASIS_POINTS,
    "stopThresholdBasisPoints",
  );
}

/**
 * Authoritative integer comparison:
 *   consumed * 10000 >= hardCap * stopThresholdBasisPoints
 */
export function consumptionReachesStopThreshold(
  consumed: number,
  hardCap: number,
  stopThresholdBasisPoints: number,
): boolean {
  if (
    !Number.isSafeInteger(consumed) ||
    consumed < 0 ||
    !Number.isSafeInteger(hardCap) ||
    hardCap < 1
  ) {
    fail("threshold comparison: consumed/hardCap must be safe integers");
  }
  assertStopThresholdBasisPoints(stopThresholdBasisPoints);
  const left = checkedMultiply(
    consumed,
    CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS,
    "threshold comparison consumed",
  );
  const right = checkedMultiply(
    hardCap,
    stopThresholdBasisPoints,
    "threshold comparison cap",
  );
  return left >= right;
}

/**
 * Smallest integer consumption at which the threshold is reached:
 *   ceil(hardCap * bps / 10000) via integer arithmetic.
 */
export function continuationThresholdUnits(
  hardCap: number,
  stopThresholdBasisPoints: number,
): number {
  if (!Number.isSafeInteger(hardCap) || hardCap < 1) {
    fail("continuationThresholdUnits: hardCap must be a positive safe integer");
  }
  assertStopThresholdBasisPoints(stopThresholdBasisPoints);
  const product = checkedMultiply(
    hardCap,
    stopThresholdBasisPoints,
    "continuationThresholdUnits",
  );
  return Math.floor(
    (product + (CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS - 1)) /
      CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS,
  );
}

export function remainingToThreshold(
  consumed: number,
  hardCap: number,
  stopThresholdBasisPoints: number,
): number {
  const units = continuationThresholdUnits(hardCap, stopThresholdBasisPoints);
  if (!Number.isSafeInteger(consumed) || consumed < 0) {
    fail("remainingToThreshold: consumed must be a non-negative safe integer");
  }
  return consumed >= units ? 0 : units - consumed;
}

export function remainingToHardCap(consumed: number, hardCap: number): number {
  if (
    !Number.isSafeInteger(consumed) ||
    consumed < 0 ||
    !Number.isSafeInteger(hardCap) ||
    hardCap < 1
  ) {
    fail("remainingToHardCap: operands must be safe integers");
  }
  return consumed >= hardCap ? 0 : hardCap - consumed;
}

/**
 * Canonical JSON for digest: explicit key order, omitted unset dimensions,
 * trailing newline. Includes stopThresholdBasisPoints. Does not include usage.
 */
export function canonicalizeCampaignResourceBudgetPolicy(
  policy: CampaignResourceBudgetPolicyV1,
): string {
  const parts = [
    `"schemaVersion":${JSON.stringify(CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION)}`,
  ];
  if (policy.maxProviderInvocationAttempts !== undefined) {
    parts.push(
      `"maxProviderInvocationAttempts":${policy.maxProviderInvocationAttempts}`,
    );
  }
  if (policy.maxTotalTokens !== undefined) {
    parts.push(`"maxTotalTokens":${policy.maxTotalTokens}`);
  }
  parts.push(
    `"stopThresholdBasisPoints":${policy.stopThresholdBasisPoints}`,
  );
  return `{${parts.join(",")}}\n`;
}

export function digestCampaignResourceBudgetPolicy(
  policy: CampaignResourceBudgetPolicyV1,
): CampaignResourceBudgetDigest {
  const canonical = canonicalizeCampaignResourceBudgetPolicy(policy);
  const hex = toHex(sha256(new TextEncoder().encode(canonical)));
  return brandCampaignResourceBudgetDigest(
    `${CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX}${hex}`,
  );
}

export function assertCampaignResourceBudgetPolicy(
  policy: CampaignResourceBudgetPolicyV1,
): void {
  if (policy.schemaVersion !== CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION) {
    fail("policy.schemaVersion unsupported");
  }
  const hasInvocations = policy.maxProviderInvocationAttempts !== undefined;
  const hasTokens = policy.maxTotalTokens !== undefined;
  if (!hasInvocations && !hasTokens) {
    fail("policy must configure at least one budget dimension");
  }
  if (hasInvocations) {
    assertPositiveSafeIntegerInRange(
      policy.maxProviderInvocationAttempts!,
      1,
      MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
      "maxProviderInvocationAttempts",
    );
  }
  if (hasTokens) {
    assertPositiveSafeIntegerInRange(
      policy.maxTotalTokens!,
      1,
      MAX_TOTAL_TOKENS_BOUND,
      "maxTotalTokens",
    );
  }
  assertStopThresholdBasisPoints(policy.stopThresholdBasisPoints);
}

export function remainingInvocations(
  max: number | undefined,
  consumed: number,
): number | null {
  if (max === undefined) {
    return null;
  }
  return remainingToHardCap(consumed, max);
}

export function remainingTokens(
  max: number | undefined,
  usage: CampaignResourceUsageV1,
): number | null {
  if (max === undefined) {
    return null;
  }
  if (usage.tokenAccounting !== "trusted" || usage.totalTokens === null) {
    return null;
  }
  return remainingToHardCap(usage.totalTokens, max);
}

export function exhaustedDimensionsFor(
  policy: CampaignResourceBudgetPolicyV1,
  usage: CampaignResourceUsageV1,
): readonly ResourceBudgetExhaustedDimension[] {
  const exhausted: ResourceBudgetExhaustedDimension[] = [];
  if (
    policy.maxProviderInvocationAttempts !== undefined &&
    usage.providerInvocationAttempts >= policy.maxProviderInvocationAttempts
  ) {
    exhausted.push("provider_invocations");
  }
  if (
    policy.maxTotalTokens !== undefined &&
    usage.tokenAccounting === "trusted" &&
    usage.totalTokens !== null &&
    usage.totalTokens >= policy.maxTotalTokens
  ) {
    exhausted.push("total_tokens");
  }
  return exhausted;
}

export function thresholdReachedDimensionsFor(
  policy: CampaignResourceBudgetPolicyV1,
  usage: CampaignResourceUsageV1,
): readonly ResourceBudgetThresholdDimension[] {
  const reached: ResourceBudgetThresholdDimension[] = [];
  const exhausted = new Set(exhaustedDimensionsFor(policy, usage));
  if (
    policy.maxProviderInvocationAttempts !== undefined &&
    !exhausted.has("provider_invocations") &&
    consumptionReachesStopThreshold(
      usage.providerInvocationAttempts,
      policy.maxProviderInvocationAttempts,
      policy.stopThresholdBasisPoints,
    )
  ) {
    reached.push("provider_invocations");
  }
  if (
    policy.maxTotalTokens !== undefined &&
    usage.tokenAccounting === "trusted" &&
    usage.totalTokens !== null &&
    !exhausted.has("total_tokens") &&
    consumptionReachesStopThreshold(
      usage.totalTokens,
      policy.maxTotalTokens,
      policy.stopThresholdBasisPoints,
    )
  ) {
    reached.push("total_tokens");
  }
  return reached;
}

export function accountingStatusFor(
  policy: CampaignResourceBudgetPolicyV1,
  usage: CampaignResourceUsageV1,
): ResourceBudgetAccountingStatus {
  if (
    policy.maxTotalTokens !== undefined &&
    usage.tokenAccounting === "unavailable"
  ) {
    return "unproven";
  }
  return "ok";
}

export type CampaignResourceContinuationDecision =
  | { readonly kind: "continue" }
  | {
      readonly kind: "pause";
      readonly reason: "resource_accounting_unproven";
      readonly accountingStatus: "unproven";
    }
  | {
      readonly kind: "pause";
      readonly reason: "resource_budget_exhausted";
      readonly exhaustedDimensions: readonly ResourceBudgetExhaustedDimension[];
      readonly accountingStatus: "ok";
    }
  | {
      readonly kind: "pause";
      readonly reason: "resource_budget_threshold_reached";
      readonly thresholdReachedDimensions: readonly ResourceBudgetThresholdDimension[];
      readonly accountingStatus: "ok";
    };

/**
 * Post-settlement resource continuation. Caller has already proven a next
 * eligible task exists. Do not call when next is none (campaign completes).
 *
 * Precedence: accounting proof, hard-cap exhaustion, safety threshold.
 */
export function evaluateCampaignResourceContinuation(input: {
  readonly policy: CampaignResourceBudgetPolicyV1 | null;
  readonly usage: CampaignResourceUsageV1;
}): CampaignResourceContinuationDecision {
  if (input.policy === null) {
    return { kind: "continue" };
  }
  if (accountingStatusFor(input.policy, input.usage) === "unproven") {
    return {
      kind: "pause",
      reason: "resource_accounting_unproven",
      accountingStatus: "unproven",
    };
  }
  const exhausted = exhaustedDimensionsFor(input.policy, input.usage);
  if (exhausted.length > 0) {
    return {
      kind: "pause",
      reason: "resource_budget_exhausted",
      exhaustedDimensions: exhausted,
      accountingStatus: "ok",
    };
  }
  const thresholdReached = thresholdReachedDimensionsFor(
    input.policy,
    input.usage,
  );
  if (thresholdReached.length > 0) {
    return {
      kind: "pause",
      reason: "resource_budget_threshold_reached",
      thresholdReachedDimensions: thresholdReached,
      accountingStatus: "ok",
    };
  }
  return { kind: "continue" };
}

/**
 * Single resource-budget resume eligibility rule.
 * Cap/threshold updates cannot repair missing historical telemetry: unproven
 * accounting keeps resumeAllowed=false.
 */
export function resourceBudgetResumeAllowed(
  policy: CampaignResourceBudgetPolicyV1,
  usage: CampaignResourceUsageV1,
): boolean {
  return (
    accountingStatusFor(policy, usage) === "ok" &&
    exhaustedDimensionsFor(policy, usage).length === 0 &&
    thresholdReachedDimensionsFor(policy, usage).length === 0
  );
}

export type FoldSettledRunTaskUsageResult =
  | { readonly kind: "ok"; readonly budget: CampaignResourceBudgetStateV1 }
  | {
      readonly kind: "already_counted";
      readonly budget: CampaignResourceBudgetStateV1;
    }
  | { readonly kind: "missing_required_usage" };

/**
 * Fold a settled RunTask's trusted resourceUsage into campaign budget state.
 *
 * Budget-enabled campaigns require an exact TA030-native resourceUsage field.
 * Missing usage is a contract violation — never synthesized as zero.
 */
export function foldSettledRunTaskUsage(input: {
  readonly budget: CampaignResourceBudgetStateV1;
  readonly childResourceUsage: RunTaskResourceUsageV1 | undefined;
  readonly workflowId: string;
  readonly firstExecutionRunId: string;
}): FoldSettledRunTaskUsageResult {
  const { budget, childResourceUsage, workflowId, firstExecutionRunId } =
    input;
  if (
    budget.lastCountedChild !== null &&
    budget.lastCountedChild.workflowId === workflowId &&
    budget.lastCountedChild.firstExecutionRunId === firstExecutionRunId
  ) {
    return { kind: "already_counted", budget };
  }
  if (childResourceUsage === undefined) {
    return { kind: "missing_required_usage" };
  }
  return {
    kind: "ok",
    budget: {
      ...budget,
      usage: addCampaignUsage(budget.usage, childResourceUsage),
      lastCountedChild: { workflowId, firstExecutionRunId },
    },
  };
}

export function freezeInitialBudgetState(
  policy: CampaignResourceBudgetPolicyV1,
): CampaignResourceBudgetStateV1 {
  assertCampaignResourceBudgetPolicy(policy);
  return {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION,
    initialPolicy: policy,
    currentPolicy: policy,
    policyRevision: 0,
    policyDigest: digestCampaignResourceBudgetPolicy(policy),
    usage: { ...EMPTY_CAMPAIGN_RESOURCE_USAGE },
    lastCountedChild: null,
  };
}

function policyHasDimension(
  policy: CampaignResourceBudgetPolicyV1,
  dimension: "invocations" | "tokens",
): boolean {
  return dimension === "invocations"
    ? policy.maxProviderInvocationAttempts !== undefined
    : policy.maxTotalTokens !== undefined;
}

export function applyAbsoluteBudgetCapUpdate(input: {
  readonly state: CampaignResourceBudgetStateV1;
  readonly update: SetDevelopmentRunBudgetCapInput;
}): SetDevelopmentRunBudgetCapResult {
  const { state, update } = input;
  if (
    update.schemaVersion !== CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION
  ) {
    return {
      kind: "rejected",
      code: "invalid_payload",
      message: "unsupported policy-update schemaVersion",
    };
  }
  const current = state.currentPolicy;
  const nextInv =
    update.maxProviderInvocationAttempts !== undefined
      ? update.maxProviderInvocationAttempts
      : current.maxProviderInvocationAttempts;
  const nextTokens =
    update.maxTotalTokens !== undefined
      ? update.maxTotalTokens
      : current.maxTotalTokens;
  const nextThreshold =
    update.stopThresholdBasisPoints !== undefined
      ? update.stopThresholdBasisPoints
      : current.stopThresholdBasisPoints;

  if (
    update.maxProviderInvocationAttempts === undefined &&
    update.maxTotalTokens === undefined &&
    update.stopThresholdBasisPoints === undefined
  ) {
    return {
      kind: "rejected",
      code: "invalid_payload",
      message: "policy update must include at least one mutable field",
    };
  }

  if (
    !policyHasDimension(current, "invocations") &&
    update.maxProviderInvocationAttempts !== undefined
  ) {
    return {
      kind: "rejected",
      code: "dimension_introduce_forbidden",
      message: "cannot introduce maxProviderInvocationAttempts mid-campaign",
    };
  }
  if (
    !policyHasDimension(current, "tokens") &&
    update.maxTotalTokens !== undefined
  ) {
    return {
      kind: "rejected",
      code: "dimension_introduce_forbidden",
      message: "cannot introduce maxTotalTokens mid-campaign",
    };
  }
  if (
    policyHasDimension(current, "invocations") &&
    nextInv === undefined
  ) {
    return {
      kind: "rejected",
      code: "dimension_disable_forbidden",
      message: "cannot disable maxProviderInvocationAttempts",
    };
  }
  if (policyHasDimension(current, "tokens") && nextTokens === undefined) {
    return {
      kind: "rejected",
      code: "dimension_disable_forbidden",
      message: "cannot disable maxTotalTokens",
    };
  }

  try {
    if (nextInv !== undefined) {
      assertPositiveSafeIntegerInRange(
        nextInv,
        1,
        MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
        "maxProviderInvocationAttempts",
      );
    }
    if (nextTokens !== undefined) {
      assertPositiveSafeIntegerInRange(
        nextTokens,
        1,
        MAX_TOTAL_TOKENS_BOUND,
        "maxTotalTokens",
      );
    }
    assertStopThresholdBasisPoints(nextThreshold);
  } catch (error) {
    return {
      kind: "rejected",
      code: "invalid_payload",
      message:
        error instanceof Error ? error.message : "invalid policy integer",
    };
  }

  if (
    current.maxProviderInvocationAttempts !== undefined &&
    nextInv !== undefined &&
    nextInv < current.maxProviderInvocationAttempts
  ) {
    return {
      kind: "rejected",
      code: "cap_decrease_forbidden",
      message: "maxProviderInvocationAttempts may only stay equal or increase",
    };
  }
  if (
    current.maxTotalTokens !== undefined &&
    nextTokens !== undefined &&
    nextTokens < current.maxTotalTokens
  ) {
    return {
      kind: "rejected",
      code: "cap_decrease_forbidden",
      message: "maxTotalTokens may only stay equal or increase",
    };
  }

  const nextPolicy: CampaignResourceBudgetPolicyV1 = {
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    ...(nextInv !== undefined
      ? { maxProviderInvocationAttempts: nextInv }
      : {}),
    ...(nextTokens !== undefined ? { maxTotalTokens: nextTokens } : {}),
    stopThresholdBasisPoints: nextThreshold,
  };
  const equal =
    nextPolicy.maxProviderInvocationAttempts ===
      current.maxProviderInvocationAttempts &&
    nextPolicy.maxTotalTokens === current.maxTotalTokens &&
    nextPolicy.stopThresholdBasisPoints === current.stopThresholdBasisPoints;
  const exhausted = exhaustedDimensionsFor(nextPolicy, state.usage);
  const thresholdReached = thresholdReachedDimensionsFor(
    nextPolicy,
    state.usage,
  );
  const resumeAllowed = resourceBudgetResumeAllowed(nextPolicy, state.usage);
  return {
    kind: "applied",
    currentPolicy: nextPolicy,
    policyRevision: equal ? state.policyRevision : state.policyRevision + 1,
    resumeAllowed,
    exhaustedDimensions: exhausted,
    thresholdReachedDimensions: thresholdReached,
    noop: equal,
  };
}

export function toResourceBudgetStatus(input: {
  readonly state: CampaignResourceBudgetStateV1;
}): DevelopmentRunResourceBudgetStatus {
  const { state } = input;
  const policy = state.currentPolicy;
  const usage = state.usage;
  const exhausted = exhaustedDimensionsFor(policy, usage);
  const thresholdReached = thresholdReachedDimensionsFor(policy, usage);
  const invCap = policy.maxProviderInvocationAttempts;
  const tokenCap = policy.maxTotalTokens;
  const invThreshold =
    invCap === undefined
      ? null
      : continuationThresholdUnits(invCap, policy.stopThresholdBasisPoints);
  const tokenThreshold =
    tokenCap === undefined
      ? null
      : continuationThresholdUnits(tokenCap, policy.stopThresholdBasisPoints);
  const remainingInvThreshold =
    invCap === undefined
      ? null
      : remainingToThreshold(
          usage.providerInvocationAttempts,
          invCap,
          policy.stopThresholdBasisPoints,
        );
  const remainingTokThreshold =
    tokenCap === undefined ||
    usage.tokenAccounting !== "trusted" ||
    usage.totalTokens === null
      ? null
      : remainingToThreshold(
          usage.totalTokens,
          tokenCap,
          policy.stopThresholdBasisPoints,
        );
  return {
    policy: {
      maxProviderInvocationAttempts: invCap ?? null,
      maxTotalTokens: tokenCap ?? null,
      stopThresholdBasisPoints: policy.stopThresholdBasisPoints,
      digest: state.policyDigest,
      policyRevision: state.policyRevision,
    },
    usage: {
      providerInvocationAttempts: usage.providerInvocationAttempts,
      tokenAccounting: usage.tokenAccounting,
      totalTokens: usage.totalTokens,
    },
    continuationThreshold: {
      providerInvocationAttempts: invThreshold,
      totalTokens: tokenThreshold,
    },
    remainingToThreshold: {
      providerInvocationAttempts: remainingInvThreshold,
      totalTokens: remainingTokThreshold,
    },
    remainingToHardCap: {
      providerInvocationAttempts: remainingInvocations(
        invCap,
        usage.providerInvocationAttempts,
      ),
      totalTokens: remainingTokens(tokenCap, usage),
    },
    thresholdReachedDimensions: thresholdReached,
    exhaustedDimensions: exhausted,
    accountingStatus: accountingStatusFor(policy, usage),
  };
}

export function withAppliedCap(
  state: CampaignResourceBudgetStateV1,
  applied: Extract<SetDevelopmentRunBudgetCapResult, { kind: "applied" }>,
): CampaignResourceBudgetStateV1 {
  return {
    ...state,
    currentPolicy: applied.currentPolicy,
    policyRevision: applied.policyRevision,
    policyDigest: digestCampaignResourceBudgetPolicy(applied.currentPolicy),
  };
}
