/**
 * Operator-facing campaign resource-budget defaults (TA030).
 *
 * This is control-plane configuration for NEW campaign construction.
 * It is NOT live Workflow authority. DevelopmentRunWorkflow must never
 * import this module or read the constant at runtime.
 *
 * Changing this value is not hot reload. The new default is observed only
 * after this TypeScript is built/deployed into the current Node/client.
 * Because it is executable control-plane source, TA026 identity/freshness
 * must be re-proven before starting a new campaign under the changed tree.
 * Already-running campaigns ignore a source edit until explicit
 * `development:budget sync-defaults` (or `set-policy`) through Temporal
 * Update against that updated client.
 */

/** 8000 basis points = 80.00%. 10000 basis points = 100.00%. */
export const DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS = 8000;
