/**
 * Defaults for hand-written campaign payloads. Tests that check rejection
 * start from a complete payload, so that only the named defect is rejected.
 */

/** The checkpoint fields that a campaign without optional limits carries as null. */
export const NO_CHECKPOINT_OPTIONS = {
  completionBaseline: null,
  requiredRuntimeIdentity: null,
  resourceBudget: null,
  taskBatch: null,
  phaseWindow: null,
} as const;

/** The status fields of a running campaign without a baseline or limits. */
export function runningCampaignStatus(completedCount: number) {
  return {
    sourcePlanLocator: "specs/demo/tasks.md",
    completedCount,
    campaignStatus: "running",
    baselineCompletedCount: 0,
    autonomousCompletedCount: completedCount,
    pauseReason: null,
    resumeAllowed: false,
    phaseBoundary: null,
    resourceBudget: null,
    taskBatch: null,
  } as const;
}
