import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { RunTaskInput } from "../contracts/identifiers.js";
import type { RunTaskResult } from "../contracts/results.js";
import { decodeRunTaskInput } from "../decode/input.js";
import { deriveExecutionScopeKey } from "../pure/execution-scope.js";
import { buildWorkflowId } from "../pure/workflow-id.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export const RUN_TASK_WORKFLOW_NAME = "RunTaskWorkflow";

/**
 * Ordinary TA004 `workflow:start` ID policies (SDK 1.21.1 spelling).
 *
 * - workflowIdConflictPolicy FAIL: reject second active execution
 * - workflowIdReusePolicy REJECT_DUPLICATE: reject reuse after closed/terminal
 *
 * Authorized rerun (`authorizeRerun` / `workflow:rerun`) is a separate Client
 * path and MUST NOT be this ordinary start.
 */
export const ORDINARY_WORKFLOW_START_ID_POLICIES = {
  workflowIdConflictPolicy: "FAIL",
  workflowIdReusePolicy: "REJECT_DUPLICATE",
} as const;

export interface StartWorkflowRequest {
  repositoryKey: string;
  taskKey: string;
  baseRevision: string;
  requestCorrelationId: string;
  orchestrationPolicyVersion: string;
  policyVersion: string;
}

export interface StartWorkflowResponse {
  workflowId: string;
  runId: string;
  namespace: string;
  executionScopeKey: string;
  taskQueue: string;
}

export async function startRunTaskWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: StartWorkflowRequest,
): Promise<StartWorkflowResponse> {
  // Typed StartRejectionError (e.g. unknown_agent_policy_version) is thrown
  // here — before any Temporal start RPC.
  const input: RunTaskInput = decodeRunTaskInput(request);
  const workflowId = buildWorkflowId(input.repositoryKey, input.taskKey);
  const executionScopeKey = deriveExecutionScopeKey({
    namespace: config.namespace,
    workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });

  try {
    const handle = await client.workflow.start(RUN_TASK_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      ...ORDINARY_WORKFLOW_START_ID_POLICIES,
    });

    return {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      executionScopeKey,
      taskQueue: TASK_QUEUES.orchestration,
    };
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      throw new Error(
        `ordinary workflow:start rejected for workflowId=${workflowId}: ` +
          `running-Workflow conflict or closed-Workflow reuse is not allowed on this path ` +
          `(use workflow:rerun / authorizeRerun for intentional closed-execution reuse)`,
      );
    }
    throw error;
  }
}

export type { RunTaskResult };
