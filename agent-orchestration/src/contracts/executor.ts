import type { AgentPolicyVersion } from "./enums.js";
import type { ExecutionScopeKey, TaskRecoveryContext, WorkspaceRef } from "./identifiers.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import type { CorrectionTrigger } from "./review.js";
import type { ExecutionStageResult } from "./stages.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { TreeRevision } from "./identifiers.js";

/** Rebind immutable executor evidence after a trusted workspace restore. */
export interface ImportContinuationDraftInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  sourceExecutionScopeKey: ExecutionScopeKey;
  sourceTreeRevision: TreeRevision;
  executionDraft: ArtifactBinding;
  workspaceChange: ArtifactBinding;
}

/**
 * Provider-neutral runExecutor Activity input.
 * Raw filesystem paths MUST NOT appear here.
 */
export interface RunExecutorInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  renderAttempt: number;
  /** Closed agent-policy identity for the executor prompt (not provider config). */
  agentPolicyVersion: AgentPolicyVersion;
  /**
   * Optional campaign frozen-definition authority (TA016).
   * Absent on legacy direct RunTask path — digest preimage unchanged.
   */
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  recoveryContext?: TaskRecoveryContext;
}

/**
 * Trusted runCorrection Activity input.
 * Evidence bytes are read only inside the Activity after ArtifactStore verify.
 * Raw filesystem paths MUST NOT appear here.
 */
export interface RunCorrectionInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  renderAttempt: number;
  agentPolicyVersion: AgentPolicyVersion;
  trigger: CorrectionTrigger;
  /** Same optional campaign authority as runExecutor (TA016). */
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  recoveryContext?: TaskRecoveryContext;
}

export type { ExecutionStageResult };

/** Closed executor backend selection (Worker configuration, not Workflow input). */
export type ExecutorBackend = "codex" | "cursor" | "claude";

export const EXECUTOR_BACKENDS: readonly ExecutorBackend[] = [
  "codex",
  "cursor",
  "claude",
] as const;
