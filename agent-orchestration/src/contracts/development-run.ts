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
  ReadyForCommitResult,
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

/** TA016/TA017 Continue-As-New checkpoint (no baseline field). */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION =
  "development-run-checkpoint/1" as const;

/** TA019 Continue-As-New checkpoint carrying compact baseline authority. */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2 =
  "development-run-checkpoint/2" as const;

/**
 * TA026 Continue-As-New checkpoint: TA019 baseline carriage plus the frozen
 * campaign `requiredRuntimeIdentity`. Pre-TA026 v1/v2 checkpoints remain
 * replay-compatible without this field.
 */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3 =
  "development-run-checkpoint/3" as const;

/**
 * TA030 Continue-As-New checkpoint: TA026 identity plus frozen campaign
 * resource-budget state (null when budget policy is disabled).
 */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4 =
  "development-run-checkpoint/4" as const;

/**
 * Task-window checkpoint: preserves TA030 resource state plus the trusted
 * task-count window. Older v1-v4 histories remain replay-compatible.
 */
export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5 =
  "development-run-checkpoint/5" as const;

export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6 =
  "development-run-checkpoint/6" as const;

export const TA017_AUTONOMOUS_LOOP_PATCH = "ta017-autonomous-loop-v1" as const;

/** TA019 resumable campaign + baseline adoption version gate. */
export const TA019_RESUMABLE_CAMPAIGN_PATCH =
  "ta019-resumable-campaign-v1" as const;

/**
 * TA020 campaign-scoped RunTask child Workflow ID.
 * Histories without this marker keep legacy `lewo:v1:<repo>:<task>`.
 */
export const TA020_CAMPAIGN_RUN_TASK_ID_PATCH =
  "ta020-campaign-run-task-id-v1" as const;

/**
 * TA025 checked-out target synchronization after autonomous commit.
 * Histories without this marker retain pre-TA025 post-commit advancement.
 */
export const TA025_CHECKOUT_SYNC_PATCH =
  "ta025-checkout-target-sync-v1" as const;

/**
 * Trusted DevelopmentRunWorkflow start payload (external client start only).
 * taskKey / completed / commit authority are never caller-supplied.
 *
 * TA019: `completionBaseline` is null on ordinary `development:start` and
 * non-null only on the distinct `development:adopt` path after trusted bind.
 *
 * TA026: `requiredRuntimeIdentity` is the live development runtime identity
 * proven at start/adopt. Absent on pre-TA026 histories (replay).
 */
export interface DevelopmentRunInput {
  readonly plan: TrustedPlanSnapshot;
  readonly executionBaseRevision: TreeRevision;
  readonly runTaskRequestCorrelationId: string;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  /**
   * Bound legacy baseline or null. Absent on pre-TA019 histories (replay).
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
   * TA030 campaign continuation budget. Absent/null on pre-TA030 and on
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
 * TA026 live runtime identity binding version gate.
 * Histories without this marker skip Activity identity assert.
 */
export const TA026_RUNTIME_IDENTITY_PATCH =
  "ta026-runtime-identity-v1" as const;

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
 *
 * V1: pre-TA019 (replay). V2: carries compact baseline authority.
 */
export interface DevelopmentRunCheckpointV1 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
}

export interface DevelopmentRunCheckpointV2 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  /** Compact baseline authority; null when campaign started without adopt. */
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
}

/**
 * TA026 checkpoint: preserves the exact campaign-start runtime identity across
 * every Continue-As-New hop. `requiredRuntimeIdentity` is mandatory and
 * must be the canonical digest wire form — absence is legacy v1/v2 only,
 * never silent null on v3.
 */
export interface DevelopmentRunCheckpointV3 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
  /** Exact frozen identity from campaign creation — never recomputed. */
  readonly requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
}

/**
 * TA030 checkpoint. `resourceBudget` is null when the campaign froze no
 * budget policy. Usage is Workflow-derived and cannot appear on initial input.
 */
export interface DevelopmentRunCheckpointV4 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
  readonly requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly resourceBudget: CampaignResourceBudgetStateV1 | null;
}

/** TA031 task-window checkpoint (identity/baseline stay mandatory as v4). */
export interface DevelopmentRunCheckpointV5 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
  readonly requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly resourceBudget: CampaignResourceBudgetStateV1 | null;
  readonly taskBatch: CampaignTaskBatchStateV1;
}

export interface DevelopmentRunCheckpointV6 {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V6;
  readonly plan: TrustedPlanSnapshot;
  readonly completed: readonly TrustedTaskCompletion[];
  readonly completionBaseline: TrustedDevelopmentCompletionBaselineV1 | null;
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
  readonly requiredRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly resourceBudget: CampaignResourceBudgetStateV1 | null;
  readonly taskBatch: CampaignTaskBatchStateV1 | null;
  readonly phaseWindow: CampaignPhaseWindowStateV1;
}

export type DevelopmentRunCheckpoint =
  | DevelopmentRunCheckpointV1
  | DevelopmentRunCheckpointV2
  | DevelopmentRunCheckpointV3
  | DevelopmentRunCheckpointV4
  | DevelopmentRunCheckpointV5
  | DevelopmentRunCheckpointV6;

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
 * TA019 extends with baseline counts, pause/resume visibility.
 * TA028 adds optional `phaseBoundary` while paused at a trusted phase edge.
 */
export interface DevelopmentRunStatus {
  readonly stage: DevelopmentRunStage;
  readonly planDigest: TaskPlanDigest;
  /** Absent in status payloads from workers compiled before commit conventions. */
  readonly sourcePlanLocator?: string;
  readonly activeTaskKey: string | null;
  readonly sourceRunTaskWorkflowId: string | null;
  readonly sourceRunTaskFirstExecutionRunId: string | null;
  /** Autonomous TA017 TrustedTaskCompletion count (excludes baseline). */
  readonly completedCount: number;
  readonly executionBaseRevision: TreeRevision;
  readonly commitWorkflowId: string | null;
  /** running | paused — application campaign status (not Temporal native PAUSED). */
  readonly campaignStatus: DevelopmentRunCampaignStatus;
  /** Legacy baseline completion count (0 when no baseline). */
  readonly baselineCompletedCount: number;
  /** Same as completedCount; explicit alias for operator clarity. */
  readonly autonomousCompletedCount: number;
  /** Bounded pause category; null when not paused. */
  readonly pauseReason: DevelopmentRunPauseReason | null;
  /** Whether operator resume is allowed in the current paused state. */
  readonly resumeAllowed: boolean;
  /**
   * Frozen phase-edge context. Non-null only while pauseReason=phase_boundary.
   * Absent on pre-TA028 query payloads (decode defaults to null).
   */
  readonly phaseBoundary: DevelopmentRunPhaseBoundary | null;
  /**
   * TA030 campaign resource budget. Absent on pre-TA030 payloads (decode
   * defaults to null). Null when the campaign froze no budget policy.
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
 * Campaign closed at ReadyForCommit — TA016 / pre-patch replay only.
 * Workflow is CLOSED; no durable awaiting_manual_commit.
 */
export interface ReadyForExplicitCommitResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "ready_for_explicit_commit";
  readonly readyForCommit: ReadyForCommitResult;
}

/**
 * Full autonomous campaign completed (all plan tasks accounted for).
 *
 * `completed` remains TA017 TrustedTaskCompletion[] only — never includes
 * legacy baseline entries. Optional `completionBaseline` exposes provenance.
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
   * Absent on pre-TA019 / baseline-empty campaigns (backward compatible).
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
  | ReadyForExplicitCommitResult
  | DevelopmentRunCampaignCompletedResult
  | DevelopmentRunBlockedResult
  | DevelopmentRunCancelledResult
  | DevelopmentRunCancelledAfterCommitResult
  | DevelopmentRunTaskFailedResult
  | DevelopmentRunCommitFailedResult
  | DevelopmentRunSupervisorFailedResult;
