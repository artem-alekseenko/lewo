import type {
  AgentPolicyVersion,
  NonEmptyExternalBlockCodes,
} from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { EvidenceSetDigest } from "./digests.js";
import type {
  AgentReportTaskId,
  ExecutionScopeKey,
  TreeRevision,
} from "./identifiers.js";
import type { ImplementationSourceProvenance } from "./sources.js";

export interface ReviewerEvidenceSetPayloadV1 {
  schemaVersion: "reviewer-evidence-set/1";
  items: readonly [ArtifactBinding, ...ArtifactBinding[]];
}

export interface ReviewerEvidenceSet {
  payload: ReviewerEvidenceSetPayloadV1;
  digest: EvidenceSetDigest;
}

export interface ValidatedImplementationProvenance {
  report: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  /** Orchestration identity (canonical lowercase taskKey). */
  taskKey: string;
  /**
   * Trusted `.agent` report `task_id` (AgentReportTaskId).
   * Populated only from ValidateImplementationReportInput.expectedReportTaskId
   * after raw report.task_id equality succeeds. Distinct from {@link taskKey}.
   */
  reportTaskId: AgentReportTaskId;
  requestCorrelationId: string;
  logicalImplementationAttempt: number;
  source: ImplementationSourceProvenance;
  validatedTreeRevision: TreeRevision;
  reviewerEvidenceSet: ReviewerEvidenceSet;
}

export interface ValidatedCompletedImplementationReport
  extends ValidatedImplementationProvenance {
  status: "completed";
  /** Copied from trusted candidate envelope after expected equality succeeds. */
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes?: never;
}

export interface ValidatedBlockedImplementationReport
  extends ValidatedImplementationProvenance {
  status: "blocked";
  /** Copied from trusted candidate envelope after expected equality succeeds. */
  policyVersion: AgentPolicyVersion;
  schemaVersion: string;
  declaredExternalBlockCodes: NonEmptyExternalBlockCodes;
}

export type ValidatedImplementationReport =
  | ValidatedCompletedImplementationReport
  | ValidatedBlockedImplementationReport;
