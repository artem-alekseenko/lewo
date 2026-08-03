import type { ArtifactDigest } from "./digests.js";
import type { ArtifactRef } from "./identifiers.js";

/**
 * Authoritative provenance binding.
 * ArtifactRef alone is never a digest carrier.
 */
export interface ArtifactBinding {
  ref: ArtifactRef;
  digest: ArtifactDigest;
}
