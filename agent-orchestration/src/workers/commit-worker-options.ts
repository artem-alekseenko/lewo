import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { CommitActivities } from "../commit/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface CommitWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: CommitActivities;
}

/**
 * Activity-only commit Worker options on agent-commit.
 * Does not host Workflow definitions. No model provider configuration.
 */
export function buildCommitWorkerOptions(
  input: CommitWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.commit,
    activities: input.activities,
  };
}

export function assertCommitWorkerIsActivityOnly(options: WorkerOptions): void {
  if (options.taskQueue !== TASK_QUEUES.commit) {
    throw new Error(
      `commit Worker must use taskQueue=${TASK_QUEUES.commit}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("commit Worker must register commit Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = [
    "commitAcceptedRevision",
    "proveCheckedOutTargetCoherent",
  ].sort();
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `commit Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "commit Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
