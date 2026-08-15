/**
 * Pure decode of bounded implementation-report protocol diagnostics (TA024).
 * Workflow-safe — no filesystem imports.
 */

import type {
  ImplementationReportProtocolDecoderCategory,
  ImplementationReportProtocolDiagnostic,
  ImplementationReportProtocolFailureClass,
} from "../contracts/implementation-report-protocol.js";
import {
  IMPLEMENTATION_REPORT_PROTOCOL_DECODER_CATEGORIES,
  IMPLEMENTATION_REPORT_PROTOCOL_FAILURE_CLASSES,
} from "../contracts/implementation-report-protocol.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

export function decodeImplementationReportProtocolDiagnostic(
  value: unknown,
  label = "ImplementationReportProtocolDiagnostic",
): ImplementationReportProtocolDiagnostic {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "protocolFailureClass",
      "reportByteLength",
      "reportSha256Hex",
      "decoderCategories",
    ],
    label,
  );
  if (value.schemaVersion !== "implementation-report-protocol-diagnostic/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (
    typeof value.protocolFailureClass !== "string" ||
    !(IMPLEMENTATION_REPORT_PROTOCOL_FAILURE_CLASSES as readonly string[]).includes(
      value.protocolFailureClass,
    )
  ) {
    failDecode(`${label}.protocolFailureClass: invalid`);
  }
  if (
    typeof value.reportByteLength !== "number" ||
    !Number.isInteger(value.reportByteLength) ||
    value.reportByteLength < 0
  ) {
    failDecode(`${label}.reportByteLength: invalid`);
  }
  if (
    typeof value.reportSha256Hex !== "string" ||
    !/^[0-9a-f]{64}$/.test(value.reportSha256Hex)
  ) {
    failDecode(`${label}.reportSha256Hex: invalid`);
  }
  if (!Array.isArray(value.decoderCategories)) {
    failDecode(`${label}.decoderCategories: invalid`);
  }
  const categories: ImplementationReportProtocolDecoderCategory[] = [];
  for (let i = 0; i < value.decoderCategories.length; i += 1) {
    const cat = value.decoderCategories[i];
    if (
      typeof cat !== "string" ||
      !(IMPLEMENTATION_REPORT_PROTOCOL_DECODER_CATEGORIES as readonly string[]).includes(
        cat,
      )
    ) {
      failDecode(`${label}.decoderCategories[${i}]: invalid`);
    }
    categories.push(cat as ImplementationReportProtocolDecoderCategory);
  }
  if (value.protocolFailureClass === "malformed_json" && categories.length > 0) {
    failDecode(`${label}.decoderCategories: must be empty for malformed_json`);
  }
  return {
    schemaVersion: "implementation-report-protocol-diagnostic/1",
    protocolFailureClass:
      value.protocolFailureClass as ImplementationReportProtocolFailureClass,
    reportByteLength: value.reportByteLength,
    reportSha256Hex: value.reportSha256Hex,
    decoderCategories: categories,
  };
}
