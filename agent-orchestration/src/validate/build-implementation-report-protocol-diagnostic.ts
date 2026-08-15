/**
 * Build a bounded implementation-report protocol diagnostic (TA024).
 * Never embeds raw report JSON, messages, paths, command strings, or AJV text.
 *
 * Combines raw schema inspection with the exact rejection classification from
 * the validation branch (never inferred from free-form messages).
 */

import type {
  ImplementationReportProtocolDecoderCategory,
  ImplementationReportProtocolDiagnostic,
  ImplementationReportProtocolFailureClass,
} from "../contracts/implementation-report-protocol.js";
import { inspectImplementationReportProtocol } from "./report-schema.js";

const CATEGORY_ORDER: readonly ImplementationReportProtocolDecoderCategory[] = [
  "schema_envelope",
  "task_identity",
  "summary",
  "initial_git_state",
  "changed_files",
  "requirement_mapping",
  "commands",
  "generated_artifacts",
  "deviations",
  "blockers",
  "git",
  "status_invariant",
  "unknown",
];

function mergeCategories(
  ...groups: readonly (readonly ImplementationReportProtocolDecoderCategory[])[]
): ImplementationReportProtocolDecoderCategory[] {
  const set = new Set<ImplementationReportProtocolDecoderCategory>();
  for (const group of groups) {
    for (const cat of group) {
      set.add(cat);
    }
  }
  return CATEGORY_ORDER.filter((c) => set.has(c));
}

export function buildImplementationReportProtocolDiagnostic(input: {
  /** Same candidate bytes that validateImplementationReport evaluated. */
  reportBytes: Uint8Array;
  /**
   * Exact branch classification from ReportValidationRejection.implementationProtocol.
   * Required on the production Activity path; optional for raw forensic helpers.
   */
  rejectionClassification?: {
    failureClass: ImplementationReportProtocolFailureClass;
    categories: readonly ImplementationReportProtocolDecoderCategory[];
  };
}): ImplementationReportProtocolDiagnostic {
  const inspection = inspectImplementationReportProtocol(input.reportBytes);
  const rejection = input.rejectionClassification;

  const failureClass: ImplementationReportProtocolFailureClass =
    rejection?.failureClass === "malformed_json" ||
    inspection.protocolFailureClass === "malformed_json" ||
    inspection.jsonParse === "fail"
      ? "malformed_json"
      : (rejection?.failureClass ??
        inspection.protocolFailureClass ??
        "schema_invalid");

  if (failureClass === "malformed_json") {
    return {
      schemaVersion: "implementation-report-protocol-diagnostic/1",
      protocolFailureClass: "malformed_json",
      reportByteLength: inspection.byteLength,
      reportSha256Hex: inspection.sha256Hex,
      decoderCategories: [],
    };
  }

  const decoderCategories = mergeCategories(
    inspection.categories,
    rejection?.categories ?? [],
  );

  return {
    schemaVersion: "implementation-report-protocol-diagnostic/1",
    protocolFailureClass: failureClass,
    reportByteLength: inspection.byteLength,
    reportSha256Hex: inspection.sha256Hex,
    decoderCategories:
      decoderCategories.length > 0 ? decoderCategories : ["unknown"],
  };
}
