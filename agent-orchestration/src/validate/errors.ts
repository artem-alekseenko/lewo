import type { WorkflowFailureCode } from "../contracts/enums.js";

/**
 * Typed validation rejection at the report-validator trust boundary.
 * One rejection carries exactly one closed WorkflowFailureCode.
 */
export class ReportValidationRejection extends Error {
  override readonly name = "ReportValidationRejection";
  readonly code: WorkflowFailureCode;

  constructor(code: WorkflowFailureCode, message: string) {
    super(message);
    this.code = code;
  }
}

export function rejectValidation(
  code: WorkflowFailureCode,
  message: string,
): never {
  throw new ReportValidationRejection(code, message);
}
