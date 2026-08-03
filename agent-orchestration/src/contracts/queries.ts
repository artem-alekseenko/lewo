import type { ArtifactRef, OrchestrationStage } from "./identifiers.js";
import type { RunTaskResult } from "./results.js";

export interface RunStatusQueryResult {
  open: boolean;
  stage: OrchestrationStage;
  outcome: RunTaskResult["outcome"] | null;
}

export interface AttemptSummaryQueryResult {
  logicalImplementationAttempt: number;
  logicalReviewAttempt: number;
  renderAttempt: number;
  correctionAttempts: number;
}

/** Observational ArtifactRef list — never authoritative for transitions. */
export type ArtifactRefsQueryResult = readonly ArtifactRef[];
