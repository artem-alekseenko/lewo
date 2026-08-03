import { sha256 } from "@noble/hashes/sha256";
import type { ArtifactDigest, EvidenceSetDigest } from "../contracts/digests.js";
import {
  brandArtifactDigest,
  decodeEvidenceSetDigest,
} from "../decode/digests.js";

function toHex(bytes: Uint8Array): string {
  let out = "";
  for (const b of bytes) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

/** SHA-256 over exact bytes → nominal `sha256:<64 lowercase hex>`. */
export function sha256HexDigest(bytes: Uint8Array): `sha256:${string}` {
  return `sha256:${toHex(sha256(bytes))}`;
}

export function sha256ArtifactDigest(bytes: Uint8Array): ArtifactDigest {
  return brandArtifactDigest(sha256HexDigest(bytes));
}

export function brandEvidenceSetDigest(
  valid: `sha256:${string}`,
): EvidenceSetDigest {
  return decodeEvidenceSetDigest(valid);
}

export function sha256EvidenceSetDigest(bytes: Uint8Array): EvidenceSetDigest {
  return brandEvidenceSetDigest(sha256HexDigest(bytes));
}
