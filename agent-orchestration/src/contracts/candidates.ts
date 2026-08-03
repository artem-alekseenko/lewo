import type { ArtifactBinding } from "./artifacts.js";
import type { ExecutionScopeKey } from "./identifiers.js";
import type {
  BlockedExternalValidationImplementationSource,
  ExecutorBlockedImplementationSource,
  ImplementationSourceProvenance,
  PassedValidationImplementationSource,
} from "./sources.js";

export interface ImplementationReportCandidateBase {
  report: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalImplementationAttempt: number;
  source: ImplementationSourceProvenance;
}

export interface CompletedImplementationReportCandidateEnvelope
  extends ImplementationReportCandidateBase {
  status: "completed";
  source: PassedValidationImplementationSource;
}

export interface BlockedImplementationReportCandidateEnvelope
  extends ImplementationReportCandidateBase {
  status: "blocked";
  source:
    | ExecutorBlockedImplementationSource
    | BlockedExternalValidationImplementationSource;
}

export type ImplementationReportCandidateEnvelope =
  | CompletedImplementationReportCandidateEnvelope
  | BlockedImplementationReportCandidateEnvelope;

export interface ValidateImplementationReportInput {
  candidate: ImplementationReportCandidateEnvelope;
  expectedSource: ImplementationSourceProvenance;
  expectedExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: string;
  expectedTaskKey: string;
  expectedRequestCorrelationId: string;
  expectedLogicalImplementationAttempt: number;
  expectedAgentPolicyVersion: string;
}
