import type { NativeConnection, WorkerOptions } from "@temporalio/worker";
import type { ValidationActivities } from "../validation/activities.js";
import { TASK_QUEUES } from "../runtime/task-queues.js";

export interface ValidationWorkerCreateInput {
  connection: NativeConnection;
  namespace: string;
  activities: ValidationActivities;
}

/**
 * Activity-only validation Worker options on agent-validation.
 * Does not host Workflow definitions.
 */
export function buildValidationWorkerOptions(
  input: ValidationWorkerCreateInput,
): WorkerOptions {
  return {
    connection: input.connection,
    namespace: input.namespace,
    taskQueue: TASK_QUEUES.validation,
    activities: input.activities,
  };
}

export function assertValidationWorkerIsActivityOnly(
  options: WorkerOptions,
): void {
  if (options.taskQueue !== TASK_QUEUES.validation) {
    throw new Error(
      `validation Worker must use taskQueue=${TASK_QUEUES.validation}`,
    );
  }
  if (options.activities === undefined) {
    throw new Error("validation Worker must register validation Activities");
  }
  const names = Object.keys(options.activities).sort();
  const expected = ["assembleImplementationReport", "importContinuationValidation", "runValidation"];
  if (JSON.stringify(names) !== JSON.stringify(expected)) {
    throw new Error(
      `validation Worker must register exactly ${expected.join(", ")}`,
    );
  }
  if (
    options.workflowsPath !== undefined ||
    options.workflowBundle !== undefined
  ) {
    throw new Error(
      "validation Worker must not host Workflow definitions (Activity-only trust boundary)",
    );
  }
}
