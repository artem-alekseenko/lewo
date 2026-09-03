/**
 * Trusted task-count execution window for DevelopmentRunWorkflow.
 *
 * The limit is an operator-selected campaign policy, never a task selector:
 * eligibility remains exclusively derived from the frozen plan plus trusted
 * completions. A window stops only after a successful CommitTask settlement.
 */

export const CAMPAIGN_TASK_BATCH_SCHEMA_VERSION =
  "campaign-task-batch/1" as const;

/** Keep checkpoint/status payloads bounded independently of plan size. */
export const MAX_CAMPAIGN_TASKS_PER_RUN = 10_000;

/**
 * Durable state of the currently active execution window. `completedInRun`
 * excludes adopted baseline tasks and advances only after an irreversible
 * successful CommitTask.
 */
export interface CampaignTaskBatchStateV1 {
  readonly schemaVersion: typeof CAMPAIGN_TASK_BATCH_SCHEMA_VERSION;
  readonly maxTasksPerRun: number;
  readonly completedInRun: number;
}

/** Compact, operator-facing projection of the frozen execution window. */
export interface DevelopmentRunTaskBatchStatus {
  readonly maxTasksPerRun: number;
  readonly completedInRun: number;
  readonly remainingInRun: number;
}
