/**
 * Fail-closed plan-authority errors (TA015 / capability 003).
 * Messages stay bounded; no plan-file body bytes or absolute paths.
 */

export type PlanAuthorityFailureCode =
  | "invalid_bind_request"
  | "invalid_plan_locator"
  | "invalid_plan_source_revision"
  | "repository_key_mismatch"
  | "plan_blob_missing"
  | "plan_object_not_blob"
  | "plan_file_too_large"
  | "plan_parse_failed"
  | "plan_invalid_utf8"
  | "ambiguous_task_syntax"
  | "malformed_task_key"
  | "malformed_phase_identity"
  | "missing_phase_membership"
  | "ambiguous_phase_membership"
  | "duplicate_task_key"
  | "unknown_dependency"
  | "dependency_cycle"
  | "plan_bounds_exceeded"
  | "task_not_in_plan"
  | "plan_digest_mismatch"
  | "definition_digest_mismatch"
  | "eligibility_input_invalid";

export class PlanAuthorityError extends Error {
  override readonly name = "PlanAuthorityError";
  readonly code: PlanAuthorityFailureCode;

  constructor(code: PlanAuthorityFailureCode, message: string) {
    super(message);
    this.code = code;
  }
}

export function failPlan(
  code: PlanAuthorityFailureCode,
  message: string,
): never {
  throw new PlanAuthorityError(code, message);
}

export function isPlanAuthorityError(
  error: unknown,
): error is PlanAuthorityError {
  return error instanceof PlanAuthorityError;
}
