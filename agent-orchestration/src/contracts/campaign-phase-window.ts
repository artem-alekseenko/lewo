/** Bounded automatic phase window for DevelopmentRunWorkflow. */
export const CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION = "campaign-phase-window/1" as const;
export const MAX_CAMPAIGNS_PHASES_PER_RUN = 100;
export interface CampaignPhaseWindowStateV1 {
  readonly schemaVersion: typeof CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION;
  readonly maxPhasesPerRun: number;
  readonly completedPhasesInRun: number;
}
