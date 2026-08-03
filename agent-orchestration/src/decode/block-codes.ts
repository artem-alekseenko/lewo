import {
  EXTERNAL_BLOCK_CODE_ORDER,
  type ExternalWorkflowBlockCode,
  type NonEmptyExternalBlockCodes,
} from "../contracts/enums.js";
import { failDecode } from "./errors.js";

const ALLOWED = new Set<string>(EXTERNAL_BLOCK_CODE_ORDER);

function isExternalWorkflowBlockCode(
  value: string,
): value is ExternalWorkflowBlockCode {
  return ALLOWED.has(value);
}

/**
 * Decode external block codes: non-empty, closed enum, canonical sorted, deduplicated.
 */
export function decodeNonEmptyExternalBlockCodes(
  value: unknown,
  label = "externalBlockCodes",
): NonEmptyExternalBlockCodes {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be a non-empty array`);
  }
  if (value.length === 0) {
    failDecode(`${label}: must be non-empty`);
  }

  const seen = new Set<ExternalWorkflowBlockCode>();
  for (const item of value) {
    if (typeof item !== "string" || !isExternalWorkflowBlockCode(item)) {
      failDecode(`${label}: unknown or invalid code ${String(item)}`);
    }
    seen.add(item);
  }

  const canonical = EXTERNAL_BLOCK_CODE_ORDER.filter((code) => seen.has(code));
  if (canonical.length === 0) {
    failDecode(`${label}: must be non-empty after canonicalization`);
  }

  // Reject non-canonical input order/duplicates at the boundary.
  if (value.length !== canonical.length) {
    failDecode(`${label}: duplicates are not allowed`);
  }
  for (let i = 0; i < canonical.length; i += 1) {
    if (value[i] !== canonical[i]) {
      failDecode(
        `${label}: must be canonical sorted and deduplicated (${canonical.join(",")})`,
      );
    }
  }

  return canonical as unknown as NonEmptyExternalBlockCodes;
}
