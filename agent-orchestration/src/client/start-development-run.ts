/**
 * Trusted local start / adopt paths for DevelopmentRunWorkflow (TA016 / TA019 / TA026).
 *
 * Operator never supplies TrustedPlanSnapshot / taskKey / baseRevision /
 * correlation id / planDigest / raw TrustedTaskCompletion. Client binds plan
 * (and optional baseline) from Git and derives tip.
 *
 * TA026: live development runtime freshness is proven before Workflow creation
 * on both start and adopt (preflight cannot be skipped to bypass the gate).
 * An early proof may fast-fail; the authoritative proof whose identity is
 * frozen into DevelopmentRunInput occurs immediately before workflow.start.
 */

import { randomUUID } from "node:crypto";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { DevelopmentRunInput } from "../contracts/development-run.js";
import { DevelopmentRuntimeFreshnessError } from "../contracts/development-runtime-freshness.js";
import { decodeDevelopmentRunInput } from "../decode/development-run.js";
import { decodeCampaignResourceBudgetPolicy } from "../decode/campaign-resource-budget.js";
import { assertCurrentOrchestrationPolicyVersion } from "../decode/input.js";
import {
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS,
  MIN_STOP_THRESHOLD_BASIS_POINTS,
  MAX_STOP_THRESHOLD_BASIS_POINTS,
} from "../contracts/campaign-resource-budget.js";
import type { CampaignResourceBudgetPolicyV1 } from "../contracts/campaign-resource-budget.js";
import { DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS } from "../config/development-budget-defaults.js";
import { bindTrustedPlanWithRegistry } from "../plan/bind.js";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY } from "../plan/verification-authority.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import {
  loadAuthorizedRerunBaseAuthority,
  resolveTrustedBaseRevision,
} from "./rerun-base-authority.js";
import { bindAdoptedCampaignAuthority } from "./bind-adopted-campaign.js";
import {
  proveLiveDevelopmentRuntimeFreshness,
  type DevelopmentRuntimeFreshnessProof,
} from "../runtime/development-runtime-freshness.js";
import type { DevelopmentRuntimeIdentityDigest } from "../contracts/development-runtime-identity.js";
import { resolveModelRuntimeAuthority } from "../runtime/model-runtime-authority.js";
import { assertTokenBudgetSupportedForProfile } from "../runtime/resource-accounting-capability.js";

export const DEVELOPMENT_RUN_WORKFLOW_NAME = "DevelopmentRunWorkflow";

/** Workflow memo key for operator-visible required runtime identity (TA026). */
export const DEVELOPMENT_RUN_RUNTIME_IDENTITY_MEMO_KEY =
  "lewoRequiredRuntimeIdentity" as const;

/**
 * TA016 campaign start ID policies — fail closed on duplicate/reuse.
 */
export const DEVELOPMENT_RUN_START_ID_POLICIES = {
  workflowIdConflictPolicy: "FAIL",
  workflowIdReusePolicy: "REJECT_DUPLICATE",
} as const;

export interface StartDevelopmentRunRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
}

export interface AdoptDevelopmentRunRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  budgetStopThresholdPercent?: number;
  maxTasksPerRun?: number;
  maxPhasesPerRun?: number;
}

export interface StartDevelopmentRunResponse {
  workflowId: string;
  runId: string;
  namespace: string;
  taskQueue: string;
  planDigest: string;
  sourceRepositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  executionBaseRevision: string;
  baselineDigest?: string;
  baselineCompletedCount?: number;
  runtimeIdentity: DevelopmentRuntimeIdentityDigest;
  runtimeInstanceId: string;
}

export interface DevelopmentRunStartFreshnessDeps {
  loadBaseAuthority?: typeof loadAuthorizedRerunBaseAuthority;
  resolveBaseRevision?: typeof resolveTrustedBaseRevision;
  createCorrelationId?: () => string;
  proveRuntimeFreshness?: typeof proveLiveDevelopmentRuntimeFreshness;
  /** Test seam: override start-path plan bind. */
  bindTrustedPlan?: typeof bindTrustedPlanWithRegistry;
  /** Test seam: override adopt-path plan+baseline bind. */
  bindAdoptedCampaign?: typeof bindAdoptedCampaignAuthority;
  /** Test seam: override model-runtime profile resolution (no inference). */
  resolveModelRuntime?: typeof resolveModelRuntimeAuthority;
  /** Test seam: Workflow-level token-cap tests may bypass client capability. */
  assertTokenBudgetSupported?: typeof assertTokenBudgetSupportedForProfile;
}

export function stopThresholdPercentToBasisPoints(percent: number): number {
  if (
    typeof percent !== "number" ||
    !Number.isInteger(percent) ||
    !Number.isSafeInteger(percent) ||
    percent < 1 ||
    percent > 100
  ) {
    throw new Error("budget-stop-threshold-percent must be an integer in 1..100");
  }
  return percent * (CAMPAIGN_RESOURCE_BUDGET_BASIS_POINTS / 100);
}

export function resourceBudgetPolicyFromOptionalCaps(input: {
  readonly maxProviderInvocationAttempts?: number;
  readonly maxTotalTokens?: number;
  readonly budgetStopThresholdPercent?: number;
  readonly stopThresholdBasisPoints?: number;
}): CampaignResourceBudgetPolicyV1 | undefined {
  if (
    input.maxProviderInvocationAttempts === undefined &&
    input.maxTotalTokens === undefined
  ) {
    if (
      input.budgetStopThresholdPercent !== undefined ||
      input.stopThresholdBasisPoints !== undefined
    ) {
      throw new Error(
        "budget-stop-threshold-percent requires a resource budget cap",
      );
    }
    return undefined;
  }
  if (
    input.budgetStopThresholdPercent !== undefined &&
    input.stopThresholdBasisPoints !== undefined
  ) {
    throw new Error(
      "stopThresholdBasisPoints and budget-stop-threshold-percent cannot both be supplied",
    );
  }
  const stopThresholdBasisPoints =
    input.stopThresholdBasisPoints !== undefined
      ? input.stopThresholdBasisPoints
      : input.budgetStopThresholdPercent !== undefined
        ? stopThresholdPercentToBasisPoints(input.budgetStopThresholdPercent)
        : DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS;
  if (
    stopThresholdBasisPoints < MIN_STOP_THRESHOLD_BASIS_POINTS ||
    stopThresholdBasisPoints > MAX_STOP_THRESHOLD_BASIS_POINTS
  ) {
    throw new Error("stopThresholdBasisPoints out of range");
  }
  return decodeCampaignResourceBudgetPolicy({
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    ...(input.maxProviderInvocationAttempts !== undefined
      ? { maxProviderInvocationAttempts: input.maxProviderInvocationAttempts }
      : {}),
    ...(input.maxTotalTokens !== undefined
      ? { maxTotalTokens: input.maxTotalTokens }
      : {}),
    stopThresholdBasisPoints,
  });
}

function proveTokenBudgetCapability(
  policy: CampaignResourceBudgetPolicyV1 | undefined,
  deps: DevelopmentRunStartFreshnessDeps | undefined,
  env: NodeJS.ProcessEnv = process.env,
): void {
  if (policy?.maxTotalTokens === undefined) {
    return;
  }
  if (deps?.assertTokenBudgetSupported !== undefined) {
    deps.assertTokenBudgetSupported({
      maxTotalTokens: policy.maxTotalTokens,
      profile: {
        schemaVersion: "model-runtime-profile/1",
        roles: {
          executor: {
            backend: "cursor",
            model: "grok-4.6",
            reasoningEffort: "high",
          },
          reviewer: {
            backend: "codex",
            model: "gpt-5.6-terra",
            reasoningEffort: "high",
          },
        },
      },
    });
    return;
  }
  const resolve = deps?.resolveModelRuntime ?? resolveModelRuntimeAuthority;
  const authority = resolve(env);
  assertTokenBudgetSupportedForProfile({
    maxTotalTokens: policy.maxTotalTokens,
    profile: authority.loaded.profile,
  });
}

async function startWithInput(
  client: Client,
  config: TemporalRuntimeConfig,
  input: DevelopmentRunInput,
  label: "development:start" | "development:adopt",
  freshness: DevelopmentRuntimeFreshnessProof,
): Promise<StartDevelopmentRunResponse> {
  const workflowId = buildDevelopmentRunWorkflowId(
    input.plan.sourceRepositoryKey,
    input.plan.planDigest,
  );

  try {
    const handle = await client.workflow.start(DEVELOPMENT_RUN_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      memo: {
        [DEVELOPMENT_RUN_RUNTIME_IDENTITY_MEMO_KEY]: freshness.runtimeIdentity,
        lewoRuntimeInstanceId: freshness.runtimeInstanceId,
      },
      ...DEVELOPMENT_RUN_START_ID_POLICIES,
    });

    const response: StartDevelopmentRunResponse = {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      taskQueue: TASK_QUEUES.orchestration,
      planDigest: input.plan.planDigest,
      sourceRepositoryKey: input.plan.sourceRepositoryKey,
      planSourceRevision: input.plan.planSourceRevision,
      sourcePlanLocator: input.plan.sourcePlanLocator,
      executionBaseRevision: input.executionBaseRevision,
      runtimeIdentity: freshness.runtimeIdentity,
      runtimeInstanceId: freshness.runtimeInstanceId,
    };
    if (input.completionBaseline != null) {
      response.baselineDigest = input.completionBaseline.baselineDigest;
      response.baselineCompletedCount = input.completionBaseline.tasks.length;
    }
    return response;
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      throw new Error(
        `${label} rejected for workflowId=${workflowId}: ` +
          `active conflict or closed-Workflow reuse is not allowed on the TA016 path`,
      );
    }
    throw error;
  }
}

function requireFreshRuntime(
  deps?: DevelopmentRunStartFreshnessDeps,
): DevelopmentRuntimeFreshnessProof {
  const prove =
    deps?.proveRuntimeFreshness ?? proveLiveDevelopmentRuntimeFreshness;
  return prove();
}

/**
 * Early fast-fail + authoritative late proof immediately before Workflow start.
 * Late proof's identity is frozen. Early≠late identity → reject (no silent switch).
 */
function proveAuthoritativeFreshness(
  deps: DevelopmentRunStartFreshnessDeps | undefined,
  early: DevelopmentRuntimeFreshnessProof,
): DevelopmentRuntimeFreshnessProof {
  const late = requireFreshRuntime(deps);
  if (early.runtimeIdentity !== late.runtimeIdentity) {
    throw new DevelopmentRuntimeFreshnessError(
      "development_runtime_stale",
      "runtime identity changed between early and late freshness proof",
    );
  }
  return late;
}

export async function startDevelopmentRunWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: StartDevelopmentRunRequest,
  deps?: DevelopmentRunStartFreshnessDeps,
): Promise<StartDevelopmentRunResponse> {
  // Current-start authority: reject any other policy before Git bind, freshness,
  // or Temporal Workflow creation.
  assertCurrentOrchestrationPolicyVersion(request.orchestrationPolicyVersion);

  const loadAuthority =
    deps?.loadBaseAuthority ?? loadAuthorizedRerunBaseAuthority;
  const resolveBase = deps?.resolveBaseRevision ?? resolveTrustedBaseRevision;
  const createCorrelationId = deps?.createCorrelationId ?? (() => randomUUID());
  const bindPlan = deps?.bindTrustedPlan ?? bindTrustedPlanWithRegistry;

  const authority = loadAuthority();
  if (authority.repositoryKey !== request.repositoryKey) {
    throw new Error(
      `repositoryKey mismatch versus configured LEWO_REPOSITORY_KEY ` +
        `(configured=${authority.repositoryKey} requested=${request.repositoryKey})`,
    );
  }

  // Early fast-fail before potentially expensive Git plan bind.
  const earlyFreshness = requireFreshRuntime(deps);

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: authority.repositoryKey,
    repositoryRoot: authority.repositoryRoot,
  });

  const plan = bindPlan(
    {
      repositoryKey: request.repositoryKey,
      planSourceRevision: request.planSourceRevision,
      sourcePlanLocator: request.sourcePlanLocator,
      verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
    },
    registry,
  );

  const executionBaseRevision = resolveBase({
    authority,
    repositoryKey: request.repositoryKey,
  });

  const runTaskRequestCorrelationId = createCorrelationId();

  // Authoritative late proof AFTER bind, IMMEDIATELY before Workflow creation.
  const freshness = proveAuthoritativeFreshness(deps, earlyFreshness);

  const resourceBudgetPolicy = resourceBudgetPolicyFromOptionalCaps(request);
  proveTokenBudgetCapability(resourceBudgetPolicy, deps);

  // Ordinary start: baseline-empty (explicit null under TA019 input shape).
  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline: null,
    requiredRuntimeIdentity: freshness.runtimeIdentity,
    ...(resourceBudgetPolicy !== undefined ? { resourceBudgetPolicy } : {}),
    ...(request.maxTasksPerRun !== undefined
      ? { maxTasksPerRun: request.maxTasksPerRun }
      : {}),
    ...(request.maxPhasesPerRun !== undefined
      ? { maxPhasesPerRun: request.maxPhasesPerRun }
      : {}),
  });

  return startWithInput(client, config, input, "development:start", freshness);
}

/**
 * Adopt an existing product plan with a human-reviewed legacy baseline.
 * Binds plan + baseline from the SAME exact planSourceRevision.
 */
export async function adoptDevelopmentRunWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: AdoptDevelopmentRunRequest,
  deps?: DevelopmentRunStartFreshnessDeps,
): Promise<StartDevelopmentRunResponse> {
  // Current-start authority: reject any other policy before Git bind, freshness,
  // or Temporal Workflow creation.
  assertCurrentOrchestrationPolicyVersion(request.orchestrationPolicyVersion);

  const loadAuthority =
    deps?.loadBaseAuthority ?? loadAuthorizedRerunBaseAuthority;
  const resolveBase = deps?.resolveBaseRevision ?? resolveTrustedBaseRevision;
  const createCorrelationId = deps?.createCorrelationId ?? (() => randomUUID());
  const bindAdopt =
    deps?.bindAdoptedCampaign ?? bindAdoptedCampaignAuthority;

  const authority = loadAuthority();
  if (authority.repositoryKey !== request.repositoryKey) {
    throw new Error(
      `repositoryKey mismatch versus configured LEWO_REPOSITORY_KEY ` +
        `(configured=${authority.repositoryKey} requested=${request.repositoryKey})`,
    );
  }

  // Early fast-fail before potentially expensive Git adopt bind.
  const earlyFreshness = requireFreshRuntime(deps);

  const { plan, completionBaseline } = bindAdopt({
    repositoryKey: request.repositoryKey,
    planSourceRevision: request.planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
    baselineSourceLocator: request.baselineSourceLocator,
    repositoryRoot: authority.repositoryRoot,
  });

  const executionBaseRevision = resolveBase({
    authority,
    repositoryKey: request.repositoryKey,
  });

  const runTaskRequestCorrelationId = createCorrelationId();

  // Authoritative late proof AFTER bind, IMMEDIATELY before Workflow creation.
  const freshness = proveAuthoritativeFreshness(deps, earlyFreshness);

  const resourceBudgetPolicy = resourceBudgetPolicyFromOptionalCaps(request);
  proveTokenBudgetCapability(resourceBudgetPolicy, deps);

  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline,
    requiredRuntimeIdentity: freshness.runtimeIdentity,
    ...(resourceBudgetPolicy !== undefined ? { resourceBudgetPolicy } : {}),
    ...(request.maxTasksPerRun !== undefined
      ? { maxTasksPerRun: request.maxTasksPerRun }
      : {}),
    ...(request.maxPhasesPerRun !== undefined
      ? { maxPhasesPerRun: request.maxPhasesPerRun }
      : {}),
  });

  return startWithInput(client, config, input, "development:adopt", freshness);
}
