import { CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION, MAX_CAMPAIGNS_PHASES_PER_RUN, type CampaignPhaseWindowStateV1 } from "../contracts/campaign-phase-window.js";
export class CampaignPhaseWindowError extends Error { readonly kind = "campaign_phase_window_invalid" as const; }
function fail(message: string): never { throw new CampaignPhaseWindowError(message); }
function positive(value: unknown, label: string): number {
  if (!Number.isSafeInteger(value) || (value as number) < 1 || (value as number) > MAX_CAMPAIGNS_PHASES_PER_RUN) fail(`${label} must be an integer in 1..${MAX_CAMPAIGNS_PHASES_PER_RUN}`);
  return value as number;
}
export function createCampaignPhaseWindow(maxPhasesPerRun: unknown): CampaignPhaseWindowStateV1 {
  return { schemaVersion: CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION, maxPhasesPerRun: positive(maxPhasesPerRun, "maxPhasesPerRun"), completedPhasesInRun: 0 };
}
export function assertCampaignPhaseWindowState(value: unknown, label = "phaseWindow"): asserts value is CampaignPhaseWindowStateV1 {
  if (value === null || typeof value !== "object") fail(`${label} must be an object`);
  const record = value as Record<string, unknown>;
  const keys = Object.keys(record).sort();
  const expected = ["completedPhasesInRun", "maxPhasesPerRun", "schemaVersion"];
  if (keys.length !== expected.length || keys.some((key, i) => key !== expected[i])) fail(`${label} has unexpected keys`);
  if (record.schemaVersion !== CAMPAIGN_PHASE_WINDOW_SCHEMA_VERSION) fail(`${label}.schemaVersion is unsupported`);
  const max = positive(record.maxPhasesPerRun, `${label}.maxPhasesPerRun`);
  if (!Number.isSafeInteger(record.completedPhasesInRun) || (record.completedPhasesInRun as number) < 0 || (record.completedPhasesInRun as number) > max) fail(`${label}.completedPhasesInRun must be an integer in 0..maxPhasesPerRun`);
}
export function incrementCampaignPhaseWindow(window: CampaignPhaseWindowStateV1): CampaignPhaseWindowStateV1 { assertCampaignPhaseWindowState(window); if (window.completedPhasesInRun >= window.maxPhasesPerRun) fail("phaseWindow cannot advance after its limit"); return { ...window, completedPhasesInRun: window.completedPhasesInRun + 1 }; }
export function resetCampaignPhaseWindow(window: CampaignPhaseWindowStateV1): CampaignPhaseWindowStateV1 { assertCampaignPhaseWindowState(window); return { ...window, completedPhasesInRun: 0 }; }
