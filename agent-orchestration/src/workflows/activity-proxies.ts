import { proxyActivities, type RetryPolicy } from "@temporalio/workflow";
import type { CommitActivities } from "../commit/activities.js";
import type { ExecutorActivities } from "../executor/activities.js";
import type { PlanActivities } from "../plan/activities.js";
import type { ReportValidatorActivities } from "../report-validator/activities.js";
import type { ReviewerActivities } from "../reviewer/activities.js";
import type { ValidationActivities } from "../validation/activities.js";
import type { WorkspaceActivities } from "../workspace/activities.js";
import { NON_RETRYABLE_BOUNDARY_FAILURE_TYPES } from "../pure/activity-failure-types.js";
import { MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT } from "../pure/model-activity-timeouts.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

const DEFAULT_RETRY: RetryPolicy = {
  initialInterval: "1s",
  backoffCoefficient: 2,
  maximumInterval: "30s",
  maximumAttempts: 8,
  nonRetryableErrorTypes: [...NON_RETRYABLE_BOUNDARY_FAILURE_TYPES] as string[],
};

/** Workspace queue — context, prepare, measure, snapshot, cleanup. */
export const workspace = proxyActivities<WorkspaceActivities>({
  taskQueue: TASK_QUEUES.workspace,
  startToCloseTimeout: "10m",
  heartbeatTimeout: "30s",
  retry: DEFAULT_RETRY,
});

/**
 * Plan definition-proof Activities share the trusted agent-workspace queue
 * (repository capability). Not a new task queue.
 */
export const plan = proxyActivities<PlanActivities>({
  taskQueue: TASK_QUEUES.workspace,
  startToCloseTimeout: "5m",
  heartbeatTimeout: "30s",
  retry: DEFAULT_RETRY,
});

/** Executor queue — runExecutor / runCorrection. */
export const executor = proxyActivities<ExecutorActivities>({
  taskQueue: TASK_QUEUES.executor,
  startToCloseTimeout: MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT,
  heartbeatTimeout: "60s",
  retry: DEFAULT_RETRY,
});

/** Validation queue — runValidation / assembleImplementationReport. */
export const validation = proxyActivities<ValidationActivities>({
  taskQueue: TASK_QUEUES.validation,
  startToCloseTimeout: "15m",
  heartbeatTimeout: "30s",
  retry: DEFAULT_RETRY,
});

/** A partial validation can already own immutable gate logs for this scope. */
export const validationRun = proxyActivities<Pick<ValidationActivities, "runValidation">>({
  taskQueue: TASK_QUEUES.validation,
  startToCloseTimeout: "20m",
  heartbeatTimeout: "30s",
  retry: { ...DEFAULT_RETRY, maximumAttempts: 1 },
});

/** Report-validator queue — typed validate* Activity results. */
export const reportValidator = proxyActivities<ReportValidatorActivities>({
  taskQueue: TASK_QUEUES.reportValidator,
  startToCloseTimeout: "5m",
  retry: DEFAULT_RETRY,
});

/** Reviewer queue — runReviewer. */
export const reviewer = proxyActivities<ReviewerActivities>({
  taskQueue: TASK_QUEUES.reviewer,
  startToCloseTimeout: MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT,
  heartbeatTimeout: "60s",
  retry: DEFAULT_RETRY,
});

/** Cleanup uses a non-cancellable scope in Workflow; keep Activity cancellable-safe. */
export const workspaceCleanup = proxyActivities<
  Pick<
    WorkspaceActivities,
    "cleanupWorkspace" | "cleanupCancellationSnapshotAuthorizations"
  >
>({
  taskQueue: TASK_QUEUES.workspace,
  startToCloseTimeout: "10m",
  retry: {
    ...DEFAULT_RETRY,
    maximumAttempts: 13,
  },
});

/**
 * TA025 resume-time checkout coherence proof on the commit Worker.
 * Never creates commits or mutates target refs.
 */
export const commitCheckout = proxyActivities<
  Pick<CommitActivities, "proveCheckedOutTargetCoherent">
>({
  taskQueue: TASK_QUEUES.commit,
  startToCloseTimeout: "2m",
  retry: DEFAULT_RETRY,
});
