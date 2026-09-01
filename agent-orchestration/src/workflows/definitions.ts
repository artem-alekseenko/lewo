import {
  defineQuery,
  defineSignal,
  defineUpdate,
} from "@temporalio/workflow";
import type {
  ArtifactRefsQueryResult,
  AttemptSummaryQueryResult,
  RunStatusQueryResult,
} from "../contracts/queries.js";
import type { DevelopmentRunStatus } from "../contracts/development-run.js";
import type { OrchestrationStage } from "../contracts/identifiers.js";
import type {
  SetDevelopmentRunBudgetCapResult,
} from "../contracts/campaign-resource-budget.js";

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

/**
 * TA019 operator pause request — latched; honoured only at safe boundaries
 * (never abandons an in-flight CommitTask settlement).
 */
export const requestDevelopmentRunPause = defineSignal(
  "requestDevelopmentRunPause",
);

/** TA019 operator resume request — accepted only while paused + resumeAllowed. */
export const requestDevelopmentRunResume = defineSignal(
  "requestDevelopmentRunResume",
);

/** TA030 absolute budget policy update (caps monotonic; threshold bidirectional). Never starts a task. */
export const setDevelopmentRunBudgetCap = defineUpdate<
  SetDevelopmentRunBudgetCapResult,
  [unknown]
>("setDevelopmentRunBudgetCap");
