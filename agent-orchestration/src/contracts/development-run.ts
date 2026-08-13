/**
 * Development campaign plane contracts (TA016 / TA017 / capability 003).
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

export type { TrustedTaskExecutionAuthority };

export const DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION =
  "development-run-result/1" as const;

export const DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION =
  "development-run-checkpoint/1" as const;

export const TA017_AUTONOMOUS_LOOP_PATCH = "ta017-autonomous-loop-v1" as const;

/**
 * Trusted DevelopmentRunWorkflow start payload (external client start only).
 * taskKey / completed / commit authority are never caller-supplied.
 */
export interface DevelopmentRunInput {
  readonly plan: TrustedPlanSnapshot;
  readonly executionBaseRevision: TreeRevision;
  readonly runTaskRequestCorrelationId: string;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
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
  readonly executionBaseRevision: TreeRevision;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
  readonly status: "running";
}

export type DevelopmentRunStage =
  | "STARTED"
  | "PLAN_VERIFIED"
  | "TASK_SELECTED"
  | "DEFINITION_PROVING"
  | "TASK_RUNNING"
  | "COMMIT_RUNNING"
  | "TASK_COMPLETED";

/**
 * Compact open-run query. No full task definition / child terminal / Run ID authority.
 */
export interface DevelopmentRunStatus {
  readonly stage: DevelopmentRunStage;
  readonly planDigest: TaskPlanDigest;
  readonly activeTaskKey: string | null;
  readonly sourceRunTaskWorkflowId: string | null;
  readonly sourceRunTaskFirstExecutionRunId: string | null;
  readonly completedCount: number;
  readonly executionBaseRevision: TreeRevision;
  readonly commitWorkflowId: string | null;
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
 * Full autonomous campaign completed (all plan tasks trusted-completed).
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
