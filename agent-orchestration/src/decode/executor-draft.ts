import type {
  ExecutorAttemptedCommand,
  ExecutorDeviation,
  ExecutorDraftReportContentV1,
  ExecutorGeneratedArtifact,
  ExecutorRequirementMappingEntry,
} from "../executor/draft-report-content.js";
import { EMPTY_DRAFT_REPORT_CONTENT } from "../executor/draft-report-content.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

const MAX_SUMMARY = 4_000;
const MAX_NOTES = 8_000;
const MAX_STATUS_SHORT = 8_000;
const MAX_ENTRIES = 256;
const MAX_COMMAND = 4_096;

export interface DecodedExecutionDraft {
  schemaVersion: "executor-execution-draft/1" | "executor-execution-draft/2";
  summary: string;
  draftMarkdown: string;
  reportContent: ExecutorDraftReportContentV1;
}

/**
 * Strict decode of executor execution draft bytes.
 * /1 drafts get empty reportContent; /2 must carry reportContent.
 */
export function decodeExecutionDraftBytes(
  bytes: Uint8Array,
  label = "executionDraft",
): DecodedExecutionDraft {
  const obj = parseJsonObject(bytes, label);
  if (
    obj.schemaVersion !== "executor-execution-draft/1" &&
    obj.schemaVersion !== "executor-execution-draft/2"
  ) {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (typeof obj.summary !== "string") {
    failDecode(`${label}.summary: must be string`);
  }
  if (typeof obj.draftMarkdown !== "string") {
    failDecode(`${label}.draftMarkdown: must be string`);
  }

  // Reject agent attempts to supply trusted authority fields as structured keys.
  for (const banned of [
    "executionScopeKey",
    "treeRevision",
    "validatedTreeRevision",
    "measuredTreeRevision",
    "policyVersion",
    "policy_version",
    "validationResult",
  ] as const) {
    // Presence of these keys is stripped for authority; content remains untrusted.
    void banned;
  }

  let reportContent = EMPTY_DRAFT_REPORT_CONTENT;
  if (obj.schemaVersion === "executor-execution-draft/2") {
    if (!("reportContent" in obj)) {
      failDecode(`${label}.reportContent: required for draft/2`);
    }
    reportContent = decodeReportContent(
      obj.reportContent,
      `${label}.reportContent`,
    );
  } else if ("reportContent" in obj && obj.reportContent !== undefined) {
    reportContent = decodeReportContent(
      obj.reportContent,
      `${label}.reportContent`,
    );
  }

  return {
    schemaVersion: obj.schemaVersion,
    summary: truncate(obj.summary, MAX_SUMMARY),
    draftMarkdown: truncate(obj.draftMarkdown, MAX_NOTES),
    reportContent,
  };
}

/** Exported for TA008 structured agent-outcome decode. */
export function decodeExecutorDraftReportContent(
  value: unknown,
  label = "reportContent",
): ExecutorDraftReportContentV1 {
  return decodeReportContent(value, label);
}

function decodeReportContent(
  value: unknown,
  label: string,
): ExecutorDraftReportContentV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "initialGitObservation",
      "requirementMapping",
      "implementationNotes",
      "commandsAttempted",
      "generatedArtifacts",
      "deviations",
    ],
    label,
  );
  if (value.schemaVersion !== "executor-draft-report-content/1") {
    failDecode(`${label}.schemaVersion: expected executor-draft-report-content/1`);
  }
  if (typeof value.implementationNotes !== "string") {
    failDecode(`${label}.implementationNotes: must be string`);
  }
  return {
    schemaVersion: "executor-draft-report-content/1",
    initialGitObservation: decodeInitialGit(
      value.initialGitObservation,
      `${label}.initialGitObservation`,
    ),
    requirementMapping: decodeRequirementMapping(
      value.requirementMapping,
      `${label}.requirementMapping`,
    ),
    implementationNotes: truncate(value.implementationNotes, MAX_NOTES),
    commandsAttempted: decodeCommandsAttempted(
      value.commandsAttempted,
      `${label}.commandsAttempted`,
    ),
    generatedArtifacts: decodeGenerated(
      value.generatedArtifacts,
      `${label}.generatedArtifacts`,
    ),
    deviations: decodeDeviations(value.deviations, `${label}.deviations`),
  };
}

function decodeInitialGit(
  value: unknown,
  label: string,
): ExecutorDraftReportContentV1["initialGitObservation"] {
  if (value === null) {
    return null;
  }
  assertObject(value, label);
  assertExactKeys(value, ["clean", "status_short", "notes"], label);
  if (typeof value.clean !== "boolean") {
    failDecode(`${label}.clean: must be boolean`);
  }
  if (typeof value.status_short !== "string") {
    failDecode(`${label}.status_short: must be string`);
  }
  if (typeof value.notes !== "string") {
    failDecode(`${label}.notes: must be string`);
  }
  return {
    clean: value.clean,
    status_short: truncate(value.status_short, MAX_STATUS_SHORT),
    notes: truncate(value.notes, MAX_NOTES),
  };
}

function decodeRequirementMapping(
  value: unknown,
  label: string,
): readonly ExecutorRequirementMappingEntry[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be an array`);
  }
  if (value.length > MAX_ENTRIES) {
    failDecode(`${label}: too many entries`);
  }
  const out: ExecutorRequirementMappingEntry[] = [];
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    assertObject(item, `${label}[${i}]`);
    assertExactKeys(
      item,
      ["requirement_ref", "satisfaction", "evidence", "required"],
      `${label}[${i}]`,
    );
    if (typeof item.requirement_ref !== "string" || item.requirement_ref.length === 0) {
      failDecode(`${label}[${i}].requirement_ref: invalid`);
    }
    if (
      item.satisfaction !== "satisfied" &&
      item.satisfaction !== "partial" &&
      item.satisfaction !== "unsatisfied" &&
      item.satisfaction !== "blocked" &&
      item.satisfaction !== "not_applicable"
    ) {
      failDecode(`${label}[${i}].satisfaction: invalid`);
    }
    if (typeof item.evidence !== "string") {
      failDecode(`${label}[${i}].evidence: invalid`);
    }
    if (typeof item.required !== "boolean") {
      failDecode(`${label}[${i}].required: invalid`);
    }
    out.push({
      requirement_ref: truncate(item.requirement_ref, 512),
      satisfaction: item.satisfaction,
      evidence: truncate(item.evidence, MAX_NOTES),
      required: item.required,
    });
  }
  return out;
}

function decodeCommandsAttempted(
  value: unknown,
  label: string,
): readonly ExecutorAttemptedCommand[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be an array`);
  }
  if (value.length > MAX_ENTRIES) {
    failDecode(`${label}: too many entries`);
  }
  const out: ExecutorAttemptedCommand[] = [];
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    assertObject(item, `${label}[${i}]`);
    // Allow (and strip) hostile required/output_ref — never authoritative.
    for (const key of Object.keys(item)) {
      if (
        key !== "command" &&
        key !== "status" &&
        key !== "exit_code" &&
        key !== "notes" &&
        key !== "required" &&
        key !== "output_ref"
      ) {
        failDecode(`${label}[${i}]: unknown field ${key}`);
      }
    }
    if (typeof item.command !== "string" || item.command.length === 0) {
      failDecode(`${label}[${i}].command: invalid`);
    }
    if (
      item.status !== "passed" &&
      item.status !== "failed" &&
      item.status !== "not_run"
    ) {
      failDecode(`${label}[${i}].status: invalid`);
    }
    if (
      !(
        item.exit_code === null ||
        (typeof item.exit_code === "number" && Number.isInteger(item.exit_code))
      )
    ) {
      failDecode(`${label}[${i}].exit_code: invalid`);
    }
    if (typeof item.notes !== "string") {
      failDecode(`${label}[${i}].notes: invalid`);
    }
    // Narrow status ↔ exit_code consistency for descriptive history only.
    if (item.status === "passed" && item.exit_code !== 0) {
      failDecode(
        `${label}[${i}]: status "passed" requires exit_code 0`,
      );
    }
    if (item.status === "failed" && item.exit_code === 0) {
      failDecode(
        `${label}[${i}]: status "failed" must not use exit_code 0`,
      );
    }
    if (item.status === "not_run" && item.exit_code !== null) {
      failDecode(
        `${label}[${i}]: status "not_run" requires exit_code null`,
      );
    }
    out.push({
      command: truncate(item.command, MAX_COMMAND),
      status: item.status,
      exit_code: item.exit_code,
      notes: truncate(item.notes, MAX_NOTES),
    });
  }
  return out;
}

function decodeGenerated(
  value: unknown,
  label: string,
): readonly ExecutorGeneratedArtifact[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be an array`);
  }
  if (value.length > MAX_ENTRIES) {
    failDecode(`${label}: too many entries`);
  }
  const out: ExecutorGeneratedArtifact[] = [];
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    assertObject(item, `${label}[${i}]`);
    // Reject the incompatible { path, description } shape explicitly.
    if ("description" in item) {
      failDecode(
        `${label}[${i}]: incompatible generated_artifacts shape (use action, not description)`,
      );
    }
    const keys = Object.keys(item);
    for (const key of keys) {
      if (
        key !== "path" &&
        key !== "action" &&
        key !== "generator_command" &&
        key !== "notes"
      ) {
        failDecode(`${label}[${i}]: unknown field ${key}`);
      }
    }
    if (!("path" in item) || !("action" in item)) {
      failDecode(`${label}[${i}]: path and action are required`);
    }
    if (typeof item.path !== "string" || item.path.length === 0) {
      failDecode(`${label}[${i}].path: invalid`);
    }
    if (
      item.action !== "unchanged" &&
      item.action !== "regenerated" &&
      item.action !== "not_applicable"
    ) {
      failDecode(`${label}[${i}].action: invalid`);
    }
    const entry: ExecutorGeneratedArtifact = {
      path: truncate(item.path, 1024),
      action: item.action,
    };
    if ("generator_command" in item && item.generator_command !== undefined) {
      if (typeof item.generator_command !== "string") {
        failDecode(`${label}[${i}].generator_command: invalid`);
      }
      entry.generator_command = truncate(item.generator_command, MAX_COMMAND);
    }
    if ("notes" in item && item.notes !== undefined) {
      if (typeof item.notes !== "string") {
        failDecode(`${label}[${i}].notes: invalid`);
      }
      entry.notes = truncate(item.notes, MAX_NOTES);
    }
    out.push(entry);
  }
  return out;
}

function decodeDeviations(
  value: unknown,
  label: string,
): readonly ExecutorDeviation[] {
  if (!Array.isArray(value)) {
    failDecode(`${label}: must be an array`);
  }
  if (value.length > MAX_ENTRIES) {
    failDecode(`${label}: too many entries`);
  }
  const out: ExecutorDeviation[] = [];
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    assertObject(item, `${label}[${i}]`);
    if (typeof item.description !== "string" || typeof item.justification !== "string") {
      failDecode(`${label}[${i}]: invalid`);
    }
    const entry: ExecutorDeviation = {
      description: truncate(item.description, MAX_NOTES),
      justification: truncate(item.justification, MAX_NOTES),
    };
    if ("rule_id" in item && item.rule_id !== undefined) {
      if (typeof item.rule_id !== "string") {
        failDecode(`${label}[${i}].rule_id: invalid`);
      }
      entry.rule_id = truncate(item.rule_id, 128);
    }
    out.push(entry);
  }
  return out;
}

function parseJsonObject(
  bytes: Uint8Array,
  label: string,
): Record<string, unknown> {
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
  assertObject(parsed, label);
  return parsed as Record<string, unknown>;
}

function truncate(text: string, max: number): string {
  return text.length <= max ? text : text.slice(0, max);
}
