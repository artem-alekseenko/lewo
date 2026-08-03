import type {
  NonEmptyExternalBlockCodes,
  WorkflowFailureCode,
} from "./enums.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { ExecutionScopeKey, TreeRevision } from "./identifiers.js";
import type {
  ValidatedBlockedImplementationReport,
  ValidatedCompletedImplementationReport,
} from "./validation.js";
import type {
  ValidatedAcceptedReview,
  ValidatedBlockedReview,
} from "./review.js";

export interface ReadyForCommitResult {
  outcome: "ready_for_commit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  implementation: ValidatedCompletedImplementationReport;
  review: ValidatedAcceptedReview;
  acceptedRevision: TreeRevision;
}

export interface CorrectionLimitBlockedResult {
  outcome: "blocked";
  kind: "correction_limit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowBlockCode: "correction_limit_exceeded";
}

export interface ExternalBlockedResult {
  outcome: "blocked";
  kind: "external";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  implementation: ValidatedBlockedImplementationReport;
  review: ValidatedBlockedReview;
  externalBlockCodes: NonEmptyExternalBlockCodes;
}

export interface CancelledResult {
  outcome: "cancelled";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
}

/**
 * Terminal failure. failureEvidence is optional ArtifactBinding only.
 * Bare failureEvidenceRef is forbidden.
 */
export interface FailedResult {
  outcome: "failed";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowFailureCode: WorkflowFailureCode;
  failureEvidence?: ArtifactBinding;
}

export type RunTaskResult =
  | ReadyForCommitResult
  | CorrectionLimitBlockedResult
  | ExternalBlockedResult
  | CancelledResult
  | FailedResult;

export type BlockedResult =
  | CorrectionLimitBlockedResult
  | ExternalBlockedResult;
