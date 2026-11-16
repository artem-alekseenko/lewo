/**
 * Nominal identifiers and start-input contracts.
 */

import type {
  AgentPolicyVersion,
  OrchestrationPolicyVersion,
} from "./enums.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import type { OrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { SnapshotObjectRef } from "./review.js";

export type ExecutionScopeKey = string & {
  readonly __brand: "ExecutionScopeKey";
};

export type WorkspaceRef = {
  readonly __brand: "WorkspaceRef";
  readonly id: string;
};

/** Trusted Git/workspace tree identifier (never from LLM / executor). */
export type TreeRevision = string;

/**
 * `.agent` implementation-report / review-result `task_id`.
 * Grammar: `^T[0-9]{3,}$|^POLICY-[A-Z0-9-]+$`
 * Distinct from orchestration `taskKey` (canonical lowercase KEY_PATTERN).
 */
export type AgentReportTaskId = string & {
  readonly __brand: "AgentReportTaskId";
};

/**
 * Opaque artifact reference. Observational only when used bare.
 * Authoritative provenance always uses ArtifactBinding.
 */
export type ArtifactRef = string & {
  readonly __brand: "ArtifactRef";
};

/** Durable handoff describing evidence that may be reused by a retry scope. */
export interface TaskContinuationScope {
  readonly schemaVersion: "task-continuation-scope/1";
  readonly sourceExecutionScopeKey: ExecutionScopeKey;
  readonly sourceBaseRevision: TreeRevision;
  readonly taskKey: string;
  readonly sourceTreeRevision: TreeRevision;
  readonly sourceDefinitionDigest: string;
  readonly agentPolicyVersion: string;
  readonly snapshot: SnapshotObjectRef;
  /** Both fields appear together after a completed executor invocation. */
  readonly draftSnapshot?: SnapshotObjectRef;
  readonly executionDraft?: ArtifactBinding;
  readonly workspaceChange?: ArtifactBinding;
  /** Reusable only for a fully passed gate set over draftSnapshot. */
  readonly validatedSnapshot?: SnapshotObjectRef;
  readonly validationResult?: ArtifactBinding;
}

/** Trusted Workflow-produced handoff metadata for a retry in a new scope. */
export interface TaskRecoveryContext {
  readonly schemaVersion: "task-recovery-context/1";
  readonly reason: "correction_limit" | "retryable_failure";
  readonly previousExecutionScopeKey: ExecutionScopeKey;
  readonly previousRequestCorrelationId: string;
  readonly previousCorrectionAttempts: number;
  readonly previousProviderInvocationAttempts: number | null;
  /** Present only when prior evidence is eligible for continuation reuse. */
  readonly continuationScope?: TaskContinuationScope;
}

/**
 * Architecture-controlled semantic start fields only.
 * Must NOT include executionScopeKey or numeric budget overrides.
 *
 * `taskDefinitionAuthority` is allowed only on campaign-authorized child
 * starts (TA016). Ordinary `workflow:start` / authorizeRerun reject it.
 */
export interface RunTaskInput {
  repositoryKey: string;
  taskKey: string;
  baseRevision: string;
  requestCorrelationId: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: AgentPolicyVersion;
  /** Compact frozen-definition authority from DevelopmentRunWorkflow. */
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  /**
   * Campaign-frozen ordinary-checks authority copied from the bound plan.
   * Absent on legacy campaigns and forbidden on ordinary RunTask starts.
   */
  verificationAuthority?: OrdinaryChecksVerificationAuthority;
  /** Campaign-only context from the immediately preceding retry scope. */
  recoveryContext?: TaskRecoveryContext;
}

/** Campaign child form — authority required. */
export type CampaignRunTaskInput = RunTaskInput & {
  taskDefinitionAuthority: TrustedTaskExecutionAuthority;
};

/** Open-run orchestration stage labels (stub uses STARTED only). */
export type OrchestrationStage =
  | "STARTED"
  | "CONTEXT_LOADED"
  | "WORKSPACE_READY"
  | "EXECUTOR_RUNNING"
  | "EXECUTION_DRAFTED"
  | "VALIDATION_RUNNING"
  | "VALIDATION_PASSED"
  | "VALIDATION_FAILED"
  | "MEASURE_REVISION"
  | "IMPLEMENTATION_ASSEMBLING"
  | "IMPLEMENTATION_REPORT_VALIDATING"
  | "IMPLEMENTATION_REPORTED"
  | "REVIEW_SNAPSHOT_PREPARING"
  | "REVIEW_RUNNING"
  | "REVIEW_RESULT_VALIDATING"
  | "ACCEPTED"
  | "CHANGES_REQUIRED"
  | "CORRECTION_RUNNING"
  | "READY_FOR_COMMIT"
  | "BLOCKED"
  | "CANCELLED"
  | "FAILED";
