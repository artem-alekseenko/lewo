/**
 * Nominal identifiers and start-input contracts.
 */

import type {
  AgentPolicyVersion,
  OrchestrationPolicyVersion,
} from "./enums.js";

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

/**
 * Architecture-controlled semantic start fields only.
 * Must NOT include executionScopeKey or numeric budget overrides.
 */
export interface RunTaskInput {
  repositoryKey: string;
  taskKey: string;
  baseRevision: string;
  requestCorrelationId: string;
  orchestrationPolicyVersion: OrchestrationPolicyVersion;
  policyVersion: AgentPolicyVersion;
}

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
