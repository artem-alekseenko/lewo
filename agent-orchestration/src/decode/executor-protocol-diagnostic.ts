/**
 * Pure decode of bounded executor render-protocol diagnostics (TA022).
 * Workflow-safe — no filesystem imports.
 */

import type {
  ExecutorProtocolDecoderCategory,
  ExecutorProtocolFailureClass,
  ExecutorRenderProtocolDiagnostic,
} from "../contracts/executor-protocol.js";
import {
  EXECUTOR_PROTOCOL_DECODER_CATEGORIES,
  EXECUTOR_PROTOCOL_FAILURE_CLASSES,
} from "../contracts/executor-protocol.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

export function decodeExecutorRenderProtocolDiagnostic(
  value: unknown,
  label = "ExecutorRenderProtocolDiagnostic",
): ExecutorRenderProtocolDiagnostic {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "logicalImplementationAttempt",
      "renderAttempt",
      "protocolFailureClass",
      "outcomeByteLength",
      "outcomeSha256Hex",
      "decoderCategory",
    ],
    label,
  );
  if (value.schemaVersion !== "executor-render-protocol-diagnostic/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (
    typeof value.logicalImplementationAttempt !== "number" ||
    !Number.isInteger(value.logicalImplementationAttempt) ||
    value.logicalImplementationAttempt < 0
  ) {
    failDecode(`${label}.logicalImplementationAttempt: invalid`);
  }
  if (
    typeof value.renderAttempt !== "number" ||
    !Number.isInteger(value.renderAttempt) ||
    value.renderAttempt < 0
  ) {
    failDecode(`${label}.renderAttempt: invalid`);
  }
  if (
    typeof value.protocolFailureClass !== "string" ||
    !(EXECUTOR_PROTOCOL_FAILURE_CLASSES as readonly string[]).includes(
      value.protocolFailureClass,
    )
  ) {
    failDecode(`${label}.protocolFailureClass: invalid`);
  }
  if (
    !(
      value.outcomeByteLength === null ||
      (typeof value.outcomeByteLength === "number" &&
        Number.isInteger(value.outcomeByteLength) &&
        value.outcomeByteLength >= 0)
    )
  ) {
    failDecode(`${label}.outcomeByteLength: invalid`);
  }
  if (
    !(
      value.outcomeSha256Hex === null ||
      (typeof value.outcomeSha256Hex === "string" &&
        /^[0-9a-f]{64}$/.test(value.outcomeSha256Hex))
    )
  ) {
    failDecode(`${label}.outcomeSha256Hex: invalid`);
  }
  if (
    !(
      value.decoderCategory === null ||
      (typeof value.decoderCategory === "string" &&
        (EXECUTOR_PROTOCOL_DECODER_CATEGORIES as readonly string[]).includes(
          value.decoderCategory,
        ))
    )
  ) {
    failDecode(`${label}.decoderCategory: invalid`);
  }
  return {
    schemaVersion: "executor-render-protocol-diagnostic/1",
    logicalImplementationAttempt: value.logicalImplementationAttempt,
    renderAttempt: value.renderAttempt,
    protocolFailureClass:
      value.protocolFailureClass as ExecutorProtocolFailureClass,
    outcomeByteLength: value.outcomeByteLength,
    outcomeSha256Hex: value.outcomeSha256Hex,
    decoderCategory:
      value.decoderCategory as ExecutorProtocolDecoderCategory | null,
  };
}
