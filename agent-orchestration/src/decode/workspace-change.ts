import { assertObject, failDecode } from "./errors.js";

/**
 * Strict decode of executor-workspace-change/1.
 * Malformed/missing fields fail closed — never defaulted to empty strings.
 * Truncated status fails closed (cannot produce an incomplete gate set treated
 * as complete). Validation family selection uses live Git; this binding is
 * still re-verified and decoded exactly when consumed for report material.
 */
export interface DecodedWorkspaceChangeV1 {
  schemaVersion: "executor-workspace-change/1";
  gitStatusShort: string;
  gitStatusShortTruncated: boolean;
  diffStat: string;
  diffStatTruncated: boolean;
}

export function decodeWorkspaceChangeBytes(
  bytes: Uint8Array,
  label = "workspaceChange",
): DecodedWorkspaceChangeV1 {
  const obj = parseJsonObject(bytes, label);
  return decodeWorkspaceChangeObject(obj, label);
}

export function decodeWorkspaceChangeObject(
  value: Record<string, unknown>,
  label: string,
): DecodedWorkspaceChangeV1 {
  if (value.schemaVersion !== "executor-workspace-change/1") {
    failDecode(`${label}.schemaVersion: expected executor-workspace-change/1`);
  }
  for (const key of [
    "gitStatusShort",
    "gitStatusShortTruncated",
    "diffStat",
    "diffStatTruncated",
  ] as const) {
    if (!(key in value)) {
      failDecode(`${label}.${key}: required`);
    }
  }
  if (typeof value.gitStatusShort !== "string") {
    failDecode(`${label}.gitStatusShort: must be string (not defaulted)`);
  }
  if (typeof value.gitStatusShortTruncated !== "boolean") {
    failDecode(`${label}.gitStatusShortTruncated: must be boolean`);
  }
  if (typeof value.diffStat !== "string") {
    failDecode(`${label}.diffStat: must be string (not defaulted)`);
  }
  if (typeof value.diffStatTruncated !== "boolean") {
    failDecode(`${label}.diffStatTruncated: must be boolean`);
  }
  if (value.gitStatusShortTruncated) {
    failDecode(
      `${label}: truncated gitStatusShort cannot be treated as complete`,
    );
  }
  return {
    schemaVersion: "executor-workspace-change/1",
    gitStatusShort: value.gitStatusShort,
    gitStatusShortTruncated: value.gitStatusShortTruncated,
    diffStat: value.diffStat,
    diffStatTruncated: value.diffStatTruncated,
  };
}

function parseJsonObject(
  bytes: Uint8Array,
  label: string,
): Record<string, unknown> {
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    failDecode(`${label}: malformed UTF-8`);
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    failDecode(`${label}: malformed JSON`);
  }
  assertObject(parsed, label);
  return parsed as Record<string, unknown>;
}
