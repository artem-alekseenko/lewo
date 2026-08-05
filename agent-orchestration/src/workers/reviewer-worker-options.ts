import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { ReviewerActivities } from "../reviewer/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface ReviewerWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: ReviewerActivities;
}

/**
 * Activity-only reviewer Worker options on agent-reviewer.
 * Does not host Workflow definitions.
 */
export function buildReviewerWorkerOptions(
  input: ReviewerWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.reviewer,
    activities: input.activities,
  };
}

export function assertReviewerWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.reviewer) {
    throw new Error(
      `reviewer Worker must use taskQueue=${TASK_QUEUES.reviewer}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("reviewer Worker must register reviewer Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = ["runReviewer"];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `reviewer Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "reviewer Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
