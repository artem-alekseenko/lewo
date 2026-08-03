/**
 * Centralized role-specific task queue names (architecture topology).
 */
export const TASK_QUEUES = {
  orchestration: "agent-orchestration",
  workspace: "agent-workspace",
  executor: "agent-executor",
  validation: "agent-validation",
  reportValidator: "agent-report-validator",
  reviewer: "agent-reviewer",
} as const;

export type ActivityWorkerRole =
  | "workspace"
  | "executor"
  | "validation"
  | "report-validator"
  | "reviewer";

export const ACTIVITY_WORKER_ROLES: readonly ActivityWorkerRole[] = [
  "workspace",
  "executor",
  "validation",
  "report-validator",
  "reviewer",
] as const;

export function taskQueueForActivityRole(role: ActivityWorkerRole): string {
  switch (role) {
    case "workspace":
      return TASK_QUEUES.workspace;
    case "executor":
      return TASK_QUEUES.executor;
    case "validation":
      return TASK_QUEUES.validation;
    case "report-validator":
      return TASK_QUEUES.reportValidator;
    case "reviewer":
      return TASK_QUEUES.reviewer;
    default: {
      const _exhaustive: never = role;
      return _exhaustive;
    }
  }
}
