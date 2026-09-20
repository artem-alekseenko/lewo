import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { ExecutorActivities } from "../executor/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface ExecutorWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: ExecutorActivities;
}

/**
 * Activity-only executor Worker options on agent-executor.
 * Does not host Workflow definitions.
 */
export function buildExecutorWorkerOptions(
  input: ExecutorWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.executor,
    activities: input.activities,
  };
}

export function assertExecutorWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.executor) {
    throw new Error(
      `executor Worker must use taskQueue=${TASK_QUEUES.executor}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("executor Worker must register executor Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = ["importContinuationDraft", "runCorrection", "runExecutor"];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `executor Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "executor Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
