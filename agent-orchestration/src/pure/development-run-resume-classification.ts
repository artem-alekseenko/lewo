/**
 * Retry-safe vs terminal classification for DevelopmentRun recovery (TA019).
 *
 * Documented exact matrix — security / invariant failures stay fail-closed.
 */

import type {
  DevelopmentRunResumeClassification,
} from "../contracts/development-completion-baseline.js";
import type { DevelopmentRunSupervisorFailureKind } from "../contracts/development-run.js";
import type { WorkflowFailureCode } from "../contracts/enums.js";
import type { BlockedResult, FailedResult } from "../contracts/results.js";

/** RunTask blocked outcomes are always retry-safe under operator resume. */
export function classifyBlockedForResume(
  _result: BlockedResult,
): DevelopmentRunResumeClassification {
  return "retry_safe";
}

/**
 * RunTask failed outcomes.
 *
 * Retry-safe (operator may resume same logical task):
 * - implementation_report_invalid
 * - review_result_invalid
 * - execution_draft_invalid
 * - review_revision_mismatch
 * - agent_policy_unavailable
 * - agent_policy_version_mismatch
 * - task_environment_unavailable
 * - executor_attempt_interrupted
 * - reviewer_attempt_interrupted
 *
 * Terminal (never auto-resumable):
 * - orchestration_invariant_failed
 * - correlation_id_reused
 * - artifact_digest_mismatch (integrity / security)
 */
export function classifyFailedForResume(
  result: FailedResult,
): DevelopmentRunResumeClassification {
  const terminal: ReadonlySet<WorkflowFailureCode> = new Set([
    "orchestration_invariant_failed",
    "correlation_id_reused",
    "artifact_digest_mismatch",
  ]);
  if (terminal.has(result.workflowFailureCode)) {
    return "terminal";
  }
  return "retry_safe";
}

/**
 * Supervisor failure kinds are never operator-resumable in-place.
 * A new campaign / adopt would be required after addressing the invariant.
 */
export function classifySupervisorFailureForResume(
  _kind: DevelopmentRunSupervisorFailureKind,
): DevelopmentRunResumeClassification {
  return "terminal";
}

export const TA019_RETRY_SAFE_DOCUMENTATION = {
  retrySafe: {
    runTaskBlocked: ["correction_limit", "external"] as const,
    runTaskFailed: [
      "implementation_report_invalid",
      "review_result_invalid",
      "execution_draft_invalid",
      "review_revision_mismatch",
      "agent_policy_unavailable",
      "agent_policy_version_mismatch",
      "task_environment_unavailable",
      "executor_attempt_interrupted",
      "reviewer_attempt_interrupted",
    ] as const,
  },
  terminal: {
    runTaskFailed: [
      "orchestration_invariant_failed",
      "correlation_id_reused",
      "artifact_digest_mismatch",
    ] as const,
    supervisor: [
      "no_eligible_task",
      "definition_proof_failed",
      "child_start_failed",
      "child_result_invalid",
      "child_identity_mismatch",
      "campaign_invariant_failed",
      "commit_child_start_failed",
      "commit_result_invalid",
      "commit_identity_mismatch",
      "continuation_rejected",
      "checkpoint_invalid",
      "none_eligible_partial",
      "campaign_payload_capacity_exceeded",
    ] as const,
    other: [
      "definition proof mismatch",
      "plan corruption",
      "ambiguous/conflicting commit authority",
      "open/conflicting prior RunTask child",
      "cancel during RunTask (non-settlement)",
    ] as const,
  },
} as const;
