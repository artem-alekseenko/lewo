import type { ArtifactBinding } from "./artifacts.js";
import type {
  AgentPolicyVersion,
  CandidateAgentPolicyVersion,
} from "./enums.js";
import type { ExecutionScopeKey, TreeRevision } from "./identifiers.js";
import type {
  BlockedExternalValidationImplementationSource,
  ExecutorBlockedImplementationSource,
  ImplementationSourceProvenance,
  PassedValidationImplementationSource,
} from "./sources.js";

/**
 * Trusted candidate envelope for an implementation report.
 *
 * `policyVersion` is owned by trusted orchestration/assembly code — never
 * parsed from raw `.agent` implementation JSON (the committed schema has no
 * `policy_version` field). It is the observed SemVer
 * ({@link CandidateAgentPolicyVersion}); equality with the closed supported
 * {@link AgentPolicyVersion} is enforced by `validateImplementationReport`.
 */
export interface ImplementationReportCandidateBase {
  report: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalImplementationAttempt: number;
  /** Observed SemVer from assembly — not raw report authority. */
  policyVersion: CandidateAgentPolicyVersion;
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
  expectedTreeRevision: TreeRevision;
  expectedTaskKey: string;
  expectedRequestCorrelationId: string;
  expectedLogicalImplementationAttempt: number;
  expectedAgentPolicyVersion: AgentPolicyVersion;
}
