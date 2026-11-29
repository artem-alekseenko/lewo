import { sha256 } from "@noble/hashes/sha2.js";
import type { ArtifactRef } from "../contracts/identifiers.js";
import { decodeArtifactRef } from "../decode/artifacts.js";

function toHex(bytes: Uint8Array): string {
  let out = "";
  for (const b of bytes) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

function sha256Hex(parts: readonly string[]): string {
  const encoder = new TextEncoder();
  const encoded = parts.map((p) => encoder.encode(p));
  let total = encoded.reduce((n, p) => n + p.length + 1, 0) - 1;
  if (parts.length === 0) {
    total = 0;
  }
  const payload = new Uint8Array(Math.max(total, 0));
  let offset = 0;
  for (let i = 0; i < encoded.length; i += 1) {
    const part = encoded[i]!;
    payload.set(part, offset);
    offset += part.length;
    if (i + 1 < encoded.length) {
      payload[offset] = 0;
      offset += 1;
    }
  }
  return toHex(sha256(payload));
}

/** Opaque ArtifactRef derived from versioned logical producer identity. */
export function deriveArtifactRef(logicalIdentity: string): ArtifactRef {
  const hex = sha256Hex(["artifact-ref/1", logicalIdentity]);
  return decodeArtifactRef(`ar1.${hex}`);
}

/** Opaque WorkspaceRef.id for a scoped workspace slot. */
export function deriveWorkspaceRefId(input: {
  executionScopeKey: string;
  workspaceSlot: string;
}): string {
  const hex = sha256Hex([
    "workspace-ref/1",
    input.executionScopeKey,
    input.workspaceSlot,
  ]);
  return `ws1.${hex}`;
}

/** Content-addressed SnapshotObject objectId (not a filesystem path). */
export function deriveSnapshotObjectId(contentDigestHex64: string): string {
  return `so1.${contentDigestHex64}`;
}

/** Deterministic run-local snapshot authorization id. */
export function deriveSnapshotId(idempotencyKey: string): string {
  const hex = sha256Hex(["snapshot-id/1", idempotencyKey]);
  return `rs1.${hex}`;
}

/** Safe filename stem from an arbitrary key (never use raw key as path). */
export function hashToSafeFileStem(value: string): string {
  return sha256Hex(["safe-file-stem/1", value]);
}

export function sha256HexUtf8(value: string): string {
  return sha256Hex([value]);
}
