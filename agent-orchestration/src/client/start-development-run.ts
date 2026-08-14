/**
 * Trusted local start / adopt paths for DevelopmentRunWorkflow (TA016 / TA019).
 *
 * Operator never supplies TrustedPlanSnapshot / taskKey / baseRevision /
 * correlation id / planDigest / raw TrustedTaskCompletion. Client binds plan
 * (and optional baseline) from Git and derives tip.
 */

import { randomUUID } from "node:crypto";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { DevelopmentRunInput } from "../contracts/development-run.js";
import { decodeDevelopmentRunInput } from "../decode/development-run.js";
import { bindTrustedPlanWithRegistry } from "../plan/bind.js";
import {
  readPlanBlobAtRevision,
  resolveExactPlanSourceRevision,
} from "../plan/git-plan-source.js";
import { assertValidSourcePlanLocator } from "../plan/locator.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import {
  assertBaselineCheckboxConsistency,
  bindTrustedDevelopmentCompletionBaseline,
  parseDevelopmentCompletionBaselineSource,
} from "../pure/development-completion-baseline.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import {
  loadAuthorizedRerunBaseAuthority,
  resolveTrustedBaseRevision,
} from "./rerun-base-authority.js";

export const DEVELOPMENT_RUN_WORKFLOW_NAME = "DevelopmentRunWorkflow";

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
}

async function startWithInput(
  client: Client,
  config: TemporalRuntimeConfig,
  input: DevelopmentRunInput,
  label: "development:start" | "development:adopt",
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

export async function startDevelopmentRunWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: StartDevelopmentRunRequest,
  deps?: {
    loadBaseAuthority?: typeof loadAuthorizedRerunBaseAuthority;
    resolveBaseRevision?: typeof resolveTrustedBaseRevision;
    createCorrelationId?: () => string;
  },
): Promise<StartDevelopmentRunResponse> {
  const loadAuthority =
    deps?.loadBaseAuthority ?? loadAuthorizedRerunBaseAuthority;
  const resolveBase = deps?.resolveBaseRevision ?? resolveTrustedBaseRevision;
  const createCorrelationId = deps?.createCorrelationId ?? (() => randomUUID());

  const authority = loadAuthority();
  if (authority.repositoryKey !== request.repositoryKey) {
    throw new Error(
      `repositoryKey mismatch versus configured LEWO_REPOSITORY_KEY ` +
        `(configured=${authority.repositoryKey} requested=${request.repositoryKey})`,
    );
  }

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: authority.repositoryKey,
    repositoryRoot: authority.repositoryRoot,
  });

  const plan = bindTrustedPlanWithRegistry(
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

  // Ordinary start: baseline-empty (explicit null under TA019 input shape).
  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline: null,
  });

  return startWithInput(client, config, input, "development:start");
}

/**
 * Adopt an existing product plan with a human-reviewed legacy baseline.
 * Binds plan + baseline from the SAME exact planSourceRevision.
 */
export async function adoptDevelopmentRunWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: AdoptDevelopmentRunRequest,
  deps?: {
    loadBaseAuthority?: typeof loadAuthorizedRerunBaseAuthority;
    resolveBaseRevision?: typeof resolveTrustedBaseRevision;
    createCorrelationId?: () => string;
  },
): Promise<StartDevelopmentRunResponse> {
  const loadAuthority =
    deps?.loadBaseAuthority ?? loadAuthorizedRerunBaseAuthority;
  const resolveBase = deps?.resolveBaseRevision ?? resolveTrustedBaseRevision;
  const createCorrelationId = deps?.createCorrelationId ?? (() => randomUUID());

  const authority = loadAuthority();
  if (authority.repositoryKey !== request.repositoryKey) {
    throw new Error(
      `repositoryKey mismatch versus configured LEWO_REPOSITORY_KEY ` +
        `(configured=${authority.repositoryKey} requested=${request.repositoryKey})`,
    );
  }

  assertValidSourcePlanLocator(request.baselineSourceLocator);

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: authority.repositoryKey,
    repositoryRoot: authority.repositoryRoot,
  });

  const plan = bindTrustedPlanWithRegistry(
    {
      repositoryKey: request.repositoryKey,
      planSourceRevision: request.planSourceRevision,
      sourcePlanLocator: request.sourcePlanLocator,
    },
    registry,
  );

  const planSourceRevision = resolveExactPlanSourceRevision(
    authority.repositoryRoot,
    request.planSourceRevision,
  );
  if (planSourceRevision !== plan.planSourceRevision) {
    throw new Error("adopt planSourceRevision binding mismatch");
  }

  const baselineJson = readPlanBlobAtRevision({
    repositoryRoot: authority.repositoryRoot,
    planSourceRevision,
    sourcePlanLocator: request.baselineSourceLocator,
  });
  let parsedJson: unknown;
  try {
    parsedJson = JSON.parse(baselineJson) as unknown;
  } catch {
    throw new Error("baseline source is not valid JSON");
  }
  const source = parseDevelopmentCompletionBaselineSource(parsedJson);
  const completionBaseline = bindTrustedDevelopmentCompletionBaseline({
    plan,
    baselineSourceLocator: request.baselineSourceLocator,
    source,
  });

  // Diagnostic only — checkbox is never baseline authority.
  const planMarkdown = readPlanBlobAtRevision({
    repositoryRoot: authority.repositoryRoot,
    planSourceRevision,
    sourcePlanLocator: request.sourcePlanLocator,
  });
  assertBaselineCheckboxConsistency({ markdown: planMarkdown, source });

  const executionBaseRevision = resolveBase({
    authority,
    repositoryKey: request.repositoryKey,
  });

  const runTaskRequestCorrelationId = createCorrelationId();

  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
    completionBaseline,
  });

  return startWithInput(client, config, input, "development:adopt");
}
