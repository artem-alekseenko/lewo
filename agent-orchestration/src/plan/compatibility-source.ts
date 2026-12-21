import type { ParsedSpeckitTask } from "./parse-speckit.js";
import { classifyAtxHeadingLine, PHASE_HEADING_CANDIDATE, phaseKeyFromSourceNumber } from "./phase.js";

export interface Location {
  line?: number;
  task?: string;
  dependency?: string;
  validation?: string;
}
export type Report = (code: string, message: string, location: Location) => void;

// A suspicion test only. Even an invalid checkbox or a different bullet can
// hide a row. Acceptance requires reconstructing the authoritative row below.
const checklist = /^(?:[-*+•]|\d+[.)])?\s*\[[^\]]*\]\s*(\S*)/;
const suspect = /^(?:[Tt](?:[\d_-]|$)|T[A-Z][A-Z0-9_.-]*$)/;
const reserved = /\(\s*(?:depends|validation|scope)\s*(?:[:=)]|$)/i;
const declaration = /\(\s*([\w.-]+)\s*:(?!\/\/)/;

// Only inspect the start left over after the parser has consumed valid
// markers. Keep links and ordinary bracketed text available for prose.
function leftoverMarker(instruction: string): boolean {
  if (!instruction.startsWith("[")) return false;
  const end = instruction.indexOf("]");
  if (end < 0) return /^\[\s*(?:p|us[-_]?\d+)\s/i.test(instruction);
  const rest = instruction.slice(end + 1);
  if (rest.startsWith("(")) return false;
  const label = instruction.slice(1, end).trim();
  const compact = label.replace(/\s/g, "");
  if (rest.startsWith("[") && !/^\[(?:P|US\d+)\]/i.test(rest)) return false;
  return /^p$/i.test(label) || /^US\S*$/.test(label) || /^us(?:[-_]?\d+)?$/i.test(compact);
}

// The authority alone assigns phases. Flag visual boundaries it may skip,
// including missing or noncanonical whitespace after the H2 hashes.
function ambiguousBoundary(text: string, displaced: boolean): boolean {
  const heading = classifyAtxHeadingLine(text);
  if (displaced && heading && heading.level <= 2) return true;
  return /^##\s*phase(?:$|[^a-z])/i.test(text) && !PHASE_HEADING_CANDIDATE.test(text);
}

export function inspectSource(text: string, tasks: readonly ParsedSpeckitTask[] | undefined, report: Report) {
  const lines = new Map<string, number>();
  let fence = "";
  let comment = false;
  let previousRow = false;
  let ordinal = 0;
  let line = 0;
  for (const raw of text.split(/\r?\n/)) {
    line++;
    const trimmed = raw.trimStart();
    const marker = /^(`{3,}|~{3,})/.exec(trimmed)?.[1];
    if (marker && !comment) {
      if (!fence) fence = marker;
      else if (marker.startsWith(fence) && !trimmed.slice(marker.length).trim()) fence = "";
    }
    const heading = trimmed.replace(/^(?:>\s*)+/, "");
    const displaced = heading !== raw || comment || Boolean(fence);
    const hidden = comment || raw.includes("<!--");
    if (!fence) {
      for (const token of raw.matchAll(/<!--|-->/g)) comment = token[0] === "<!--";
    }
    const inline = raw.indexOf("<!--");
    const candidate = inline >= 0 && !checklist.test(trimmed) ? raw.slice(inline) : trimmed;
    const body = candidate.replace(/^(?:(?:>|<!--)\s*)+/, "");
    const context = hidden || fence || body !== trimmed;
    if (ambiguousBoundary(heading, displaced) || (inline >= 0 && ambiguousBoundary(body, true))) {
      report("ambiguous_phase_boundary", "Use a column-one H1 or H2 outside presentation contexts", { line });
    }
    const token = checklist.exec(body)?.[1] ??
      (/^(?:[-*+•]|\d+[.)])\s+([Tt]\d\S*)/.exec(body)?.[1]);
    if (token === undefined || !(suspect.test(token) || reserved.test(body))) {
      if (previousRow && (reserved.test(body) || declaration.test(body))) {
        report("continuation_metadata", "Keep declarations on the task line", { line });
      }
      if (trimmed && !/^\s/.test(raw)) previousRow = false;
      continue;
    }
    previousRow = true;
    const at = { line, task: token.slice(0, 64) };
    if (context) report("ambiguous_task_context", "Task in a presentation context", at);
    const task = tasks?.[ordinal];
    if (task && task.sourceTaskId === token) {
      const prefix = [token, task.parallelizable && "[P]", task.story && `[${task.story}]`]
        .filter(Boolean).join(" ");
      const normalized = raw.trimEnd().replace(/^- \[[xX]\] /, "- [ ] ");
      if (normalized === `- [ ] ${prefix} ${task.instruction}` && task.ordinal === ordinal) {
        lines.set(token, line);
        ordinal++;
        if (/^(?:\s|T\d{3,}\s)/i.test(task.instruction) || leftoverMarker(task.instruction)) {
          report("invalid_task_row_representation", "Check prefix spacing, identity and markers", at);
        }
        continue;
      }
    }
    if (tasks) report("ignored_task_row", "No corresponding parsed task in document order", at);
    if (!/^- \[[ xX]\] T\d{3,} \S/.test(raw)) {
      report("invalid_task_row_representation", "Use a column-one task with single prefix spaces", at);
    }
  }
  if (tasks && ordinal !== tasks.length) {
    report("invalid_task_row_representation", "Unmatched parsed tasks", {});
  }
  return lines;
}

function inspectMetadata(text: string, at: Location, report: Report) {
  const suffix = / \(depends: ([^()]+)\) \(validation: ([^()]+)\)$/.exec(text);
  const prose = suffix ? text.slice(0, suffix.index) : text;
  // A closed but empty body also fails ordinary admission. A present
  // declaration cannot supply its own instruction.
  // Inspect openers independently of complete declarations, also in inline code.
  let malformed = !suffix || !prose.trim();
  for (const match of prose.matchAll(new RegExp(declaration, "g"))) {
    const key = match[1]!.toLowerCase();
    if (key === "scope") report("forbidden_scope_metadata", "Remove scope declarations", at);
    else if (key !== "depends" && key !== "validation") {
      report("unsupported_metadata", "Only depends and validation are supported", at);
    }
    malformed = true;
  }
  if (!/\(validation:/.test(text)) report("missing_validation", "Declare explicit validation", at);
  let depth = 0;
  for (const char of prose) {
    if (char === "(") depth++;
    if (char === ")" && depth > 0) depth--;
  }
  if (malformed || depth || reserved.test(prose)) {
    report("malformed_metadata", "End the instruction with (depends: …) (validation: …) exactly once", at);
  }
  // Entry count, empties, parameter grammar and resolution belong to admission.
  const seen = new Set<string>();
  for (const entry of suffix?.[2]?.split(";") ?? []) {
    const validation = entry.trim();
    if (seen.has(validation)) {
      report("duplicate_validation", "Repeated validation identity", { ...at, validation: validation.slice(0, 160) });
    }
    seen.add(validation);
  }
}

export function inspectStructure(tasks: readonly ParsedSpeckitTask[], lines: Map<string, number>, report: Report) {
  const byKey = new Map(tasks.map(task => [task.taskKey, task]));
  let phase = "";
  let populated = 0;
  for (const task of tasks) {
    const line = lines.get(task.sourceTaskId);
    const at = { task: task.sourceTaskId, ...(line === undefined ? {} : { line }) };
    if (phase !== task.phaseKey) {
      phase = task.phaseKey;
      if (phase !== phaseKeyFromSourceNumber(++populated)) {
        report("invalid_phase_order", "Number populated phases consecutively from 1", at);
      }
    }
    inspectMetadata(task.instruction, at, report);
    const seen = new Set<string>();
    for (const key of task.dependsOn) {
      const target = byKey.get(key)!;
      const ref = { ...at, dependency: target.sourceTaskId };
      if (seen.has(key)) report("duplicate_dependency", "Repeated prerequisite", ref);
      else if (target.ordinal > task.ordinal) {
        if (target.phaseKey === phase) {
          report("forward_same_phase_dependency", "Prefer listing the prerequisite first", ref);
        } else {
          report("forward_cross_phase_dependency", "Prerequisite appears in a later phase", ref);
        }
      }
      seen.add(key);
    }
  }
}
