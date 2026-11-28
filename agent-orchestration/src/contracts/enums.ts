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

export type OrchestrationPolicyVersion =
  | "1.0.0"
  | "1.1.0"
  | "1.2.0"
  | "1.3.0"
  | "1.4.0"
  | "2.0.0";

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

export interface OrchestrationPolicyV1 {
  version: OrchestrationPolicyVersion;
  maxCorrectionAttempts: number;
  maxExecutorRenderAttempts: number;
  maxReviewRenderAttempts: number;
}

/**
 * Pre-TA030 orchestration policy. Frozen for replay of histories that
 * recorded `orchestrationPolicyVersion: "1.0.0"`.
 * Effective complete executor/reviewer passes = 1 initial + 3 corrections = 4.
 */
export const ORCHESTRATION_POLICY_V1: OrchestrationPolicyV1 = {
  version: "1.0.0",
  maxCorrectionAttempts: 3,
  maxExecutorRenderAttempts: 2,
  maxReviewRenderAttempts: 2,
};

/**
 * TA030 orchestration policy: exactly one additional complete
 * executor/reviewer pass versus 1.0.0.
 * Effective complete executor/reviewer passes = 1 initial + 4 corrections = 5.
 */
export const ORCHESTRATION_POLICY_V1_1: OrchestrationPolicyV1 = {
  version: "1.1.0",
  maxCorrectionAttempts: 4,
  maxExecutorRenderAttempts: 2,
  maxReviewRenderAttempts: 2,
};

/**
 * Current policy: one additional correction and one additional render for
 * each model role. Older versions stay replay-only so recorded histories
 * retain their original bounded decisions.
 */
export const ORCHESTRATION_POLICY_V1_2: OrchestrationPolicyV1 = {
  version: "1.2.0",
  maxCorrectionAttempts: 5,
  maxExecutorRenderAttempts: 3,
  maxReviewRenderAttempts: 3,
};

/**
 * Operator recovery policy: two additional correction cycles and two
 * additional render attempts for each model role versus 1.2.0.
 */
export const ORCHESTRATION_POLICY_V1_3: OrchestrationPolicyV1 = {
  version: "1.3.0",
  maxCorrectionAttempts: 7,
  maxExecutorRenderAttempts: 5,
  maxReviewRenderAttempts: 5,
};

/** Operator recovery policy: two additional attempts versus 1.3.0. */
export const ORCHESTRATION_POLICY_V1_4: OrchestrationPolicyV1 = {
  version: "1.4.0",
  maxCorrectionAttempts: 9,
  maxExecutorRenderAttempts: 7,
  maxReviewRenderAttempts: 7,
};

/**
 * Bounded review policy. Reviews block only for hard reasons, and the review
 * after the last admitted correction is a final round in which only hard
 * reasons may block. A larger budget never made heuristic findings converge.
 */
export const ORCHESTRATION_POLICY_V2: OrchestrationPolicyV1 = {
  version: "2.0.0",
  maxCorrectionAttempts: 3,
  maxExecutorRenderAttempts: 3,
  maxReviewRenderAttempts: 3,
};

/** Current start-authority and native-Workflow-history orchestration policy. */
export const SUPPORTED_ORCHESTRATION_POLICY_VERSION: OrchestrationPolicyVersion =
  "2.0.0";

/** Replay/legacy campaigns that froze 1.0.0 before the extra pass. */
export const LEGACY_ORCHESTRATION_POLICY_VERSION: OrchestrationPolicyVersion =
  "1.0.0";

/**
 * Versions that may appear on already-recorded Workflow input, checkpoints,
 * and Event History. Not new-start authority.
 */
export const REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS: readonly OrchestrationPolicyVersion[] =
  ["1.0.0", "1.1.0", "1.2.0", "1.3.0", "1.4.0", "2.0.0"];

/** @deprecated Use {@link REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS}. */
export const ACCEPTED_ORCHESTRATION_POLICY_VERSIONS: readonly OrchestrationPolicyVersion[] =
  REPLAY_COMPATIBLE_ORCHESTRATION_POLICY_VERSIONS;

/** New operator-controlled execution must select exactly this version. */
export function isCurrentOrchestrationPolicyVersion(
  value: unknown,
): value is OrchestrationPolicyVersion {
  return value === SUPPORTED_ORCHESTRATION_POLICY_VERSION;
}

/**
 * Historical/replay decode only. Must not be used as new-start authority.
 */
export function isReplayCompatibleOrchestrationPolicyVersion(
  value: unknown,
): value is OrchestrationPolicyVersion {
  return (
    value === "1.0.0" ||
    value === "1.1.0" ||
    value === "1.2.0" ||
    value === "1.3.0" ||
    value === "1.4.0" ||
    value === "2.0.0"
  );
}

/**
 * @deprecated Replay/historical decode alias of
 * {@link isReplayCompatibleOrchestrationPolicyVersion}. Not start authority.
 */
export function isAcceptedOrchestrationPolicyVersion(
  value: unknown,
): value is OrchestrationPolicyVersion {
  return isReplayCompatibleOrchestrationPolicyVersion(value);
}

export function resolveOrchestrationPolicy(
  version: OrchestrationPolicyVersion,
): OrchestrationPolicyV1 {
  if (version === "2.0.0") return ORCHESTRATION_POLICY_V2;
  if (version === "1.4.0") return ORCHESTRATION_POLICY_V1_4;
  if (version === "1.3.0") return ORCHESTRATION_POLICY_V1_3;
  if (version === "1.2.0") return ORCHESTRATION_POLICY_V1_2;
  return version === "1.1.0" ? ORCHESTRATION_POLICY_V1_1 : ORCHESTRATION_POLICY_V1;
}

/** Complete executor→reviewer passes = 1 initial + maxCorrectionAttempts. */
export function maxCompleteExecutorReviewerPasses(
  policy: OrchestrationPolicyV1,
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
