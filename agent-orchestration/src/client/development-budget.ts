/**
 * Operator campaign resource-budget surface (TA030).
 *
 * Never invokes a model. Query and policy-update are control-plane only.
 * Workflow receives explicit integers; this module may import the operator
 * default constant for new-campaign freeze / sync-defaults only.
 */

import type { Client } from "@temporalio/client";
import { DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS } from "../config/development-budget-defaults.js";
import { CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION } from "../contracts/campaign-resource-budget.js";
import type { SetDevelopmentRunBudgetCapResult } from "../contracts/campaign-resource-budget.js";
import { decodeSetDevelopmentRunBudgetCapInput } from "../decode/campaign-resource-budget.js";
import { stopThresholdPercentToBasisPoints } from "./start-development-run.js";
import { setDevelopmentRunBudgetCap } from "../workflows/definitions.js";
import { queryDevelopmentRunStatus } from "./development-run-query.js";

export interface DevelopmentBudgetShowResult {
  readonly policy: {
    readonly maxProviderInvocationAttempts: number | null;
    readonly maxTotalTokens: number | null;
    readonly stopThresholdBasisPoints: number | null;
    readonly digest: string | null;
    readonly policyRevision: number | null;
  };
  readonly consumed: {
    readonly providerInvocationAttempts: number | null;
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
  readonly tokenAccounting: "trusted" | "unavailable" | "unproven" | "disabled";
  readonly exhaustedDimensions: readonly string[];
  readonly thresholdReachedDimensions: readonly string[];
  readonly accountingStatus: "ok" | "unproven" | "disabled";
  readonly pauseReason: string | null;
  readonly resumeAllowed: boolean;
}

export async function showDevelopmentRunBudget(
  client: Client,
  workflowId: string,
): Promise<DevelopmentBudgetShowResult> {
  const status = await queryDevelopmentRunStatus(client, workflowId);
  const budget = status.resourceBudget;
  if (budget === null) {
    return {
      policy: {
        maxProviderInvocationAttempts: null,
        maxTotalTokens: null,
        stopThresholdBasisPoints: null,
        digest: null,
        policyRevision: null,
      },
      consumed: {
        providerInvocationAttempts: null,
        totalTokens: null,
      },
      continuationThreshold: {
        providerInvocationAttempts: null,
        totalTokens: null,
      },
      remainingToThreshold: {
        providerInvocationAttempts: null,
        totalTokens: null,
      },
      remainingToHardCap: {
        providerInvocationAttempts: null,
        totalTokens: null,
      },
      tokenAccounting: "disabled",
      exhaustedDimensions: [],
      thresholdReachedDimensions: [],
      accountingStatus: "disabled",
      pauseReason: status.pauseReason,
      resumeAllowed: status.resumeAllowed,
    };
  }
  return {
    policy: {
      maxProviderInvocationAttempts: budget.policy.maxProviderInvocationAttempts,
      maxTotalTokens: budget.policy.maxTotalTokens,
      stopThresholdBasisPoints: budget.policy.stopThresholdBasisPoints,
      digest: budget.policy.digest,
      policyRevision: budget.policy.policyRevision,
    },
    consumed: {
      providerInvocationAttempts: budget.usage.providerInvocationAttempts,
      totalTokens: budget.usage.totalTokens,
    },
    continuationThreshold: budget.continuationThreshold,
    remainingToThreshold: budget.remainingToThreshold,
    remainingToHardCap: budget.remainingToHardCap,
    tokenAccounting:
      budget.accountingStatus === "unproven"
        ? "unproven"
        : budget.usage.tokenAccounting,
    exhaustedDimensions: [...budget.exhaustedDimensions],
    thresholdReachedDimensions: [...budget.thresholdReachedDimensions],
    accountingStatus: budget.accountingStatus,
    pauseReason: status.pauseReason,
    resumeAllowed: status.resumeAllowed,
  };
}

export async function setDevelopmentRunBudgetCapUpdate(
  client: Client,
  workflowId: string,
  policy: {
    readonly maxProviderInvocationAttempts?: number;
    readonly maxTotalTokens?: number;
    readonly stopThresholdBasisPoints?: number;
  },
): Promise<SetDevelopmentRunBudgetCapResult> {
  const payload = decodeSetDevelopmentRunBudgetCapInput({
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
    ...(policy.maxProviderInvocationAttempts !== undefined
      ? { maxProviderInvocationAttempts: policy.maxProviderInvocationAttempts }
      : {}),
    ...(policy.maxTotalTokens !== undefined
      ? { maxTotalTokens: policy.maxTotalTokens }
      : {}),
    ...(policy.stopThresholdBasisPoints !== undefined
      ? { stopThresholdBasisPoints: policy.stopThresholdBasisPoints }
      : {}),
  });
  const handle = client.workflow.getHandle(workflowId);
  return handle.executeUpdate(setDevelopmentRunBudgetCap, {
    args: [payload],
  });
}

/**
 * Apply the current control-plane default threshold to an existing campaign
 * via Temporal Update. Workflow receives only the integer; never a file path.
 */
export async function syncDevelopmentRunBudgetDefaults(
  client: Client,
  workflowId: string,
  options?: { readonly stopThresholdBasisPoints?: number },
): Promise<SetDevelopmentRunBudgetCapResult> {
  const stopThresholdBasisPoints =
    options?.stopThresholdBasisPoints ??
    DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS;
  return setDevelopmentRunBudgetCapUpdate(client, workflowId, {
    stopThresholdBasisPoints,
  });
}

export function policyUpdateFromSetPolicyCli(input: {
  readonly maxProviderInvocationAttempts?: number;
  readonly maxTotalTokens?: number;
  readonly stopThresholdPercent?: number;
}): {
  readonly maxProviderInvocationAttempts?: number;
  readonly maxTotalTokens?: number;
  readonly stopThresholdBasisPoints?: number;
} {
  return {
    ...(input.maxProviderInvocationAttempts !== undefined
      ? { maxProviderInvocationAttempts: input.maxProviderInvocationAttempts }
      : {}),
    ...(input.maxTotalTokens !== undefined
      ? { maxTotalTokens: input.maxTotalTokens }
      : {}),
    ...(input.stopThresholdPercent !== undefined
      ? {
          stopThresholdBasisPoints: stopThresholdPercentToBasisPoints(
            input.stopThresholdPercent,
          ),
        }
      : {}),
  };
}
