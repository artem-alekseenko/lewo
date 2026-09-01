/**
 * Campaign-level continuation resource budget (TA030).
 *
 * This is DevelopmentRun continuation authority — not plan/task/phase/runtime
 * identity authority. Caps and stopThresholdBasisPoints do not participate in
 * planDigest or TA026 identity.
 *
 * Hard caps and the continuation safety threshold are different things:
 * a current RunTask may overshoot both; no next product task starts.
 * The threshold is evaluated only before starting another product task.
 */

import type { CampaignResourceUsageV1 } from "./resource-usage.js";

export const CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION =
  "campaign-resource-budget/1" as const;

export const CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION =
  "campaign-resource-budget-state/1" as const;

export const CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION =
  "campaign-resource-budget-policy-update/1" as const;

export const CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX =
  `${CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION}:sha256:` as const;

export const CAMPAIGN_RESOURCE_BUDGET_DIGEST_CHARS =
  CAMPAIGN_RESOURCE_BUDGET_DIGEST_PREFIX.length + 64;

export const CAMPAIGN_RESOURCE_BUDGET_DIGEST_PATTERN =
  /^campaign-resource-budget\/1:sha256:[0-9a-f]{64}$/;

export const MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND = 1_000_000;
export const MAX_TOTAL_TOKENS_BOUND = 10_000_000_000;

/** 10000 basis points = 100.00%. */
export const CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS = 10_000;
export const MIN_STOP_THRESHOLD_BASIS_POINTS = 1;
export const MAX_STOP_THRESHOLD_BASIS_POINTS = CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS;

export type CampaignResourceBudgetDigest =
  `${typeof CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION}:sha256:${string}` & {
    readonly __campaignResourceBudgetDigest: unique symbol;
  };

export function isCampaignResourceBudgetDigest(
  value: unknown,
): value is CampaignResourceBudgetDigest {
  return (
    typeof value === "string" &&
    value.length === CAMPAIGN_RESOURCE_BUDGET_DIGEST_CHARS &&
    CAMPAIGN_RESOURCE_BUDGET_DIGEST_PATTERN.test(value)
  );
}

export function brandCampaignResourceBudgetDigest(
  value: string,
): CampaignResourceBudgetDigest {
  if (!isCampaignResourceBudgetDigest(value)) {
    throw new Error("campaign resource budget digest is not canonical wire form");
  }
  return value;
}

/**
 * Frozen initial / current budget policy. At least one hard-cap dimension
 * required. `stopThresholdBasisPoints` is always explicit on a frozen policy
 * (Node/client resolves the operator default before Workflow start).
 * Absent hard-cap dimension stays absent for the campaign lifetime.
 */
export interface CampaignResourceBudgetPolicyV1 {
  readonly schemaVersion: typeof CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION;
  readonly maxProviderInvocationAttempts?: number;
  readonly maxTotalTokens?: number;
  readonly stopThresholdBasisPoints: number;
}

export type ResourceBudgetExhaustedDimension =
  | "provider_invocations"
  | "total_tokens";

export type ResourceBudgetThresholdDimension = ResourceBudgetExhaustedDimension;

export type ResourceBudgetAccountingStatus = "ok" | "unproven";

/**
 * Durable campaign resource-budget state carried through Continue-As-New.
 * Consumption is Workflow-derived; operator input cannot inject usage.
 */
export interface CampaignResourceBudgetStateV1 {
  readonly schemaVersion: typeof CAMPAIGN_RESOURCE_BUDGET_STATE_SCHEMA_VERSION;
  readonly initialPolicy: CampaignResourceBudgetPolicyV1;
  readonly currentPolicy: CampaignResourceBudgetPolicyV1;
  /** 0 = initial freeze; increments only on a mutating absolute policy update. */
  readonly policyRevision: number;
  readonly policyDigest: CampaignResourceBudgetDigest;
  readonly usage: CampaignResourceUsageV1;
  /**
   * Identity of the last RunTask child whose usage was folded in.
   * Prevents recount of the same child terminal.
   */
  readonly lastCountedChild: {
    readonly workflowId: string;
    readonly firstExecutionRunId: string;
  } | null;
}

export interface DevelopmentRunResourceBudgetStatus {
  readonly policy: {
    readonly maxProviderInvocationAttempts: number | null;
    readonly maxTotalTokens: number | null;
    readonly stopThresholdBasisPoints: number;
    readonly digest: CampaignResourceBudgetDigest;
    readonly policyRevision: number;
  };
  readonly usage: {
    readonly providerInvocationAttempts: number;
    readonly tokenAccounting: "trusted" | "unavailable";
    readonly totalTokens: number | null;
  };
  readonly continuationThreshold: {
    readonly providerInvocationAttempts: number | null;
    readonly totalTokens: number | null;
  };
  readonly remainingToThreshold: {
    readonly providerInvocationAttempts: number | null;
    readonly totalTokens: number | null;
  };
  readonly remainingToHardCap: {
    readonly providerInvocationAttempts: number | null;
    readonly totalTokens: number | null;
  };
  readonly thresholdReachedDimensions: readonly ResourceBudgetThresholdDimension[];
  readonly exhaustedDimensions: readonly ResourceBudgetExhaustedDimension[];
  readonly accountingStatus: ResourceBudgetAccountingStatus;
}

export const SET_DEVELOPMENT_RUN_BUDGET_CAP_UPDATE =
  "setDevelopmentRunBudgetCap" as const;

/**
 * Absolute policy Update. Hard caps remain monotonic; threshold may move
 * in either direction. At least one mutable field required.
 */
export interface SetDevelopmentRunBudgetCapInput {
  readonly schemaVersion: typeof CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION;
  readonly maxProviderInvocationAttempts?: number;
  readonly maxTotalTokens?: number;
  readonly stopThresholdBasisPoints?: number;
}

export type SetDevelopmentRunBudgetCapResult =
  | {
      readonly kind: "applied";
      readonly currentPolicy: CampaignResourceBudgetPolicyV1;
      readonly policyRevision: number;
      readonly resumeAllowed: boolean;
      readonly exhaustedDimensions: readonly ResourceBudgetExhaustedDimension[];
      readonly thresholdReachedDimensions: readonly ResourceBudgetThresholdDimension[];
      readonly noop: boolean;
    }
  | {
      readonly kind: "rejected";
      readonly code:
        | "budget_policy_disabled"
        | "cap_decrease_forbidden"
        | "dimension_disable_forbidden"
        | "dimension_introduce_forbidden"
        | "threshold_remove_forbidden"
        | "usage_injection_forbidden"
        | "authority_injection_forbidden"
        | "invalid_payload";
      readonly message: string;
    };

/** Temporal patch id: new campaigns record this; pre-TA030 histories do not. */
export const TA030_RESOURCE_BUDGET_PATCH = "ta030-resource-budget-v1" as const;

/** Temporal patch id: RunTask terminals carry resourceUsage. */
export const TA030_RESOURCE_USAGE_PATCH = "ta030-run-task-resource-usage-v1" as const;

/**
 * Temporal patch id: Workflow histories created under this marker require
 * current orchestrationPolicyVersion 1.1.0. Histories lacking the marker
 * retain replay-compatible 1.0.0. Not interchangeable with the budget or
 * RunTask resourceUsage markers.
 */
export const TA030_CURRENT_ORCHESTRATION_POLICY_PATCH =
  "ta030-current-orchestration-policy-v1" as const;
