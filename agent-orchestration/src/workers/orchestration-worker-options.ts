import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface OrchestrationWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  workflowsPath: string;
}

/**
 * Workflow-only orchestration Worker options.
 *
 * Intentionally omits `activities` — the agent-orchestration queue hosts
 * Workflow definitions only (no fake Activity registration).
 */
export function buildOrchestrationWorkerOptions(
  input: OrchestrationWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.orchestration,
    workflowsPath: input.workflowsPath,
  };
}

/**
 * Runtime assertion that orchestration Worker options stay Workflow-only.
 * Prefer this over source-text inspection in tests.
 */
export function assertOrchestrationWorkerIsWorkflowOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.orchestration) {
    throw new Error(
      `orchestration Worker must use taskQueue=${TASK_QUEUES.orchestration}`,
    );
  }
  if (options.activities !== undefined) {
    throw new Error(
      "orchestration Worker must not register Activities (Workflow-only trust boundary)",
    );
  }
  if (
    options.workflowsPath === undefined &&
    options.workflowBundle === undefined
  ) {
    throw new Error(
      "orchestration Worker must host Workflow definitions via workflowsPath or workflowBundle",
    );
  }
}
