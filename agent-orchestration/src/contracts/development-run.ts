/**
 * Development campaign plane contracts (TA016 / TA017 / TA019 / capability 003).
 */

import type {
  AgentPolicyVersion,
  OrchestrationPolicyVersion,
  WorkflowFailureCode,
} from "./enums.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "./digests.js";
import type { TreeRevision } from "./identifiers.js";
import type {
  BlockedResult,
  CancelledResult,
  FailedResult,
} from "./results.js";
import type { CommitFailedResult } from "./commit.js";
import type { TrustedPlanSnapshot } from "../plan/types.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import type {
  DevelopmentRunPauseReason,
  TrustedDevelopmentCompletionBaselineV1,
} from "./development-completion-baseline.js";
import type { DevelopmentRuntimeIdentityDigest } from "./development-runtime-identity.js";
import type { CampaignResourceBudgetPolicyV1 } from "./campaign-resource-budget.js";
import type {
  CampaignResourceBudgetStateV1,
  DevelopmentRunResourceBudgetStatus,
} from "./campaign-resource-budget.js";
import type {
  CampaignTaskBatchStateV1,
  DevelopmentRunTaskBatchStatus,
} from "./campaign-task-batch.js";
import type { CampaignPhaseWindowStateV1 } from "./campaign-phase-window.js";

export type { TrustedTaskExecutionAuthority };
export type {
  BaselineTaskCompletion,
  DevelopmentCompletionBaselineSourceV1,
  DevelopmentRunPauseReason,
  DevelopmentRunResumeClassification,
  TrustedDevelopmentCompletionBaselineV1,
} from "./development-completion-baseline.js";

export const DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION =
  "development-run-result/1" as const;

/** Continue-As-New checkpoint. Every field is present; an unused one is null. */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION =
  "development-run-checkpoint/7" as const;

/**
 * Trusted DevelopmentRunWorkflow start payload (external client start only).
 * taskKey / completed / commit authority are never caller-supplied.
 *
 * TA019: `completionBaseline` is null on ordinary `development:start` and
 * non-null only on the distinct `development:adopt` path after trusted bind.
 *
 * TA026: `requiredRuntimeIdentity` is the live development runtime identity
 * proven at start/adopt.
 */
export interface DevelopmentRunInput {
  readonly plan: TrustedPlanSnapshot;
  readonly executionBaseRevision: TreeRevision;
  readonly runTaskRequestCorrelationId: string;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  /**
   * Bound baseline or null. Absent when the campaign adopts no baseline.
   * Never a TrustedTaskCompletion[] injection.
   */
  readonly completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
  /**
   * Live development runtime implementation identity proven at client start.
   * Frozen trusted input for Activity-side TOCTOU binding — never computed
   * inside Workflow code. Canonical `development-runtime-identity/1` digest.
   */
  readonly requiredRuntimeIdentity?: DevelopmentRuntimeIdentityDigest;
  /**
   * TA030 campaign continuation budget. Absent or null on
   * campaigns started without budget flags. Operator cannot inject usage.
   */
  readonly resourceBudgetPolicy?: CampaignResourceBudgetPolicyV1 | null;
  /**
   * Optional trusted execution-window size. It limits committed autonomous
   * tasks per run window; it never selects tasks or overrides phase authority.
   */
  readonly maxTasksPerRun?: number;
  readonly maxPhasesPerRun?: number;
}

/**
 * Canonical trusted completion — commit-bound only (TA017).
 * commitRunId / completedAtUtc / current Run ID are NOT authority.
 */
export interface TrustedTaskCompletion {
  readonly planDigest: TaskPlanDigest;
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
  /** Exact accepted TreeRevision that was committed. */
  readonly acceptedRevision: TreeRevision;
  /** Resulting commit id from successful CommitTaskWorkflow. */
  readonly committedRevision: TreeRevision;
  readonly sourceRunTaskWorkflowId: string;
  readonly sourceRunTaskFirstExecutionRunId: string;
  /** Deterministic CommitTaskWorkflow ID from source firstExecutionRunId. */
  readonly commitWorkflowId: string;
}

/**
 * Compact Continue-As-New checkpoint (supervisor-only; not externally startable).
 * At a Continue-As-New boundary: status=running, no activeTaskKey, both children
 * terminal, completed.length > 0, executionBaseRevision == last committedRevision.
 */
export interface DevelopmentRunCheckpoint {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  /** Compact baseline authority; null when the campaign started without adopt. */
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
  /** Exact identity frozen at campaign start. It is never recomputed. */
  readonly requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest | null;
  /** Workflow-derived budget state; null when no budget policy was frozen. */
  readonly resourceBudget: CampaignResourceBudgetStateV1 | null;
  readonly taskBatch: CampaignTaskBatchStateV1 | null;
  readonly phaseWindow: CampaignPhaseWindowStateV1 | null;
}

export type DevelopmentRunStage =
  | "STARTED"
  | "PLAN_VERIFIED"
  | "TASK_SELECTED"
  | "DEFINITION_PROVING"
  | "TASK_RUNNING"
  | "COMMIT_RUNNING"
  | "TASK_COMPLETED"
  | "PAUSED";

export type DevelopmentRunCampaignStatus = "running" | "paused";

/**
 * Bounded phase-transition context while `pauseReason=phase_boundary`.
 * Values come only from the frozen TrustedPlanSnapshot / checkpoint plan.
 */
export interface DevelopmentRunPhaseBoundary {
  readonly completedPhaseKey: string;
  readonly nextPhaseKey: string;
  readonly nextTaskKey: string;
}

/**
 * Compact open-run query. No full task definition / child terminal / Run ID authority.
 */
export interface DevelopmentRunStatus {
  readonly stage: DevelopmentRunStage;
  readonly planDigest: TaskPlanDigest;
  readonly sourcePlanLocator: string;
  readonly activeTaskKey: string | null;
  readonly sourceRunTaskWorkflowId: string | null;
  readonly sourceRunTaskFirstExecutionRunId: string | null;
  /** Autonomous TA017 TrustedTaskCompletion count (excludes baseline). */
  readonly completedCount: number;
  readonly executionBaseRevision: TreeRevision;
  readonly commitWorkflowId: string | null;
  /** running | paused — application campaign status (not Temporal native PAUSED). */
  readonly campaignStatus: DevelopmentRunCampaignStatus;
  /** Baseline completion count (0 when no baseline). */
  readonly baselineCompletedCount: number;
  /** Same as completedCount; explicit alias for operator clarity. */
  readonly autonomousCompletedCount: number;
  /** Bounded pause category; null when not paused. */
  readonly pauseReason: DevelopmentRunPauseReason | null;
  /** Whether operator resume is allowed in the current paused state. */
  readonly resumeAllowed: boolean;
  /**
   * Frozen phase-edge context. Non-null only while pauseReason=phase_boundary.
   */
  readonly phaseBoundary: DevelopmentRunPhaseBoundary | null;
  /**
   * Campaign resource budget. Null when the campaign froze no budget policy.
   */
  readonly resourceBudget: DevelopmentRunResourceBudgetStatus | null;
  /** Null when this campaign was launched without a task-count window. */
  readonly taskBatch: DevelopmentRunTaskBatchStatus | null;
}

export type DevelopmentRunSupervisorFailureKind =
  | "no_eligible_task"
  | "definition_proof_failed"
  | "child_start_failed"
  | "child_result_invalid"
  | "child_identity_mismatch"
  | "campaign_invariant_failed"
  | "commit_child_start_failed"
  | "commit_result_invalid"
  | "commit_identity_mismatch"
  | "continuation_rejected"
  | "checkpoint_invalid"
  | "none_eligible_partial"
  /** Initial-start capacity preflight failed before any child/Activity side effect. */
  | "campaign_payload_capacity_exceeded";

/** Shared campaign identity fields on successful child terminals. */
export interface DevelopmentRunAuthorityIdentity {
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  readonly executionBaseRevision: TreeRevision;
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
  readonly sourceRunTaskWorkflowId: string;
  readonly sourceRunTaskFirstExecutionRunId: string;
}

/**
 * Full autonomous campaign completed (all plan tasks accounted for).
 *
 * `completed` remains TA017 TrustedTaskCompletion[] only — never includes
 * baseline entries. Optional `completionBaseline` exposes provenance.
 */
export interface DevelopmentRunCampaignCompletedResult {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "completed";
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  /** Final execution base after last trusted commit. */
  readonly executionBaseRevision: TreeRevision;
  readonly completed: readonly TrustedTaskCompletion[];
  /**
   * Explicit baseline provenance when the campaign was adopted.
   * Absent on campaigns without a baseline.
   */
  readonly completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
}

export interface DevelopmentRunBlockedResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "blocked";
  readonly runTaskResult: BlockedResult;
}

export interface DevelopmentRunCancelledResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "cancelled";
  readonly runTaskResult: CancelledResult;
}

/**
 * Campaign cancelled AFTER irreversible CommitTask settlement succeeded.
 * Retains TrustedTaskCompletion; never Continue-As-New; never starts next task.
 * Distinct from RunTask CancelledResult (DevelopmentRunCancelledResult).
 */
export interface DevelopmentRunCancelledAfterCommitResult {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "cancelled";
  readonly kind: "after_commit";
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  /** executionBaseRevision after the committed task (== last committedRevision). */
  readonly executionBaseRevision: TreeRevision;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly completionBaseline?: TrustedDevelopmentCompletionBaselineV1 | null;
}

export interface DevelopmentRunTaskFailedResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "failed";
  readonly kind: "run_task";
  readonly runTaskResult: FailedResult;
}

export interface DevelopmentRunCommitFailedResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "failed";
  readonly kind: "commit";
  readonly commitWorkflowId: string;
  readonly commitResult: CommitFailedResult;
}

export interface DevelopmentRunSupervisorFailedResult {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "failed";
  readonly kind: "supervisor";
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  readonly planSourceRevision: TreeRevision;
  readonly sourcePlanLocator: string;
  readonly executionBaseRevision: TreeRevision;
  readonly taskKey?: string;
  readonly definitionDigest?: TaskDefinitionDigest;
  readonly sourceRunTaskWorkflowId?: string;
  readonly sourceRunTaskFirstExecutionRunId?: string;
  readonly commitWorkflowId?: string;
  readonly workflowFailureCode: Extract<
    WorkflowFailureCode,
    "orchestration_invariant_failed"
  >;
  readonly supervisorFailureKind: DevelopmentRunSupervisorFailureKind;
}

export type DevelopmentRunResult =
  | DevelopmentRunCampaignCompletedResult
  | DevelopmentRunBlockedResult
  | DevelopmentRunCancelledResult
  | DevelopmentRunCancelledAfterCommitResult
  | DevelopmentRunTaskFailedResult
  | DevelopmentRunCommitFailedResult
  | DevelopmentRunSupervisorFailedResult;
