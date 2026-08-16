/**
 * Activity-only decoder for resume checkout coherence proof authority.
 *
 * Kept out of `decode/commit.ts` so Workflow bundles do not pull Node-only
 * `validateCommitTargetRef` / `spawnSync` via that shared CommitTask decoder.
 */

import type { ProveCheckedOutTargetCoherentInput } from "../contracts/checkout-sync.js";
import { validateCommitTargetRef } from "../commit/config.js";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeTreeRevision } from "./stages.js";

function decodeProveCommitTargetRef(value: unknown, label: string): string {
  if (typeof value !== "string") {
    failDecode(`${label}: must be string`);
  }
  try {
    return validateCommitTargetRef(value);
  } catch {
    failDecode(`${label}: must be a fully-qualified refs/heads/… ref`);
  }
}

/**
 * Strict decoder for resume-time checkout coherence proof authority.
 * No optional fallback to Worker config — all three fields are required.
 */
export function decodeProveCheckedOutTargetCoherentInput(
  value: unknown,
  label = "ProveCheckedOutTargetCoherentInput",
): ProveCheckedOutTargetCoherentInput {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["sourceRepositoryKey", "targetRef", "expectedCommitRevision"],
    label,
  );
  if (typeof value.sourceRepositoryKey !== "string") {
    failDecode(`${label}.sourceRepositoryKey: must be string`);
  }
  assertValidRepositoryKey(value.sourceRepositoryKey);
  return {
    sourceRepositoryKey: value.sourceRepositoryKey,
    targetRef: decodeProveCommitTargetRef(value.targetRef, `${label}.targetRef`),
    expectedCommitRevision: decodeTreeRevision(
      value.expectedCommitRevision,
      `${label}.expectedCommitRevision`,
    ),
  };
}
