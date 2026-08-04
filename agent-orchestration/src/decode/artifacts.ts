import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ArtifactRef, ExecutionScopeKey, WorkspaceRef } from "../contracts/identifiers.js";
import { decodeArtifactDigest } from "./digests.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

const ARTIFACT_REF_PATTERN = /^[A-Za-z0-9._-]{1,128}$/;
const WORKSPACE_REF_PATTERN = /^[A-Za-z0-9._-]{1,128}$/;
const EXECUTION_SCOPE_KEY_PATTERN = /^[A-Z2-7]{52}$/;

export function decodeArtifactRef(
  value: unknown,
  label = "ArtifactRef",
): ArtifactRef {
  if (typeof value !== "string" || value.length === 0) {
    failDecode(`${label}: must be a non-empty opaque string`);
  }
  if (!ARTIFACT_REF_PATTERN.test(value)) {
    failDecode(
      `${label}: must match opaque token grammar (no filesystem path separators)`,
    );
  }
  return value as ArtifactRef;
}

export function decodeArtifactBinding(
  value: unknown,
  label = "ArtifactBinding",
): ArtifactBinding {
  assertObject(value, label);
  if (!("ref" in value) || !("digest" in value)) {
    failDecode(`${label}: requires ref and digest`);
  }
  // Reject parallel authority models / bare-ref-as-binding mistakes.
  if ("reportRef" in value || "reportDigest" in value) {
    failDecode(`${label}: parallel reportRef/reportDigest is forbidden`);
  }
  if ("reviewRef" in value || "reviewDigest" in value) {
    failDecode(`${label}: parallel reviewRef/reviewDigest is forbidden`);
  }
  if ("failureEvidenceRef" in value) {
    failDecode(`${label}: bare failureEvidenceRef is forbidden`);
  }

  return {
    ref: decodeArtifactRef(value.ref, `${label}.ref`),
    digest: decodeArtifactDigest(value.digest, `${label}.digest`),
  };
}

/**
 * Closed ArtifactBinding field set for AuthorizationDigest / TA007 cache paths.
 * Unknown fields must not be silently omitted before hashing.
 */
export function decodeExactArtifactBinding(
  value: unknown,
  label = "ArtifactBinding",
): ArtifactBinding {
  assertObject(value, label);
  assertExactKeys(value, ["ref", "digest"], label);
  return decodeArtifactBinding(value, label);
}

export function decodeWorkspaceRef(
  value: unknown,
  label = "WorkspaceRef",
): WorkspaceRef {
  assertObject(value, label);
  if (typeof value.id !== "string" || !WORKSPACE_REF_PATTERN.test(value.id)) {
    failDecode(`${label}.id: invalid opaque workspace identifier`);
  }
  return { __brand: "WorkspaceRef", id: value.id };
}

/**
 * Normative WorkspaceRef representation for AuthorizationDigest / TA007 paths.
 * Allows only `id`, plus optional TypeScript `__brand` (must be WorkspaceRef).
 */
export function decodeNormativeWorkspaceRef(
  value: unknown,
  label = "WorkspaceRef",
): WorkspaceRef {
  assertObject(value, label);
  for (const key of Object.keys(value)) {
    if (key !== "id" && key !== "__brand") {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  if (!("id" in value)) {
    failDecode(`${label}: missing field id`);
  }
  if ("__brand" in value && value.__brand !== "WorkspaceRef") {
    failDecode(`${label}: invalid __brand`);
  }
  return decodeWorkspaceRef({ id: value.id }, label);
}

export function decodeExecutionScopeKey(
  value: unknown,
  label = "ExecutionScopeKey",
): ExecutionScopeKey {
  if (typeof value !== "string" || !EXECUTION_SCOPE_KEY_PATTERN.test(value)) {
    failDecode(
      `${label}: must be canonical unpadded RFC 4648 Base32 (52 chars)`,
    );
  }
  return value as ExecutionScopeKey;
}

export function brandExecutionScopeKey(valid: string): ExecutionScopeKey {
  return decodeExecutionScopeKey(valid);
}
