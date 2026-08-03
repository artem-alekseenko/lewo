import type { ActivityInputDigest } from "./digests.js";
import type { ExecutionScopeKey } from "./identifiers.js";

/**
 * Local cache record for side-effect Activities.
 * Persistence/store itself is TA007; this is the contract + guard only.
 */
export interface LocalIdempotencyRecord<Output> {
  keyVersion: "1";
  activityName: string;
  executionScopeKey: ExecutionScopeKey;
  canonicalInputDigest: ActivityInputDigest;
  output: Output;
}
