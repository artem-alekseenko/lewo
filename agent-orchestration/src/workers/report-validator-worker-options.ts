import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { ReportValidatorActivities } from "../report-validator/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface ReportValidatorWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: ReportValidatorActivities;
}

/**
 * Activity-only report-validator Worker options on agent-report-validator.
 * Does not host Workflow definitions.
 */
export function buildReportValidatorWorkerOptions(
  input: ReportValidatorWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.reportValidator,
    activities: input.activities,
  };
}

export function assertReportValidatorWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.reportValidator) {
    throw new Error(
      `report-validator Worker must use taskQueue=${TASK_QUEUES.reportValidator}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error(
      "report-validator Worker must register validator Activities",
    );
  }
  const names = Object.keys(options.activities).sort();
  const expected = ["validateImplementationReport", "validateReviewResult"];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `report-validator Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "report-validator Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
