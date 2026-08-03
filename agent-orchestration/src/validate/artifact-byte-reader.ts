import type { ArtifactRef } from "../contracts/identifiers.js";

/**
 * Trusted byte-reading abstraction for ArtifactBinding verification.
 *
 * Production TA007 ArtifactStore will implement this. TA006 CLI adapters may
 * map opaque refs to local files, but that mapping is not the store contract.
 * ArtifactRef remains opaque — never treat it as a filesystem path.
 */
export interface ArtifactByteReader {
  read(ref: ArtifactRef): Promise<Uint8Array>;
}
