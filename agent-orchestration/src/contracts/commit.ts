import type { ArtifactBinding } from "./artifacts.js";
import type { CheckoutSynchronizationOutcome } from "./checkout-sync.js";
import type { AuthorizationDigest } from "./digests.js";
import type { ExecutionScopeKey, TreeRevision } from "./identifiers.js";
import type { ReadyForCommitResult } from "./results.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";

export type {
  CheckoutCoherenceProofResult,
  CheckoutSynchronizationFailureCode,
  CheckoutSynchronizationOutcome,
  ProveCheckedOutTargetCoherentInput,
} from "./checkout-sync.js";

/**
 * Closed commit failure classification (TA012).
 * Distinct from RunTaskResult / WorkflowFailureCode — do not overload those.
 */
export type CommitFailureCode =
  | "commit_source_not_ready"
  | "commit_authorization_invalid"
  | "commit_ref_conflict"
  | "commit_tree_unavailable"
  | "commit_failed_technical"
  | "orchestration_invariant_failed"
  | "artifact_digest_mismatch"
  | "review_revision_mismatch";

export const COMMIT_FAILURE_CODES: readonly CommitFailureCode[] = [
  "commit_source_not_ready",
  "commit_authorization_invalid",
  "commit_ref_conflict",
  "commit_tree_unavailable",
  "commit_failed_technical",
  "orchestration_invariant_failed",
  "artifact_digest_mismatch",
  "review_revision_mismatch",
] as const;

/**
 * Trusted Client → CommitTaskWorkflow input.
 * Caller MUST NOT supply repository/ref/message/author/acceptedRevision overrides.
 */
export interface CommitTaskInput {
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  readyForCommit: ReadyForCommitResult;
  /** Supplied by the DevelopmentRun parent for a frozen plan task. */
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
}

/**
 * Workflow → commitAcceptedRevision Activity input.
 * Adds deterministic commit timestamp derived from Workflow start time.
 */
export interface CommitAcceptedRevisionInput extends CommitTaskInput {
  /** Unix seconds; timezone fixed +0000 by trusted commit plumbing. */
  commitTimestampUnixSeconds: number;
  /** The CommitTask Workflow always sets it. Without it the message has no header. */
  commitMessageFormat?: "conventional/1";
}

/**
 * Trusted semantic commit authority frozen into the Activity idempotency digest.
 *
 * Originates ONLY from Commit Worker configuration / trusted message builder —
 * never from CLI, Workflow caller, LLM, implementation report, or review text.
 * `repositoryRoot` is intentionally omitted (filesystem path, not semantic identity).
 */
export interface CommitExecutionAuthorityV1 {
  schemaVersion: "commit-execution-authority/1";
  repositoryKey: string;
  targetRef: string;
  authorName: string;
  authorEmail: string;
  committerName: string;
  committerEmail: string;
  trustedCommitMessage: string;
}

export type CommitDisposition = "created" | "recovered";

export interface CommittedResult {
  outcome: "committed";
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  acceptedRevision: TreeRevision;
  baseRevision: string;
  commitRevision: string;
  targetRef: string;
  implementationReport: ArtifactBinding;
  review: ArtifactBinding;
  reviewedSnapshotId: string;
  reviewedSnapshotAuthorizationDigest: AuthorizationDigest;
  disposition: CommitDisposition;
  /**
   * TA025: post-commit checked-out target synchronization.
   * Present on every CommitTask result. A result without it is decoded, but
   * the campaign pauses because synchronization is not proven.
   */
  checkoutSynchronization: CheckoutSynchronizationOutcome;
}

export interface CommitFailedResult {
  outcome: "failed";
  commitFailureCode: CommitFailureCode;
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  executionScopeKey?: ExecutionScopeKey;
  taskKey?: string;
  requestCorrelationId?: string;
}

export type CommitTaskResult = CommittedResult | CommitFailedResult;
