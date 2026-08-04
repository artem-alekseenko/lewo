import { assertExactKeys, assertObject, failDecode } from "./errors.js";

export interface ValidationGateLogV1 {
  schemaVersion: "validation-gate-log/1";
  gateId: string;
  stdout: ValidationGateLogStreamV1;
  stderr: ValidationGateLogStreamV1;
}

export interface ValidationGateLogStreamV1 {
  text: string;
  truncated: boolean;
  capturedByteLength: number;
  observedByteLength: number;
}

/**
 * Strict decode of durable validation-gate-log/1 bytes.
 */
export function decodeValidationGateLogV1(
  value: unknown,
  label = "validation-gate-log/1",
): ValidationGateLogV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["schemaVersion", "gateId", "stdout", "stderr"],
    label,
  );
  if (value.schemaVersion !== "validation-gate-log/1") {
    failDecode(`${label}.schemaVersion: expected validation-gate-log/1`);
  }
  if (typeof value.gateId !== "string" || value.gateId.length === 0) {
    failDecode(`${label}.gateId: invalid`);
  }
  return {
    schemaVersion: "validation-gate-log/1",
    gateId: value.gateId,
    stdout: decodeStream(value.stdout, `${label}.stdout`),
    stderr: decodeStream(value.stderr, `${label}.stderr`),
  };
}

export function decodeValidationGateLogBytes(
  bytes: Uint8Array,
  label = "validation-gate-log/1",
): ValidationGateLogV1 {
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
  return decodeValidationGateLogV1(parsed, label);
}

function decodeStream(
  value: unknown,
  label: string,
): ValidationGateLogStreamV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    ["text", "truncated", "capturedByteLength", "observedByteLength"],
    label,
  );
  if (typeof value.text !== "string") {
    failDecode(`${label}.text: must be string`);
  }
  if (typeof value.truncated !== "boolean") {
    failDecode(`${label}.truncated: must be boolean`);
  }
  if (
    typeof value.capturedByteLength !== "number" ||
    !Number.isInteger(value.capturedByteLength) ||
    value.capturedByteLength < 0
  ) {
    failDecode(`${label}.capturedByteLength: invalid`);
  }
  if (
    typeof value.observedByteLength !== "number" ||
    !Number.isInteger(value.observedByteLength) ||
    value.observedByteLength < 0
  ) {
    failDecode(`${label}.observedByteLength: invalid`);
  }
  return {
    text: value.text,
    truncated: value.truncated,
    capturedByteLength: value.capturedByteLength,
    observedByteLength: value.observedByteLength,
  };
}
