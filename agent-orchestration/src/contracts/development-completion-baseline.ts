/**
 * Legacy / pre-control-plane development completion baseline (TA019).
 *
 * Distinct from TrustedTaskCompletion (TA017): baseline authority never
 * synthesizes RunTask / CommitTask / acceptedRevision / committedRevision.
 */

import type { TaskDefinitionDigest, TaskPlanDigest } from "./digests.js";
import type { TreeRevision } from "./identifiers.js";

/** Human-reviewed source artifact schema (Git blob JSON). */
export const DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION =
  "development-completion-baseline/1" as const;

/** Trusted bound baseline carried in campaign state. */
export const TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION =
  "trusted-development-completion-baseline/1" as const;

/**
 * Source artifact shape (repository file). No Temporal IDs, digests, or
 * revisions — only explicit Speckit source task ids.
 */
export interface DevelopmentCompletionBaselineSourceV1 {
  readonly schemaVersion: typeof DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION;
  readonly completedSourceTaskIds: readonly string[];
}

/**
 * One baseline-completed task projected for eligibility.
 * definitionDigest is taken only from the bound TrustedPlanSnapshot.
 */
export interface BaselineTaskCompletion {
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
  /** Original Speckit id (e.g. T097) for audit of the source assertion. */
  readonly sourceTaskId: string;
}

/**
 * Compact trusted baseline authority bound at Client/plan boundary.
 * Survives Continue-As-New without re-reading mutable Markdown.
 */
export interface TrustedDevelopmentCompletionBaselineV1 {
  readonly schemaVersion: typeof TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  readonly planDigest: TaskPlanDigest;
  readonly baselineSourceLocator: string;
  readonly baselineDigest: TaskPlanDigest;
  readonly tasks: readonly BaselineTaskCompletion[];
}

/** Bounded pause reason categories exposed in query state (no raw errors). */
export type DevelopmentRunPauseReason =
  | "operator_requested"
  | "run_task_blocked"
  | "run_task_failed_retryable"
  | "after_commit_before_next"
  /** TA025: commit/ref settled; checked-out target sync not proven coherent. */
  | "checkout_synchronization_required"
  /**
   * TA028: current task settled; next eligible task belongs to a different
   * frozen trusted phase. Resume (no task/phase injection) authorizes the
   * already-selected next-phase task.
   */
  | "phase_boundary";

/** Retry-safe vs terminal classification for blocked/failed recovery. */
export type DevelopmentRunResumeClassification =
  | "retry_safe"
  | "terminal";
