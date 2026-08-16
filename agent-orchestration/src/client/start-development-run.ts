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
import { bindTrustedPlanWithRegistry } from "../plan/bind.js";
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
}

export interface AdoptDevelopmentRunRequest {
  repositoryKey: string;
  planSourceRevision: string;
  sourcePlanLocator: string;
  baselineSourceLocator: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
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

  // Ordinary start: baseline-empty (explicit null under TA019 input shape).
  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline: null,
    requiredRuntimeIdentity: freshness.runtimeIdentity,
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

  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline,
    requiredRuntimeIdentity: freshness.runtimeIdentity,
  });

  return startWithInput(client, config, input, "development:adopt", freshness);
}
