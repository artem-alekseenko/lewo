import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { PlanActivities } from "../plan/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";
import type { WorkspaceActivities } from "../workspace/activities.js";

/** Trusted agent-workspace queue Activities (workspace + TA016 plan proof). */
export type WorkspaceQueueActivities = WorkspaceActivities & PlanActivities;

export interface WorkspaceWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: WorkspaceQueueActivities;
}

/**
 * Activity-only workspace Worker options on agent-workspace.
 * Does not host Workflow definitions.
 */
export function buildWorkspaceWorkerOptions(
  input: WorkspaceWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.workspace,
    activities: input.activities,
  };
}

export function assertWorkspaceWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.workspace) {
    throw new Error(
      `workspace Worker must use taskQueue=${TASK_QUEUES.workspace}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("workspace Worker must register workspace Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = [
    "assertDevelopmentRuntimeIdentity",
    "captureTaskContinuation",
    "cleanupCancellationSnapshotAuthorizations",
    "cleanupWorkspace",
    "loadTaskContext",
    "measureWorkspaceRevision",
    "prepareReviewSnapshot",
    "prepareWorkspace",
    "proveTrustedTaskDefinition",
    "restoreTaskContinuation",
  ];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `workspace Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "workspace Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
