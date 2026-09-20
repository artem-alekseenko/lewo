import type {
  NonEmptyExternalBlockCodes,
  WorkflowFailureCode,
} from "./enums.js";
import type { RunTaskResourceUsageV1 } from "./resource-usage.js";
import type { ArtifactBinding } from "./artifacts.js";
import type { ExecutionScopeKey, TaskContinuationScope, TreeRevision } from "./identifiers.js";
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
  /** TA030-native terminals only; absent on pre-TA030 histories. */
  resourceUsage?: RunTaskResourceUsageV1;
}

export interface CorrectionLimitBlockedResult {
  outcome: "blocked";
  kind: "correction_limit";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  workflowBlockCode: "correction_limit_exceeded";
  resourceUsage?: RunTaskResourceUsageV1;
  continuationScope?: TaskContinuationScope;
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
  resourceUsage?: RunTaskResourceUsageV1;
  continuationScope?: TaskContinuationScope;
}

export interface CancelledResult {
  outcome: "cancelled";
  executionScopeKey: ExecutionScopeKey;
  taskKey: string;
  requestCorrelationId: string;
  attempts: number;
  resourceUsage?: RunTaskResourceUsageV1;
  continuationScope?: TaskContinuationScope;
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
  resourceUsage?: RunTaskResourceUsageV1;
  continuationScope?: TaskContinuationScope;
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
