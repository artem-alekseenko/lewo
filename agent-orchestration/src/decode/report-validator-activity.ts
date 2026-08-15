import type { WorkflowFailureCode } from "../contracts/enums.js";
import type {
  ValidateImplementationReportActivityResult,
  ValidateReviewResultActivityResult,
} from "../contracts/report-validator-activity.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import { decodeValidatedImplementationReport } from "./validation.js";
import { decodeValidatedReviewResult } from "./review.js";
import { decodeReviewerRenderProtocolDiagnostic } from "./reviewer-protocol-diagnostic.js";

const WORKFLOW_FAILURE_CODES: readonly WorkflowFailureCode[] = [
  "implementation_report_invalid",
  "review_result_invalid",
  "execution_draft_invalid",
  "artifact_digest_mismatch",
  "review_revision_mismatch",
  "orchestration_invariant_failed",
  "correlation_id_reused",
  "agent_policy_unavailable",
  "agent_policy_version_mismatch",
];

function decodeWorkflowFailureCode(
  value: unknown,
  label: string,
): WorkflowFailureCode {
  if (
    typeof value !== "string" ||
    !(WORKFLOW_FAILURE_CODES as readonly string[]).includes(value)
  ) {
    failDecode(`${label}: unknown WorkflowFailureCode`);
  }
  return value as WorkflowFailureCode;
}

export function decodeValidateImplementationReportActivityResult(
  value: unknown,
  label = "ValidateImplementationReportActivityResult",
): ValidateImplementationReportActivityResult {
  assertObject(value, label);
  if (value.kind === "validated") {
    assertExactKeys(value, ["kind", "implementation"], label);
    return {
      kind: "validated",
      implementation: decodeValidatedImplementationReport(
        value.implementation,
        `${label}.implementation`,
      ),
    };
  }
  if (value.kind === "rejected") {
    assertExactKeys(value, ["kind", "code"], label);
    return {
      kind: "rejected",
      code: decodeWorkflowFailureCode(value.code, `${label}.code`),
    };
  }
  failDecode(`${label}: unknown kind`);
}

export function decodeValidateReviewResultActivityResult(
  value: unknown,
  label = "ValidateReviewResultActivityResult",
): ValidateReviewResultActivityResult {
  assertObject(value, label);
  if (value.kind === "validated") {
    assertExactKeys(value, ["kind", "review"], label);
    return {
      kind: "validated",
      review: decodeValidatedReviewResult(value.review, `${label}.review`),
    };
  }
  if (value.kind === "rejected") {
    // Pre-TA023: exact { kind, code }. TA023 may add protocolDiagnostic.
    if (
      !("protocolDiagnostic" in value) ||
      value.protocolDiagnostic === undefined
    ) {
      assertExactKeys(value, ["kind", "code"], label);
      return {
        kind: "rejected",
        code: decodeWorkflowFailureCode(value.code, `${label}.code`),
      };
    }
    assertExactKeys(value, ["kind", "code", "protocolDiagnostic"], label);
    return {
      kind: "rejected",
      code: decodeWorkflowFailureCode(value.code, `${label}.code`),
      protocolDiagnostic: decodeReviewerRenderProtocolDiagnostic(
        value.protocolDiagnostic,
        `${label}.protocolDiagnostic`,
      ),
    };
  }
  failDecode(`${label}: unknown kind`);
}
