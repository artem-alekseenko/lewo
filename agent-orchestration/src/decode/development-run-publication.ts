import type { DevelopmentRunCampaignCompletedResult } from "../contracts/development-run.js";
import { decodeDevelopmentRunResult } from "./development-run.js";
import { failDecode } from "./errors.js";

/**
 * Exact-key decoder that accepts ONLY completed DevelopmentRun campaign results.
 * All other outcomes (ready / blocked / failed / cancelled / unknown) fail closed.
 */
export function decodeDevelopmentRunCampaignCompletedResultOnly(
  value: unknown,
  label = "DevelopmentRunCampaignCompletedResult",
): DevelopmentRunCampaignCompletedResult {
  const decoded = decodeDevelopmentRunResult(value, label);
  if (decoded.outcome !== "completed") {
    failDecode(
      `${label}: outcome must be completed (got ${decoded.outcome})`,
    );
  }
  return decoded;
}
