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
  commit: "agent-commit",
  publisher: "agent-publisher",
} as const;

export type ActivityWorkerRole =
  | "workspace"
  | "executor"
  | "validation"
  | "report-validator"
  | "reviewer"
  | "commit"
  | "publisher";

export const ACTIVITY_WORKER_ROLES: readonly ActivityWorkerRole[] = [
  "workspace",
  "executor",
  "validation",
  "report-validator",
  "reviewer",
  "commit",
  "publisher",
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
    case "commit":
      return TASK_QUEUES.commit;
    case "publisher":
      return TASK_QUEUES.publisher;
    default: {
      const _exhaustive: never = role;
      return _exhaustive;
    }
  }
}
