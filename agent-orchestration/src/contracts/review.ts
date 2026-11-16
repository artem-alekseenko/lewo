import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type {
  AuthorizationDigest,
  EvidenceSetDigest,
  SnapshotContentDigest,
} from "./digests.js";
import type {
  AgentReportTaskId,
  ExecutionScopeKey,
  TreeRevision,
  WorkspaceRef,
} from "./identifiers.js";
import type { ValidatedImplementationReport } from "./validation.js";
import type { ReviewerEvidenceSet } from "./validation.js";
import type { ModelInvocationResourceUsageV1 } from "./resource-usage.js";

export interface SnapshotObjectRef {
  objectId: string;
  treeRevision: TreeRevision;
  contentDigest: SnapshotContentDigest;
}

/**
 * Historical authorization payload (TA011 Event Histories).
 * MUST NOT authorize TA012 commit — lacks accepted base provenance.
 */
export interface ReviewSnapshotAuthorizationPayloadV1 {
  schemaVersion: "review-snapshot-authorization/1";
  snapshotId: string;
  objectRef: SnapshotObjectRef;
  sourceWorkspaceRef: WorkspaceRef;
  sourceImplementationReport: ArtifactBinding;
  createdForExecutionScopeKey: ExecutionScopeKey;
  createdForTaskKey: string;
  createdForRequestCorrelationId: string;
  createdForLogicalReviewAttempt: number;
}

/**
 * Current authorization payload. Binds trusted repositoryKey + baseRevision
 * from WorkspaceRegistryRecord / RepositoryRegistry into the digest-anchored
 * accepted snapshot provenance used by CommitService.
 */
export interface ReviewSnapshotAuthorizationPayloadV2 {
  schemaVersion: "review-snapshot-authorization/2";
  snapshotId: string;
  objectRef: SnapshotObjectRef;
  sourceWorkspaceRef: WorkspaceRef;
  sourceRepositoryKey: string;
  sourceBaseRevision: string;
  sourceImplementationReport: ArtifactBinding;
  createdForExecutionScopeKey: ExecutionScopeKey;
  createdForTaskKey: string;
  createdForRequestCorrelationId: string;
  createdForLogicalReviewAttempt: number;
}

export type ReviewSnapshotAuthorizationPayload =
  | ReviewSnapshotAuthorizationPayloadV1
  | ReviewSnapshotAuthorizationPayloadV2;

export interface ReviewSnapshotRef {
  authorization: ReviewSnapshotAuthorizationPayload;
  authorizationDigest: AuthorizationDigest;
}

export interface PrepareReviewSnapshotInput {
  workspaceRef: WorkspaceRef;
  treeRevision: TreeRevision;
  implementationReport: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
}

export interface RunReviewerInput {
  implementation: ValidatedImplementationReport;
  reviewSnapshotRef: ReviewSnapshotRef;
  evidenceSet: ReviewerEvidenceSet;
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
  /** Present only when no further correction can be admitted after this review. */
  finalReviewRound?: true;
  /** Review result of the previous round of the same task; absent on the first review. */
  priorReviewResult?: ArtifactBinding;
}

export interface ReviewCandidateEnvelope {
  review: ArtifactBinding;
  reviewSnapshotRef: ReviewSnapshotRef;
  sourceImplementationReport: ArtifactBinding;
  reviewedEvidenceSetDigest: EvidenceSetDigest;
  sourceExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  observedSnapshotTreeRevision: TreeRevision;
  snapshotContentDigest: SnapshotContentDigest;
  snapshotAuthorizationDigest: AuthorizationDigest;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
  resourceUsage?: ModelInvocationResourceUsageV1;
}

export interface ValidateReviewResultInput {
  candidate: ReviewCandidateEnvelope;
  expectedImplementationReport: ArtifactBinding;
  expectedEvidenceSetDigest: EvidenceSetDigest;
  expectedReviewSnapshotRef: ReviewSnapshotRef;
  expectedExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  expectedPolicyVersion: string;
  /** Orchestration identity — compared to candidate.sourceTaskKey. */
  expectedTaskKey: string;
  /**
   * `.agent` review-result `task_id` — compared to raw review.task_id.
   * Distinct from {@link expectedTaskKey}. Never use orchestration taskKey here.
   */
  expectedReportTaskId: AgentReportTaskId;
  expectedRequestCorrelationId: string;
  expectedLogicalReviewAttempt: number;
  expectedRenderAttempt: number;
  /**
   * Trusted terminal external block codes for a blocked review.
   * Copied into ValidatedBlockedReview only after provenance succeeds.
   * Never derived from raw `.agent external_blockers[].category`.
   */
  expectedExternalBlockCodes?: NonEmptyExternalBlockCodes;
}

export interface ValidatedReviewProvenance {
  review: ArtifactBinding;
  executionScopeKey: ExecutionScopeKey;
  reviewedEvidenceSetDigest: EvidenceSetDigest;
  reviewedImplementationReport: ArtifactBinding;
  reviewedTreeRevision: TreeRevision;
  reviewedSnapshotId: string;
  reviewedSnapshotContentDigest: SnapshotContentDigest;
  reviewedSnapshotAuthorizationDigest: AuthorizationDigest;
  taskKey: string;
  requestCorrelationId: string;
  logicalReviewAttempt: number;
  renderAttempt: number;
  policyVersion: string;
  schemaVersion: string;
  blockingFindingCount: number;
}

export interface ValidatedAcceptedReview extends ValidatedReviewProvenance {
  verdict: "accepted";
  externalBlockCodes?: never;
}

export interface ValidatedChangesRequiredReview
  extends ValidatedReviewProvenance {
  verdict: "changes_required";
  externalBlockCodes?: never;
}

export interface ValidatedBlockedReview extends ValidatedReviewProvenance {
  verdict: "blocked";
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

export type ValidatedReviewResult =
  | ValidatedAcceptedReview
  | ValidatedChangesRequiredReview
  | ValidatedBlockedReview;

export type CorrectionTrigger =
  | {
      kind: "validation_failed";
      validationResult: ArtifactBinding;
      priorDraft: ArtifactBinding;
    }
  | {
      kind: "changes_required";
      implementationReport: ArtifactBinding;
      reviewResult: ArtifactBinding;
    };
