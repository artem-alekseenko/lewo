/**
 * Whitelisted non-retryable ApplicationFailure types for trusted boundary codes.
 * Workflow-safe (no Node / Activity SDK imports).
 */
export const NON_RETRYABLE_BOUNDARY_FAILURE_TYPES = [
  "artifact_digest_mismatch",
  "review_revision_mismatch",
  "orchestration_invariant_failed",
  "implementation_report_invalid",
  "review_result_invalid",
  "execution_draft_invalid",
  "agent_policy_unavailable",
  "agent_policy_version_mismatch",
  "correlation_id_reused",
] as const;

export type NonRetryableBoundaryFailureType =
  (typeof NON_RETRYABLE_BOUNDARY_FAILURE_TYPES)[number];
