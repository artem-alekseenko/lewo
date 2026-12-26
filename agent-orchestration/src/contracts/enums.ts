/**
 * Closed enums and orchestration policy contracts (TA004).
 * Do not broaden these to arbitrary `string`.
 */

export type ReviewVerdict = "accepted" | "changes_required" | "blocked";

export type ValidationStatus =
  | "passed"
  | "failed_domain"
  | "blocked_external"
  | "failed_technical";

export type ExternalWorkflowBlockCode =
  | "external_prerequisite"
  | "environment_unavailable"
  | "normative_conflict";

export type NonEmptyExternalBlockCodes = readonly [
  ExternalWorkflowBlockCode,
  ...ExternalWorkflowBlockCode[],
];

export type WorkflowBlockCode =
  | "correction_limit_exceeded"
  | ExternalWorkflowBlockCode;

export type WorkflowFailureCode =
  | "implementation_report_invalid"
  | "review_result_invalid"
  | "execution_draft_invalid"
  | "artifact_digest_mismatch"
  | "review_revision_mismatch"
  | "orchestration_invariant_failed"
  | "correlation_id_reused"
  | "agent_policy_unavailable"
  | "agent_policy_version_mismatch"
  | "task_environment_unavailable"
  /** A prior executor process died after its anti-duplicate spawn claim. */
  | "executor_attempt_interrupted"
  /** A prior reviewer process died after its anti-duplicate spawn claim. */
  | "reviewer_attempt_interrupted";

export type StartRejectionCode =
  | "unknown_orchestration_policy_version"
  | "unknown_agent_policy_version"
  | "invalid_repository_key"
  | "invalid_task_key"
  | "correlation_id_reused";

export type OrchestrationPolicyVersion = "2.0.0";

/**
 * Supported / current start-authority AgentPolicyVersion corresponding to the
 * committed `.agent` policy package (`policy_version` / package `1.0.0`).
 * This constant is the Client/start authority — Workflow code must not read
 * `.agent/**`.
 */
export type AgentPolicyVersion = "1.0.0";

export const SUPPORTED_AGENT_POLICY_VERSION: AgentPolicyVersion = "1.0.0";

/**
 * SemVer-compatible policy version observed on an assembled implementation
 * candidate envelope. Distinct from the closed supported
 * {@link AgentPolicyVersion}: structural decode accepts any non-empty SemVer
 * string so `validateImplementationReport` can emit the normative
 * `agent_policy_version_mismatch` when it differs from
 * `expectedAgentPolicyVersion` (FR-ORCH-075).
 */
export type CandidateAgentPolicyVersion = string & {
  readonly __brand: "CandidateAgentPolicyVersion";
};

export interface OrchestrationPolicy {
  version: OrchestrationPolicyVersion;
  maxCorrectionAttempts: number;
  maxExecutorRenderAttempts: number;
  maxReviewRenderAttempts: number;
}

/**
 * Bounded review policy. Reviews block only for hard reasons, and the review
 * after the last admitted correction is a final round in which only hard
 * reasons may block. A larger budget never made heuristic findings converge.
 */
export const ORCHESTRATION_POLICY: OrchestrationPolicy = {
  version: "2.0.0",
  maxCorrectionAttempts: 3,
  maxExecutorRenderAttempts: 3,
  maxReviewRenderAttempts: 3,
};

/** The only orchestration policy that a start or a running campaign may carry. */
export const SUPPORTED_ORCHESTRATION_POLICY_VERSION: OrchestrationPolicyVersion =
  "2.0.0";

export function isCurrentOrchestrationPolicyVersion(
  value: unknown,
): value is OrchestrationPolicyVersion {
  return value === SUPPORTED_ORCHESTRATION_POLICY_VERSION;
}

/** Complete executor→reviewer passes = 1 initial + maxCorrectionAttempts. */
export function maxCompleteExecutorReviewerPasses(
  policy: OrchestrationPolicy,
): number {
  return 1 + policy.maxCorrectionAttempts;
}

export const EXTERNAL_WORKFLOW_BLOCK_CODES: readonly ExternalWorkflowBlockCode[] =
  [
    "environment_unavailable",
    "external_prerequisite",
    "normative_conflict",
  ] as const;

/** Canonical sort order for external block codes (lexicographic). */
export const EXTERNAL_BLOCK_CODE_ORDER: readonly ExternalWorkflowBlockCode[] = [
  "environment_unavailable",
  "external_prerequisite",
  "normative_conflict",
];
