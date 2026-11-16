import type { ArtifactBinding } from "./artifacts.js";
import type { AgentPolicyVersion } from "./enums.js";
import type {
  AgentReportTaskId,
  ExecutionScopeKey,
  WorkspaceRef,
} from "./identifiers.js";
import type { ImplementationSourceProvenance } from "./sources.js";
import type { ValidationStageResult } from "./stages.js";
import type { ImplementationReportCandidateEnvelope } from "./candidates.js";
import type { TreeRevision } from "./identifiers.js";
import type { OrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";

export interface ImportContinuationValidationInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  sourceExecutionScopeKey: ExecutionScopeKey;
  draftTreeRevision: TreeRevision;
  validatedTreeRevision: TreeRevision;
  sourceValidationResult: ArtifactBinding;
  executionDraft: ArtifactBinding;
  workspaceChange: ArtifactBinding;
  taskNamedCommands: readonly string[];
  /** Campaign-frozen ordinary-checks authority. Absent on legacy campaigns. */
  verificationAuthority?: OrdinaryChecksVerificationAuthority;
}

/**
 * Provider-neutral runValidation Activity input.
 * Raw filesystem paths / executable paths / env maps MUST NOT appear here.
 */
export interface RunValidationInput {
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  /** Executor draft_ready binding — re-verified before use. */
  executionDraft: ArtifactBinding;
  /** Executor workspace-change binding — re-verified before use. */
  workspaceChange: ArtifactBinding;
  /**
   * Trusted task-named command strings from orchestration/task context
   * (not agent-authored). Empty when only family gates apply.
   * Exact argv identity strings; never filesystem authority.
   */
  taskNamedCommands: readonly string[];
  /** Campaign-frozen ordinary-checks authority. Absent on legacy campaigns. */
  verificationAuthority?: OrdinaryChecksVerificationAuthority;
}

/**
 * assembleImplementationReport Activity input.
 * Source provenance is trusted Workflow-forwarded metadata; raw report bytes
 * are assembled by this Activity and published as report: ArtifactBinding.
 */
export interface AssembleImplementationReportInput {
  executionScopeKey: ExecutionScopeKey;
  /** Orchestration identity (canonical lowercase KEY_PATTERN). */
  taskKey: string;
  /**
   * `.agent` implementation-report `task_id` (AgentReportTaskId grammar).
   * Written to raw `report.task_id`; never interchangeable with {@link taskKey}.
   */
  reportTaskId: AgentReportTaskId;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  source: ImplementationSourceProvenance;
  /**
   * Executor draft binding used as untrusted content material for the raw
   * `.agent` report body. Required for validation/* sources; forbidden for
   * executor_blocked (content comes from blockerEvidence).
   */
  executionDraft: ArtifactBinding | null;
  /**
   * Executor workspace-change binding for changed_files material.
   * Required for validation/* sources; null for executor_blocked.
   */
  workspaceChange: ArtifactBinding | null;
  /**
   * Observed agent-policy SemVer emitted onto the candidate envelope by trusted
   * assembly. MUST remain structurally SemVer-decodable; closed equality with
   * {@link AgentPolicyVersion} is enforced only by validateImplementationReport.
   */
  observedPolicyVersion: string;
}

export type { ValidationStageResult, ImplementationReportCandidateEnvelope };

/** Closed validation Worker backend — deterministic only (no model). */
export type ValidationWorkerKind = "deterministic";
