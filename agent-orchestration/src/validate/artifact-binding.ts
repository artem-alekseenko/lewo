import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ArtifactByteReader } from "./artifact-byte-reader.js";
import { rejectValidation } from "./errors.js";
import { sha256ArtifactDigest } from "./hash.js";

export function artifactBindingsEqual(
  left: ArtifactBinding,
  right: ArtifactBinding,
): boolean {
  return left.ref === right.ref && left.digest === right.digest;
}

/**
 * Production ArtifactBinding byte verification.
 *
 * Semantics:
 *   reader successfully returned bytes
 *   → hash exact bytes
 *   → compare digest
 *   → mismatch = artifact_digest_mismatch
 *
 * A failure to obtain bytes is an artifact-reader/infrastructure failure and
 * MUST propagate as-is. This module does not know about CLI adapter errors and
 * MUST NOT rewrite arbitrary reader failures into digest mismatches.
 */
export async function verifyArtifactBinding(
  binding: ArtifactBinding,
  reader: ArtifactByteReader,
  label: string,
): Promise<Uint8Array> {
  const bytes = await reader.read(binding.ref);
  const actual = sha256ArtifactDigest(bytes);
  if (actual !== binding.digest) {
    rejectValidation(
      "artifact_digest_mismatch",
      `${label}: artifact digest mismatch`,
    );
  }
  return bytes;
}
