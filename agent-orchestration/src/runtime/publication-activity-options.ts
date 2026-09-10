import { NON_RETRYABLE_BOUNDARY_FAILURE_TYPES } from "../pure/activity-failure-types.js";
import { TASK_QUEUES } from "./task-queues.js";

/**
 * Publication Activity schedule options.
 *
 * No heartbeatTimeout: publishRemoteRevision is a synchronous push/PR
 * transition without heartbeat progress.
 */
export const PUBLISH_REMOTE_REVISION_START_TO_CLOSE_TIMEOUT = "10m" as const;

export function publishRemoteRevisionActivityOptions(): {
  taskQueue: typeof TASK_QUEUES.publisher;
  startToCloseTimeout: typeof PUBLISH_REMOTE_REVISION_START_TO_CLOSE_TIMEOUT;
  retry: {
    initialInterval: string;
    backoffCoefficient: number;
    maximumInterval: string;
    maximumAttempts: number;
    nonRetryableErrorTypes: string[];
  };
} {
  return {
    taskQueue: TASK_QUEUES.publisher,
    startToCloseTimeout: PUBLISH_REMOTE_REVISION_START_TO_CLOSE_TIMEOUT,
    retry: {
      initialInterval: "1s",
      backoffCoefficient: 2,
      maximumInterval: "30s",
      maximumAttempts: 11,
      nonRetryableErrorTypes: [
        ...NON_RETRYABLE_BOUNDARY_FAILURE_TYPES,
      ] as string[],
    },
  };
}
