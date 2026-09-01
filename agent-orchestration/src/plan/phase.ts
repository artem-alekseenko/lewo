/**
 * Trusted Speckit phase identity (TA028).
 *
 * Phase membership is frozen Task Plan Authority — extracted from the bound
 * source-plan heading `## Phase N: Title` at bind time. It is never inferred
 * from mutable HEAD, executor/reviewer output, or operator resume input.
 *
 * Canonical phaseKey form: `phase-{n}` where n is the source heading number
 * without leading zeros (e.g. `## Phase 12: …` → `phase-12`). The human
 * title is not part of identity (titles can collide or be edited).
 */

import { KEY_PATTERN } from "../pure/keys.js";
import { PLAN_MAX_PHASE_KEY_LENGTH, PLAN_MAX_PHASE_NUMBER } from "./bounds.js";
import { failPlan } from "./errors.js";

/** Compact trusted plan schema that includes per-task phaseKey. */
export const TASK_PLAN_SCHEMA_VERSION_V2 = "task-plan/v2" as const;

const PHASE_KEY_PREFIX = "phase-";

export type AtxHeadingLevel = 1 | 2 | 3 | 4 | 5 | 6;

/**
 * ATX opening hashes (1–6) followed by a space/tab or end of line.
 * Not a full CommonMark parser: setext headings and 7+ hashes are ignored.
 */
const ATX_HEADING_PREFIX = /^(#{1,6})(?:[ \t]|$)/;

/**
 * Candidate ATX H2 that looks like a Speckit phase heading. Broader than the
 * valid grammar (any casing of `phase`) so malformed attempts fail closed
 * instead of being ignored or inheriting the previous phase.
 */
export const PHASE_HEADING_CANDIDATE =
  /^## [Pp][Hh][Aa][Ss][Ee](?:$|[^A-Za-z])/;

/**
 * Valid source-plan phase heading:
 *   ## Phase {n}: {non-empty title}
 * n ∈ [1, 9999] with no leading zeros.
 */
export const PHASE_HEADING_VALID =
  /^## Phase ([1-9][0-9]{0,3}):[ \t]+(\S(?:.*\S)?)\s*$/;

function hasForbiddenControlChars(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

/**
 * Map a validated source heading number to the canonical trusted phaseKey.
 */
export function phaseKeyFromSourceNumber(phaseNumber: number): string {
  if (
    !Number.isInteger(phaseNumber) ||
    phaseNumber < 1 ||
    phaseNumber > PLAN_MAX_PHASE_NUMBER
  ) {
    failPlan("malformed_phase_identity", "phase number is out of bounds");
  }
  return `${PHASE_KEY_PREFIX}${phaseNumber}`;
}

/**
 * Pure grammar check for a trusted phaseKey. Returns the value when valid,
 * otherwise null. Callers fail closed with their own error type
 * (PlanAuthorityError vs DecodeError).
 */
export function inspectTrustedPhaseKey(value: unknown): string | null {
  if (typeof value !== "string") {
    return null;
  }
  if (value.length === 0 || value.length > PLAN_MAX_PHASE_KEY_LENGTH) {
    return null;
  }
  if (value.includes("\0") || hasForbiddenControlChars(value)) {
    return null;
  }
  if (value.includes("/") || value.includes("\\") || value.includes(":")) {
    return null;
  }
  if (!KEY_PATTERN.test(value)) {
    return null;
  }
  if (!value.startsWith(PHASE_KEY_PREFIX)) {
    return null;
  }
  const rest = value.slice(PHASE_KEY_PREFIX.length);
  if (!/^[1-9][0-9]{0,3}$/.test(rest)) {
    return null;
  }
  const n = Number(rest);
  if (n > PLAN_MAX_PHASE_NUMBER) {
    return null;
  }
  return value;
}

/**
 * Exact-decode a trusted phaseKey for plan-authority callers.
 */
export function decodeTrustedPhaseKey(
  value: unknown,
  label = "phaseKey",
): string {
  const decoded = inspectTrustedPhaseKey(value);
  if (decoded === null) {
    failPlan("malformed_phase_identity", `${label} failed exact phaseKey grammar`);
  }
  return decoded;
}

/**
 * Classify a line as an ATX heading. Returns null when the line is not ATX.
 */
export function classifyAtxHeadingLine(
  line: string,
): { readonly level: AtxHeadingLevel } | null {
  const match = ATX_HEADING_PREFIX.exec(line);
  if (!match) {
    return null;
  }
  const level = match[1]!.length;
  if (level < 1 || level > 6) {
    return null;
  }
  return { level: level as AtxHeadingLevel };
}

/**
 * Parse one markdown line as a Speckit phase heading.
 *
 * @returns canonical phaseKey, or null when the line is not a phase candidate.
 */
export function parseSpeckitPhaseHeadingLine(line: string): string | null {
  if (!PHASE_HEADING_CANDIDATE.test(line)) {
    return null;
  }
  if (hasForbiddenControlChars(line) || line.includes("\0")) {
    failPlan(
      "malformed_phase_identity",
      "phase heading contains control characters",
    );
  }
  const match = PHASE_HEADING_VALID.exec(line);
  if (!match) {
    failPlan(
      "malformed_phase_identity",
      "phase heading matched candidate form but failed exact grammar",
    );
  }
  const rawNumber = match[1]!;
  const title = match[2]!.trim();
  if (title.length === 0) {
    failPlan("malformed_phase_identity", "phase heading title must be non-empty");
  }
  if (hasForbiddenControlChars(title)) {
    failPlan(
      "malformed_phase_identity",
      "phase heading title contains control characters",
    );
  }
  const phaseNumber = Number(rawNumber);
  const phaseKey = phaseKeyFromSourceNumber(phaseNumber);
  return decodeTrustedPhaseKey(phaseKey, "phaseKey");
}

export function taskHasTrustedPhaseKey(
  task: { readonly phaseKey?: string },
): task is { readonly phaseKey: string } {
  return typeof task.phaseKey === "string";
}

/**
 * True when every compact task row carries frozen phaseKey (TA028-native).
 * False when none do (pre-TA028 replay / manually constructed v1 snapshots).
 * Mixed presence fails closed — never a best-effort diagnostic.
 */
export function trustedPlanHasPhaseAuthority(
  tasks: readonly { readonly phaseKey?: string }[],
): boolean {
  if (!Array.isArray(tasks) || tasks.length === 0) {
    failPlan("plan_parse_failed", "plan tasks must be a non-empty array");
  }
  let present = 0;
  for (const task of tasks) {
    if (taskHasTrustedPhaseKey(task)) {
      present += 1;
    }
  }
  if (present === 0) {
    return false;
  }
  if (present !== tasks.length) {
    failPlan(
      "ambiguous_phase_membership",
      "TrustedPlanSnapshot must not mix phase-aware and legacy task rows",
    );
  }
  return true;
}
