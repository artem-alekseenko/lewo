/**
 * Trusted local start path for DevelopmentRunWorkflow (TA016).
 *
 * Operator never supplies TrustedPlanSnapshot / taskKey / baseRevision /
 * correlation id / planDigest. Client binds plan from Git and derives tip.
 */

import { randomUUID } from "node:crypto";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { DevelopmentRunInput } from "../contracts/development-run.js";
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

  const input: DevelopmentRunInput = decodeDevelopmentRunInput({
    plan,
    executionBaseRevision,
    runTaskRequestCorrelationId,
    orchestrationPolicyVersion: request.orchestrationPolicyVersion,
    policyVersion: request.policyVersion,
  });

  const workflowId = buildDevelopmentRunWorkflowId(
    plan.sourceRepositoryKey,
    plan.planDigest,
  );

  try {
    const handle = await client.workflow.start(DEVELOPMENT_RUN_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      ...DEVELOPMENT_RUN_START_ID_POLICIES,
    });

    return {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      taskQueue: TASK_QUEUES.orchestration,
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision,
    };
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      throw new Error(
        `development:start rejected for workflowId=${workflowId}: ` +
          `active conflict or closed-Workflow reuse is not allowed on the TA016 path`,
      );
    }
    throw error;
  }
}
