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
  "executor_attempt_interrupted",
  "reviewer_attempt_interrupted",
  "correlation_id_reused",
  "commit_source_not_ready",
  "commit_authorization_invalid",
  "commit_ref_conflict",
  "commit_tree_unavailable",
  "commit_failed_technical",
  "publication_source_not_completed",
  "publication_revision_mismatch",
  "publication_local_ref_conflict",
  "publication_remote_ref_conflict",
  "publication_remote_state_ambiguous",
  "publication_authentication_failed",
  "publication_remote_unavailable",
  "publication_pr_conflict",
  "publication_pr_state_ambiguous",
  "publication_failed_technical",
] as const;

export type NonRetryableBoundaryFailureType =
  (typeof NON_RETRYABLE_BOUNDARY_FAILURE_TYPES)[number];
