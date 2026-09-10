import { NON_RETRYABLE_BOUNDARY_FAILURE_TYPES } from "../pure/activity-failure-types.js";
import { TASK_QUEUES } from "./task-queues.js";

/**
 * Commit Activity schedule options.
 *
 * No `heartbeatTimeout`: `commitAcceptedRevision` is a synchronous Git transition
 * without heartbeat progress. A heartbeat timeout without heartbeats is unusable.
 */
export const COMMIT_ACCEPTED_REVISION_START_TO_CLOSE_TIMEOUT = "10m" as const;

export function commitAcceptedRevisionActivityOptions(): {
  taskQueue: typeof TASK_QUEUES.commit;
  startToCloseTimeout: typeof COMMIT_ACCEPTED_REVISION_START_TO_CLOSE_TIMEOUT;
  retry: {
    initialInterval: string;
    backoffCoefficient: number;
    maximumInterval: string;
    maximumAttempts: number;
    nonRetryableErrorTypes: string[];
  };
} {
  return {
    taskQueue: TASK_QUEUES.commit,
    startToCloseTimeout: COMMIT_ACCEPTED_REVISION_START_TO_CLOSE_TIMEOUT,
    retry: {
      initialInterval: "1s",
      backoffCoefficient: 2,
      maximumInterval: "30s",
      maximumAttempts: 11,
      // One canonical closed list — do not re-append TA012 codes here.
      nonRetryableErrorTypes: [
        ...NON_RETRYABLE_BOUNDARY_FAILURE_TYPES,
      ] as string[],
    },
  };
}
