/**
 * Development campaign plane contracts (TA016 / capability 003).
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
import type { TrustedPlanSnapshot } from "../plan/types.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";

export type { TrustedTaskExecutionAuthority };

export const DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION =
  "development-run-result/1" as const;

/**
 * Trusted DevelopmentRunWorkflow start payload.
 * taskKey is selected by the supervisor — never caller-supplied.
 */
export interface DevelopmentRunInput {
  readonly plan: TrustedPlanSnapshot;
  readonly executionBaseRevision: TreeRevision;
  readonly runTaskRequestCorrelationId: string;
  readonly orchestrationPolicyVersion: OrchestrationPolicyVersion;
  readonly policyVersion: AgentPolicyVersion;
}

export type DevelopmentRunStage =
  | "STARTED"
  | "PLAN_VERIFIED"
  | "TASK_SELECTED"
  | "DEFINITION_PROVING"
  | "TASK_RUNNING";

/**
 * Compact open-run query. No full task definition / child terminal.
 */
export interface DevelopmentRunStatus {
  readonly stage: DevelopmentRunStage;
  readonly planDigest: TaskPlanDigest;
  readonly activeTaskKey: string | null;
  readonly sourceRunTaskWorkflowId: string | null;
  readonly sourceRunTaskFirstExecutionRunId: string | null;
}

export type DevelopmentRunSupervisorFailureKind =
  | "no_eligible_task"
  | "definition_proof_failed"
  | "child_start_failed"
  | "child_result_invalid"
  | "child_identity_mismatch"
  | "campaign_invariant_failed";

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
 * Campaign closed at ReadyForCommit — operator may then call workflow:commit.
 * Workflow is CLOSED; no durable awaiting_manual_commit.
 */
export interface ReadyForExplicitCommitResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "ready_for_explicit_commit";
  readonly readyForCommit: ReadyForCommitResult;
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

export interface DevelopmentRunTaskFailedResult
  extends DevelopmentRunAuthorityIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION;
  readonly outcome: "failed";
  readonly kind: "run_task";
  readonly runTaskResult: FailedResult;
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
  readonly workflowFailureCode: Extract<
    WorkflowFailureCode,
    "orchestration_invariant_failed"
  >;
  readonly supervisorFailureKind: DevelopmentRunSupervisorFailureKind;
}

export type DevelopmentRunResult =
  | ReadyForExplicitCommitResult
  | DevelopmentRunBlockedResult
  | DevelopmentRunCancelledResult
  | DevelopmentRunTaskFailedResult
  | DevelopmentRunSupervisorFailedResult;
