/**
 * Canonical executor outcome protocol (TA022).
 *
 * Single authority for production executor + correction instruction text and for
 * the populated draft_ready example used by contract-parity tests. Nested field
 * shapes MUST stay identical to decodeAgentOutcome / decodeExecutorDraftReportContent.
 *
 * Do not weaken the decoder to accept string shorthand; keep this description
 * contract-identical with the strict structured schema.
 *
 * Correction pass #1: the populated example is task-aware (uses the assigned
 * taskKey) and must remain policy-semantically valid — no foreign task IDs,
 * no hand-authored migrations as generatedArtifacts, no mandatory gate as
 * not_run.
 *
 * Correction pass #2: sample commands (other than repository-global policy
 * examples such as `git diff --check`) are synthetic placeholders only —
 * never concrete unrelated subsystem commands that bias later product tasks.
 */

import type { AgentOutcomeParsed } from "./outcome.js";
import type { ExecutorDraftReportContentV1 } from "./draft-report-content.js";

export type {
  ExecutorProtocolDecoderCategory,
  ExecutorProtocolFailureClass,
  ExecutorRenderProtocolDiagnostic,
} from "../contracts/executor-protocol.js";
export {
  EXECUTOR_PROTOCOL_DECODER_CATEGORIES,
  EXECUTOR_PROTOCOL_FAILURE_CLASSES,
} from "../contracts/executor-protocol.js";

/**
 * Canonical populated reportContent accepted by the strict decoder.
 * Always refers to the currently assigned taskKey — never a foreign task.
 */
export function buildCanonicalPopulatedReportContent(
  taskKey: string,
): ExecutorDraftReportContentV1 {
  return {
    schemaVersion: "executor-draft-report-content/1",
    initialGitObservation: {
      clean: true,
      status_short: "",
      notes: "Recorded before edits; trusted prepareWorkspace remains authority.",
    },
    requirementMapping: [
      {
        requirement_ref: taskKey,
        satisfaction: "satisfied",
        evidence:
          "Assigned-task acceptance criteria satisfied; regression evidence recorded in commandsAttempted.",
        required: true,
      },
    ],
    implementationNotes:
      "Minimal coherent diff for the assigned task only; neighboring tasks untouched.",
    commandsAttempted: [
      {
        command: "example-required-test-command",
        status: "passed",
        exit_code: 0,
        notes:
          "SYNTHETIC schema example only — replace with real required commands from the assigned task / repository policy",
      },
      {
        command: "example-optional-lint --check",
        status: "failed",
        exit_code: 1,
        notes:
          "OPTIONAL synthetic command — historical non-terminal first attempt; see later successful rerun",
      },
      {
        command: "example-optional-lint --check",
        status: "passed",
        exit_code: 0,
        notes: "OPTIONAL synthetic command — successful rerun after fix",
      },
      {
        command: "git diff --check",
        status: "passed",
        exit_code: 0,
        notes: "repository-mandatory textual-change gate",
      },
      {
        command: "example-optional-extra-check",
        status: "not_run",
        exit_code: null,
        notes:
          "OPTIONAL non-required synthetic command; intentionally not run — demonstrates not_run shape only",
      },
    ],
    generatedArtifacts: [
      {
        path: "generated/example.json",
        action: "regenerated",
        generator_command: "example-generator --write",
        notes:
          "Synthetic generated artifact only. generatedArtifacts lists generator-produced outputs; ordinary hand-authored source files do not belong here.",
      },
    ],
    deviations: [
      {
        description: "Touched a previously accepted helper module",
        justification:
          "Required by the current assigned task acceptance criteria; prior behavior preserved by regression tests.",
        rule_id: "scope-prior-code",
      },
    ],
  };
}

/**
 * Complete draft_ready outcome using every nested reportContent collection.
 * Contract-parity tests assert decodeAgentOutcome accepts this object — and
 * that the same object is what production instructions embed for taskKey.
 */
export function buildCanonicalDraftReadyOutcomeExample(taskKey: string): {
  schemaVersion: "executor-agent-outcome/2";
  outcome: "draft_ready";
  summary: string;
  draftMarkdown: string;
  externalBlockCodes: [];
  reportContent: ExecutorDraftReportContentV1;
} {
  return {
    schemaVersion: "executor-agent-outcome/2",
    outcome: "draft_ready",
    summary: "Implemented the assigned task with structured reportContent.",
    draftMarkdown:
      "# Implementation draft\n\nMinimal coherent change for the assigned taskKey.\n",
    externalBlockCodes: [],
    reportContent: buildCanonicalPopulatedReportContent(taskKey),
  };
}

/**
 * Production instruction protocol section — shared by executor and correction.
 * Nested shapes mirror decodeExecutorDraftReportContent / decodeAgentOutcome.
 *
 * Byte-identical for the same (taskKey, outcomeLeaf). outcomeLeaf already
 * encodes logicalImplementationAttempt + renderAttempt.
 */
export function buildExecutorOutcomeProtocolDescription(
  outcomeLeaf: string,
  taskKey: string,
): string {
  const exampleJson = JSON.stringify(
    buildCanonicalDraftReadyOutcomeExample(taskKey),
    null,
    2,
  );
  return [
    "When finished, write exactly one JSON file at this relative path (worktree root leaf only):",
    `  ${outcomeLeaf}`,
    "",
    "Production protocol schemaVersion: executor-agent-outcome/2",
    "",
    "=== CANONICAL OUTCOME CONTRACT (strict; no string shorthand) ===",
    "Scalar/string shorthand entries in arrays are INVALID.",
    "Empty [] placeholders alone are insufficient documentation — follow the",
    "exact object shapes below. The authoritative decoder rejects prose strings",
    "in requirementMapping, deviations, generatedArtifacts, and commandsAttempted.",
    "",
    "For outcome draft_ready, emit exactly this top-level shape",
    "(reportContent is REQUIRED):",
    "{",
    '  "schemaVersion": "executor-agent-outcome/2",',
    '  "outcome": "draft_ready",',
    '  "summary": "<short summary of what you did>",',
    '  "draftMarkdown": "<implementation draft / report markdown>",',
    '  "externalBlockCodes": [],',
    '  "reportContent": { ... executor-draft-report-content/1 ... }',
    "}",
    "",
    "reportContent schemaVersion MUST be executor-draft-report-content/1.",
    "reportContent is untrusted descriptive material only. Exact nested shapes:",
    "",
    "initialGitObservation:",
    "  null",
    "  OR object with EXACT keys:",
    '    { "clean": <boolean>, "status_short": <string>, "notes": <string> }',
    "  No other keys. Not TreeRevision authority.",
    "",
    "requirementMapping: array of objects (NOT strings). Each item EXACT keys:",
    "  {",
    '    "requirement_ref": <non-empty string>,',
    '    "satisfaction": "satisfied" | "partial" | "unsatisfied" | "blocked" | "not_applicable",',
    '    "evidence": <string>,',
    '    "required": <boolean>',
    "  }",
    '  INVALID: "requirementMapping": ["prose description"]',
    "  Set required:true ONLY for acceptance work that the assigned frozen task",
    "  itself must complete. A cited requirement that describes deferred,",
    "  neighboring, or future-task work is context-only: record it as",
    "  required:false (or omit it) when its satisfaction is partial, unsatisfied,",
    "  blocked, or not_applicable.",
    "  A draft_ready result becomes status:completed downstream. Therefore a",
    "  partial, unsatisfied, or blocked requirementMapping entry MUST NEVER have",
    "  required:true in draft_ready; do not claim deferred work is required for",
    "  the current task merely because its identifier appears in task references.",
    "",
    "implementationNotes: string",
    "",
    "commandsAttempted: array of objects. Canonical fields ONLY:",
    "  command (non-empty string), status, exit_code, notes (string).",
    "  status ↔ exit_code consistency (descriptive history only):",
    '    status "passed" → exit_code MUST be 0',
    '    status "failed" → exit_code MUST be the actual non-zero integer when known;',
    "      use null when no numeric exit code is known (do not invent 0)",
    '    status "not_run" → exit_code MUST be null',
    "  Do NOT emit commandsAttempted.required or commandsAttempted.output_ref —",
    "  those are not trusted and are not part of the canonical v2 command-attempt shape.",
    "  Repository-mandatory gates that apply (for example `git diff --check` when",
    "  textual changes exist) MUST NOT be recorded as not_run in a draft_ready result.",
    "  Command names other than repository-global policy examples such as",
    "  `git diff --check` in the populated example below are SYNTHETIC schema",
    "  placeholders only. Derive real required commands from the assigned task and",
    "  repository policy. Do NOT copy synthetic example commands merely because",
    "  they appear in this protocol description.",
    '  INVALID: string entries in commandsAttempted.',
    "",
    "generatedArtifacts: array of objects (NOT { path, description }). Each item:",
    "  required: path (non-empty string), action",
    '  action: "unchanged" | "regenerated" | "not_applicable"',
    "  optional: generator_command (string), notes (string)",
    "  generatedArtifacts describes GENERATOR-PRODUCED artifacts only.",
    "  Ordinary hand-authored source files (including hand-authored migrations)",
    "  do NOT belong in generatedArtifacts merely because the task created them.",
    '  INVALID: "description" key; INVALID: string entries.',
    "",
    "deviations: array of objects (NOT strings). Each item:",
    "  required: description (string), justification (string)",
    "  optional: rule_id (string; freeform descriptive id on the draft).",
    "  Final `.agent` implementation-report assembly retains rule_id only when it",
    "  is a known production RV-* policy id; unknown freeform ids are omitted.",
    '  INVALID: "deviations": ["prose"]',
    "",
    "Complete non-empty draft_ready example (accepted by the production decoder).",
    "The example uses the currently assigned taskKey only — it is schema guidance,",
    "not foreign-task authority:",
    exampleJson,
    "",
    "For outcome blocked (external blocker before a usable draft), emit:",
    "{",
    '  "schemaVersion": "executor-agent-outcome/2",',
    '  "outcome": "blocked",',
    '  "summary": "<why blocked>",',
    '  "draftMarkdown": "",',
    '  "externalBlockCodes": ["environment_unavailable" | "external_prerequisite" | "normative_conflict"]',
    "}",
    "Do not invent reportContent for blocked outcomes.",
    "",
    `Rules for ${outcomeLeaf}:`,
    '- Use outcome "blocked" ONLY for true external blockers with non-empty canonical sorted externalBlockCodes.',
    '- Use outcome "draft_ready" when you produced an implementation draft (externalBlockCodes must be [], reportContent required).',
    "- Do not invent TreeRevision, WorkspaceRef, ExecutionScopeKey, ArtifactBinding, validation source, trusted output_ref, or candidate policy fields.",
    "- Do not embed secrets, tokens, credentials, or environment variable dumps.",
    "- Do not write any other `.lewo-executor*` control path.",
  ].join("\n");
}

/** Type helper: prove the canonical example matches AgentOutcomeParsed draft_ready. */
export type CanonicalDraftReadyExample = Extract<
  AgentOutcomeParsed,
  { outcome: "draft_ready" }
>;
