import {
  defineQuery,
  defineSignal,
} from "@temporalio/workflow";
import type {
  ArtifactRefsQueryResult,
  AttemptSummaryQueryResult,
  RunStatusQueryResult,
} from "../contracts/queries.js";
import type { DevelopmentRunStatus } from "../contracts/development-run.js";
import type { OrchestrationStage } from "../contracts/identifiers.js";

export const getRunStatus =
  defineQuery<RunStatusQueryResult>("getRunStatus");
export const getCurrentStage =
  defineQuery<OrchestrationStage>("getCurrentStage");
export const getArtifactRefs =
  defineQuery<ArtifactRefsQueryResult>("getArtifactRefs");
export const getAttemptSummary =
  defineQuery<AttemptSummaryQueryResult>("getAttemptSummary");

/** Sole open-run Signal/Update defined by architecture for TA004. */
export const requestCancellation = defineSignal("requestCancellation");

/** Compact DevelopmentRunWorkflow open-run status (TA016). */
export const getDevelopmentRunStatus =
  defineQuery<DevelopmentRunStatus>("getDevelopmentRunStatus");
