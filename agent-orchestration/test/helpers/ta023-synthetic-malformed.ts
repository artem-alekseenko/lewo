/**
 * Synthetic sanitized malformed review-result payloads (TA023).
 *
 * Reproduce the same structural failure categories as the live T097 incident
 * without committing verbatim production reviewer JSON.
 */

/** Render-0-shaped: forbidden `basis`, missing required/output_ref, string risks. */
export function syntheticRender0MalformedReview(input: {
  reportTaskId: string;
  policyVersion: string;
}): Record<string, unknown> {
  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    policy_version: input.policyVersion,
    verdict: "accepted",
    summary: "Synthetic sanitized accepted-shaped review for TA023 regressions.",
    findings: [],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "example-required-test-command",
        status: "passed",
        exit_code: 0,
        basis: "trusted validation evidence",
      },
    ],
    residual_risks: [
      "synthetic residual risk string shorthand A",
      "synthetic residual risk string shorthand B",
    ],
    external_blockers: [],
  };
}

/**
 * Render-1-shaped: forbidden `source`, invented `reported_passed`, missing
 * required/exit_code/output_ref, string risks.
 */
export function syntheticRender1MalformedReview(input: {
  reportTaskId: string;
  policyVersion: string;
}): Record<string, unknown> {
  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    policy_version: input.policyVersion,
    verdict: "accepted",
    summary: "Synthetic sanitized accepted-shaped review for TA023 regressions.",
    findings: [],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "example-required-test-command",
        status: "passed",
        source: "evidence",
      },
      {
        command: "example-optional-lint --check",
        status: "reported_passed",
        source: "evidence",
      },
      {
        command: "example-optional-lint --check",
        status: "reported_passed",
        source: "evidence",
      },
      {
        command: "git diff --check",
        status: "reported_passed",
        source: "evidence",
      },
      {
        command: "example-optional-extra-check",
        status: "reported_passed",
        source: "evidence",
      },
    ],
    residual_risks: [
      "synthetic residual risk string shorthand A",
      "synthetic residual risk string shorthand B",
    ],
    external_blockers: [],
  };
}
