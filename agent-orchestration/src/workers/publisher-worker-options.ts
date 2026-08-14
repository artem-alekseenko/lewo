import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { PublicationActivities } from "../publication/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface PublisherWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: PublicationActivities;
}

/**
 * Activity-only publisher Worker options on agent-publisher.
 * Does not host Workflow definitions. No model provider configuration.
 */
export function buildPublisherWorkerOptions(
  input: PublisherWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.publisher,
    activities: input.activities,
  };
}

export function assertPublisherWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.publisher) {
    throw new Error(
      `publisher Worker must use taskQueue=${TASK_QUEUES.publisher}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("publisher Worker must register publication Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = ["publishRemoteRevision"];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `publisher Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "publisher Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
