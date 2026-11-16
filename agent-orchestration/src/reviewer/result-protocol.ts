/**
 * Canonical reviewer result protocol (TA023).
 *
 * Single authority for production reviewer instruction nested-shape text and for
 * populated verdict examples used by contract-parity tests. Nested field shapes
 * MUST stay identical to `.agent/schemas/review-result.schema.json` plus
 * production cross-field checks in validateReviewResultBytes.
 *
 * Do not weaken the schema/validator to accept aliases (`basis`, `source`),
 * invented statuses (`reported_passed`), or residual-risk string shorthand.
 */

import { inspectReviewResultProtocol } from "../validate/report-schema.js";
import type { ReviewResultProtocolInspection } from "../contracts/reviewer-protocol.js";

export type {
  ReviewProtocolDecoderCategory,
  ReviewProtocolFailureClass,
  ReviewResultProtocolInspection,
  ReviewerRenderProtocolDiagnostic,
} from "../contracts/reviewer-protocol.js";
export {
  REVIEW_PROTOCOL_DECODER_CATEGORIES,
  REVIEW_PROTOCOL_FAILURE_CLASSES,
} from "../contracts/reviewer-protocol.js";

export { inspectReviewResultProtocol };

export function buildCanonicalAcceptedReviewResultExample(input: {
  reportTaskId: string;
  policyVersion: string;
}): Record<string, unknown> {
  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    policy_version: input.policyVersion,
    verdict: "accepted",
    summary:
      "Assigned-task review accepted: required evidence commands passed, no blocking findings, scope stayed inside the assigned task; one non-blocking follow-up recorded.",
    findings: [
      {
        id: "F001",
        rule_id: "RV-REVIEW-017",
        severity: "medium",
        category: "maintainability",
        blocking: false,
        file: "src/example-module.ts",
        line_start: 30,
        line_end: 34,
        problem:
          "Synthetic non-blocking follow-up: an edge case outside the task acceptance criteria is not handled.",
        evidence:
          "Synthetic evidence pointer only — replace with real subject/evidence references.",
        required_fix:
          "Handle the edge case in a later task if it becomes relevant.",
      },
    ],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "example-required-test-command",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/example-required-test.txt",
        notes:
          "SYNTHETIC schema example only — replace with real required commands from trusted evidence / repository policy",
      },
      {
        command: "git diff --check",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/example-git-diff-check.txt",
        notes: "repository-mandatory textual-change gate when applicable",
      },
      {
        command: "example-optional-extra-check",
        status: "not_run",
        required: false,
        exit_code: null,
        output_ref: null,
        notes:
          "OPTIONAL synthetic command — demonstrates not_run shape only; not required for acceptance",
      },
    ],
    residual_risks: [
      {
        description:
          "Synthetic residual risk object for schema guidance only; replace with real residual risks or use [].",
        severity: "low",
        rule_id: "RV-CORE-012",
      },
    ],
    external_blockers: [],
  };
}

export function buildCanonicalChangesRequiredReviewResultExample(input: {
  reportTaskId: string;
  policyVersion: string;
}): Record<string, unknown> {
  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    policy_version: input.policyVersion,
    verdict: "changes_required",
    summary:
      "Assigned-task review requires changes: one blocking finding and one structured scope violation; no external blockers.",
    findings: [
      {
        id: "F001",
        rule_id: "RV-CORE-001",
        severity: "high",
        category: "correctness",
        blocking: true,
        file: "src/example-module.ts",
        line_start: 10,
        line_end: 20,
        problem:
          "Synthetic blocking finding: required acceptance behavior is incomplete.",
        evidence:
          "Synthetic evidence pointer only — replace with real subject/evidence references.",
        required_fix:
          "Complete the assigned-task acceptance criteria with minimal justified changes.",
      },
    ],
    scope_violations: [
      {
        path: "src/unrelated-helper.ts",
        description:
          "Synthetic scope violation: unrelated helper edited without assigned-task justification.",
        rule_id: "RV-CORE-006",
      },
    ],
    commands_reviewed: [
      {
        command: "example-required-test-command",
        status: "failed",
        required: true,
        exit_code: 1,
        output_ref: "artifacts/agent/example-required-test-failed.txt",
        notes: "SYNTHETIC failed required command evidence",
      },
      {
        command: "git diff --check",
        status: "passed",
        required: true,
        exit_code: 0,
        output_ref: "artifacts/agent/example-git-diff-check.txt",
      },
    ],
    residual_risks: [
      {
        description:
          "Synthetic residual risk after requested changes remain unapplied.",
        severity: "medium",
      },
    ],
    external_blockers: [],
  };
}

export function buildCanonicalBlockedReviewResultExample(input: {
  reportTaskId: string;
  policyVersion: string;
}): Record<string, unknown> {
  return {
    schema_version: "1.0.0",
    task_id: input.reportTaskId,
    policy_version: input.policyVersion,
    verdict: "blocked",
    summary:
      "Assigned-task review blocked by a structured external blocker; subject is not remediable in-place.",
    findings: [],
    scope_violations: [],
    commands_reviewed: [
      {
        command: "example-required-test-command",
        status: "not_run",
        required: true,
        exit_code: null,
        output_ref: null,
        notes:
          "SYNTHETIC: required command not run because external blocker prevented review completion",
      },
    ],
    residual_risks: [],
    external_blockers: [
      {
        description:
          "Synthetic external blocker: required prerequisite environment capability is unavailable.",
        category: "environment",
        rule_id: "RV-CORE-010",
      },
    ],
  };
}

/**
 * Production instruction protocol section for review-result JSON.
 */
export function buildReviewerResultProtocolDescription(input: {
  reportTaskId: string;
  policyVersion: string;
}): string {
  const acceptedJson = JSON.stringify(
    buildCanonicalAcceptedReviewResultExample(input),
    null,
    2,
  );
  const changesJson = JSON.stringify(
    buildCanonicalChangesRequiredReviewResultExample(input),
    null,
    2,
  );
  const blockedJson = JSON.stringify(
    buildCanonicalBlockedReviewResultExample(input),
    null,
    2,
  );
  return [
    "Required JSON document (schema_version 1.0.0).",
    "Emit ONLY the JSON object as your final message (no markdown fences).",
    "",
    "=== CANONICAL REVIEW-RESULT CONTRACT (strict; no aliases / no string shorthand) ===",
    "Scalar/string shorthand entries in arrays are INVALID.",
    "Empty [] placeholders alone are insufficient documentation — follow the",
    "exact object shapes below. The authoritative validator rejects invented",
    "keys (additionalProperties=false) and invented status values.",
    "",
    "Top-level shape (exact keys; no extras):",
    "{",
    `  "schema_version": "1.0.0",`,
    `  "task_id": "${input.reportTaskId}",`,
    `  "policy_version": "${input.policyVersion}",`,
    `  "verdict": "accepted" | "changes_required" | "blocked",`,
    `  "summary": <non-empty string>,`,
    `  "findings": [ ... ],`,
    `  "scope_violations": [ ... ],`,
    `  "commands_reviewed": [ ... ],`,
    `  "residual_risks": [ ... ],`,
    `  "external_blockers": [ ... ]`,
    "}",
    "",
    "findings: array of objects (NOT strings). Each item EXACT keys:",
    "  required: id, rule_id, severity, category, blocking, file, line_start,",
    "            line_end, problem, evidence, required_fix",
    '  id pattern: F001, F002, ...',
    "  rule_id: known RV-* production policy rule id",
    '  severity: "critical" | "high" | "medium" | "low" | "info"',
    '  category: "correctness" | "security" | "contract" | "migration" |',
    '            "testing" | "scope" | "process" | "maintainability" | "other"',
    "  blocking: boolean (critical/high ⇒ blocking true; medium/low/info ⇒ false)",
    "  file / line_start / line_end: string|null / integer|null / integer|null",
    '  INVALID: "findings": ["prose"]',
    "",
    "scope_violations: array of objects (NOT strings). Each item:",
    "  required: path (non-empty string), description (non-empty string)",
    "  optional: rule_id (known RV-* when set)",
    '  INVALID: "scope_violations": ["prose"]',
    "",
    "commands_reviewed: array of objects. Canonical fields ONLY:",
    "  required keys: command, status, required, exit_code, output_ref",
    "  optional: notes (string)",
    '  status enum EXACTLY: "passed" | "failed" | "not_run"',
    "  required: boolean — accepted verdict MUST include ≥1 entry with required:true",
    "            and every required:true entry MUST have status passed",
    "  status ↔ exit_code ↔ output_ref consistency:",
    '    status "passed"  → exit_code MUST be 0; output_ref MUST be non-empty string',
    '    status "failed"  → exit_code MUST be non-zero integer; output_ref non-empty string',
    '    status "not_run" → exit_code MUST be null; output_ref MUST be null;',
    "                      notes MUST be non-empty",
    "  Forbidden aliases / invented fields (additionalProperties=false):",
    '    INVALID keys: "basis", "source", or any other non-canonical key',
    '    INVALID status: "reported_passed" (and any value outside the enum)',
    "  Command names other than repository-global policy examples such as",
    "  `git diff --check` in the populated examples below are SYNTHETIC schema",
    "  placeholders only. Derive real reviewed commands from trusted evidence.",
    '  INVALID: string entries in commands_reviewed.',
    "",
    "residual_risks: array of objects (NOT strings). Each item:",
    "  required: description (non-empty string),",
    '            severity: "critical" | "high" | "medium" | "low" | "info"',
    "  optional: rule_id (known RV-* when set)",
    '  INVALID: "residual_risks": ["prose risk"]',
    "",
    "external_blockers: array of objects. Required non-empty when verdict is blocked;",
    "  MUST be [] for accepted and changes_required. Each item:",
    "  required: description, category, rule_id",
    '  category: "normative_conflict" | "missing_prerequisite" | "environment" |',
    '            "external_dependency" | "other"',
    "  rule_id: known RV-* production policy rule id",
    "",
    "Verdict invariants:",
    '- accepted: no blocking findings; scope_violations []; external_blockers [];',
    "  commands_reviewed must prove ≥1 required:true passed entry",
    "- changes_required: ≥1 blocking finding; external_blockers []",
    "- blocked: non-empty external_blockers",
    "",
    "=== POPULATED ACCEPTED EXAMPLE (production-validator accepted) ===",
    "Uses the current report task_id / policy_version only — schema guidance,",
    "not foreign-task authority:",
    acceptedJson,
    "",
    "=== POPULATED CHANGES_REQUIRED EXAMPLE (production-validator accepted) ===",
    changesJson,
    "",
    "=== POPULATED BLOCKED EXAMPLE (production-validator accepted) ===",
    blockedJson,
  ].join("\n");
}

/** Prove a candidate payload against the production inspector. */
export function inspectReviewResultBytes(
  bytes: Uint8Array,
): ReviewResultProtocolInspection {
  return inspectReviewResultProtocol(bytes);
}
