import type { NonEmptyExternalBlockCodes } from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type {
  AuthorizationDigest,
  EvidenceSetDigest,
  SnapshotContentDigest,
} from "./digests.js";
import type {
  ExecutionScopeKey,
  TreeRevision,
  WorkspaceRef,
} from "./identifiers.js";
import type { ValidatedImplementationReport } from "./validation.js";
import type { ReviewerEvidenceSet } from "./validation.js";

export interface SnapshotObjectRef {
  objectId: string;
  treeRevision: TreeRevision;
  contentDigest: SnapshotContentDigest;
}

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

export interface ReviewSnapshotRef {
  authorization: ReviewSnapshotAuthorizationPayloadV1;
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
}

export interface ValidateReviewResultInput {
  candidate: ReviewCandidateEnvelope;
  expectedImplementationReport: ArtifactBinding;
  expectedEvidenceSetDigest: EvidenceSetDigest;
  expectedReviewSnapshotRef: ReviewSnapshotRef;
  expectedExecutionScopeKey: ExecutionScopeKey;
  expectedTreeRevision: TreeRevision;
  expectedPolicyVersion: string;
  expectedTaskKey: string;
  expectedRequestCorrelationId: string;
  expectedLogicalReviewAttempt: number;
  expectedRenderAttempt: number;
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
