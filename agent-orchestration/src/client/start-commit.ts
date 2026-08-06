import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { Client } from "@temporalio/client";
import type { CommitTaskInput, CommitTaskResult } from "../contracts/commit.js";
import type { ReadyForCommitResult } from "../contracts/results.js";
import { decodeCommitTaskInput } from "../decode/commit.js";
import { decodeRunTaskResult } from "../decode/results.js";
import { buildCommitWorkflowId } from "../pure/commit-workflow-id.js";
import type { TemporalRuntimeConfig } from "../runtime/config.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import { ORDINARY_WORKFLOW_START_ID_POLICIES } from "./start.js";

export const COMMIT_TASK_WORKFLOW_NAME = "CommitTaskWorkflow";

export interface StartCommitWorkflowRequest {
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
}

export interface StartCommitWorkflowResponse {
  workflowId: string;
  runId: string;
  namespace: string;
  taskQueue: string;
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
}

/**
 * Trusted Client boundary for CommitTaskWorkflow.
 *
 * Loads the exact completed source RunTaskWorkflow result from Temporal using
 * the supplied source Workflow identity + firstExecutionRunId. Only
 * outcome === "ready_for_commit" may start commit. Operator must not supply
 * acceptedRevision / baseRevision / targetRef / message / author.
 */
export async function startCommitTaskWorkflow(
  client: Client,
  config: TemporalRuntimeConfig,
  request: StartCommitWorkflowRequest,
): Promise<StartCommitWorkflowResponse> {
  const sourceHandle = client.workflow.getHandle(
    request.sourceWorkflowId,
    undefined,
    { firstExecutionRunId: request.sourceFirstExecutionRunId },
  );

  let rawResult: unknown;
  try {
    rawResult = await sourceHandle.result();
  } catch (error) {
    throw new Error(
      `commit_source_not_ready: unable to load source Workflow result (${
        error instanceof Error ? error.message : "unknown"
      })`,
    );
  }

  const decoded = decodeRunTaskResult(rawResult);
  if (decoded.outcome !== "ready_for_commit") {
    throw new Error(
      `commit_source_not_ready: source outcome is ${decoded.outcome}, expected ready_for_commit`,
    );
  }

  const readyForCommit: ReadyForCommitResult = decoded;
  const input: CommitTaskInput = decodeCommitTaskInput({
    sourceWorkflowId: request.sourceWorkflowId,
    sourceFirstExecutionRunId: request.sourceFirstExecutionRunId,
    readyForCommit,
  });

  const workflowId = buildCommitWorkflowId(input.sourceFirstExecutionRunId);

  try {
    const handle = await client.workflow.start(COMMIT_TASK_WORKFLOW_NAME, {
      taskQueue: TASK_QUEUES.orchestration,
      workflowId,
      args: [input],
      ...ORDINARY_WORKFLOW_START_ID_POLICIES,
    });

    return {
      workflowId: handle.workflowId,
      runId: handle.firstExecutionRunId,
      namespace: config.namespace,
      taskQueue: TASK_QUEUES.orchestration,
      sourceWorkflowId: input.sourceWorkflowId,
      sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
    };
  } catch (error) {
    if (error instanceof WorkflowExecutionAlreadyStartedError) {
      throw new Error(
        `ordinary workflow:commit rejected for workflowId=${workflowId}: ` +
          `running-Workflow conflict or closed-Workflow reuse is not allowed on this path`,
      );
    }
    throw error;
  }
}

export type { CommitTaskResult };
