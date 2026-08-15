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

/**
 * Exhaustive union of all Activity Worker roles (including optional publisher).
 */
export const ACTIVITY_WORKER_ROLES: readonly ActivityWorkerRole[] = [
  "workspace",
  "executor",
  "validation",
  "report-validator",
  "reviewer",
  "commit",
  "publisher",
] as const;

/**
 * Mandatory Activity Worker roles for ordinary local DevelopmentRun campaigns.
 *
 * Explicit list — never inferred by slicing ACTIVITY_WORKER_ROLES or string
 * matching. Publisher is TA018 optional post-completion infrastructure and is
 * intentionally absent.
 */
export const DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES: readonly Exclude<
  ActivityWorkerRole,
  "publisher"
>[] = [
  "workspace",
  "executor",
  "validation",
  "report-validator",
  "reviewer",
  "commit",
] as const;

/**
 * Optional Activity Worker roles for publication (not required for DevelopmentRun).
 */
export const OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES: readonly Extract<
  ActivityWorkerRole,
  "publisher"
>[] = ["publisher"] as const;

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
