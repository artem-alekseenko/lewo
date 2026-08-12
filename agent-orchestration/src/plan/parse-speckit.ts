/**
 * Narrow Speckit tasks.md parser (TA015).
 *
 * Recognized task line grammar (single line):
 *
 * ```text
 * - [ ] T123 [P]? [USn]? <instruction…> (depends: none|Taaa[, Tbbb…]) …
 * - [x] T123 …
 * - [X] T123 …
 * ```
 *
 * Candidate detection is broader than the valid ID grammar so malformed
 * Speckit-looking rows fail closed instead of being silently ignored, but
 * excludes ordinary Title-Case checklist prose like `- [ ] Test …`
 * (see TASK_CANDIDATE). Digit-led tokens with trailing junk (`T001a`) are
 * candidates and fail closed.
 *
 * Error distinction (deterministic):
 * - `malformed_task_key` — candidate id token is not valid Speckit `T[0-9]{3,}`
 *   (or mapped taskKey fails KEY_PATTERN), including depends-list ids.
 * - `ambiguous_task_syntax` — id is valid Speckit shape but the remainder of
 *   the line fails the supported markers/depends grammar.
 *
 * - Checkbox `[ ]` / `[x]` / `[X]` is parsed then discarded from authority.
 * - `[P]` → parallelizable=true (ordering metadata only for v1 eligibility).
 * - `[USn]` → story marker (authoritative content).
 * - Exactly one `(depends: …)` marker required per task line.
 * - `depends: none` → empty dependsOn.
 * - Other Markdown (headings, tables, non-Speckit checklists) is ignored.
 */

import {
  PLAN_MAX_DEPENDS_PER_TASK,
  PLAN_MAX_INSTRUCTION_BYTES,
  PLAN_MAX_TASK_COUNT,
} from "./bounds.js";
import { failPlan } from "./errors.js";
import { mapSpeckitTaskIdToTaskKey } from "./task-key-map.js";
import type { CanonicalTaskDefinitionV1 } from "./types.js";

/**
 * Speckit-looking ID candidate (after checkbox). Separate from valid grammar
 * `T[0-9]{3,}`. Once a token is structurally task-ID-like, trailing malformed
 * characters must not make the row disappear.
 *
 * ```text
 *   T[0-9]\S*              # uppercase T + digit-led non-whitespace token
 *                          #   (T12, T001a, T12foo, T001@, T01A, …)
 *   | t[0-9]\S*            # lowercase t + digit-led non-whitespace token
 *   | T[-_]\S+             # uppercase T + ID-like separator form (T-001, T_001)
 *   | t[-_]\S+             # lowercase t + separator form
 *   | T[A-Z][0-9A-Z._-]*   # all-uppercase malformed-ID form (TABC); excludes Test
 * ```
 *
 * Ordinary Title-Case prose (`Test`, `Testing`, `Tomorrow`, `Write`, `Buy`)
 * is not a candidate.
 */
const TASK_CANDIDATE =
  /^- \[[ xX]\] (T[0-9]\S*|t[0-9]\S*|T[-_]\S+|t[-_]\S+|T[A-Z][0-9A-Z._-]*)(?:[ \t]|$)(.*)$/;

/**
 * Full recognized grammar after a valid Speckit id. Markers must appear in
 * order: id, optional [P], optional [USn], then instruction. Depends marker
 * extracted separately from the instruction.
 */
const TASK_LINE_AFTER_CHECKBOX =
  /^- \[[ xX]\] (T[0-9]{3,})( \[P\])?( \[US[0-9]+\])? (.+)$/;

const DEPENDS_MARKER = /\(depends:\s*([^)]*)\)/g;

/** Valid Speckit source id grammar (digits only, ≥3). */
const VALID_SPECKIT_TASK_ID = /^T[0-9]{3,}$/;

export interface ParsedSpeckitTask {
  readonly sourceTaskId: string;
  readonly taskKey: string;
  readonly parallelizable: boolean;
  readonly story: string | null;
  readonly instruction: string;
  /** Mapped dependency taskKeys in declaration order (Speckit ids lowercased). */
  readonly dependsOnSourceIds: readonly string[];
  readonly dependsOn: readonly string[];
  readonly ordinal: number;
  readonly canonical: CanonicalTaskDefinitionV1;
}

export interface ParseSpeckitTasksResult {
  readonly tasks: readonly ParsedSpeckitTask[];
}

export function parseSpeckitTasksMarkdown(markdown: string): ParseSpeckitTasksResult {
  if (typeof markdown !== "string") {
    failPlan("plan_parse_failed", "plan content must be UTF-8 text");
  }
  if (markdown.includes("\0")) {
    failPlan("plan_parse_failed", "plan content must not contain NUL");
  }

  const lines = markdown.split(/\r?\n/);
  const parsed: ParsedSpeckitTask[] = [];
  const seenKeys = new Set<string>();

  for (const line of lines) {
    const candidate = TASK_CANDIDATE.exec(line);
    if (!candidate) {
      continue;
    }

    const idToken = candidate[1]!;
    if (!VALID_SPECKIT_TASK_ID.test(idToken)) {
      failPlan(
        "malformed_task_key",
        "Speckit-looking task line has a malformed task id",
      );
    }

    const match = TASK_LINE_AFTER_CHECKBOX.exec(line);
    if (!match) {
      failPlan(
        "ambiguous_task_syntax",
        "Speckit task line prefix matched but full grammar failed",
      );
    }

    const sourceTaskId = match[1]!;
    const parallelizable = match[2] !== undefined;
    const storyRaw = match[3];
    const instruction = match[4]!.trimEnd();
    // storyRaw is " [US1]" when present — extract US1
    const storyId =
      storyRaw !== undefined
        ? storyRaw.trim().replace(/^\[/, "").replace(/\]$/, "")
        : null;

    // Reject leftover Speckit markers at the start of the instruction
    // (e.g. wrong order `[US1] [P]` → `[P]` would otherwise become prose).
    if (/^\[P\](?:\s|$)/.test(instruction) || /^\[US[0-9]+\](?:\s|$)/.test(instruction)) {
      failPlan(
        "ambiguous_task_syntax",
        "Speckit task markers are out of order or duplicated",
      );
    }

    // Instruction byte bound applies to the complete parsed instruction
    // string, including the required `(depends: …)` marker text.
    if (Buffer.byteLength(instruction, "utf8") > PLAN_MAX_INSTRUCTION_BYTES) {
      failPlan(
        "plan_bounds_exceeded",
        "task instruction exceeds maximum byte length",
      );
    }

    const dependsMatches = [...instruction.matchAll(DEPENDS_MARKER)];
    if (dependsMatches.length === 0) {
      failPlan(
        "ambiguous_task_syntax",
        "Speckit task line missing required (depends: …) marker",
      );
    }
    if (dependsMatches.length > 1) {
      failPlan(
        "ambiguous_task_syntax",
        "Speckit task line has multiple (depends: …) markers",
      );
    }
    const dependsBody = dependsMatches[0]![1]!.trim();
    let dependsOnSourceIds: string[];
    if (dependsBody === "none") {
      dependsOnSourceIds = [];
    } else if (dependsBody.length === 0) {
      failPlan("ambiguous_task_syntax", "empty depends list is not allowed");
    } else {
      dependsOnSourceIds = dependsBody.split(",").map((part) => part.trim());
      if (dependsOnSourceIds.some((id) => id.length === 0)) {
        failPlan("ambiguous_task_syntax", "depends list has empty entry");
      }
      if (dependsOnSourceIds.length > PLAN_MAX_DEPENDS_PER_TASK) {
        failPlan(
          "plan_bounds_exceeded",
          "dependsOn exceeds maximum entries per task",
        );
      }
    }

    const taskKey = mapSpeckitTaskIdToTaskKey(sourceTaskId);
    if (seenKeys.has(taskKey)) {
      failPlan("duplicate_task_key", "duplicate Speckit task id in plan");
    }
    seenKeys.add(taskKey);

    const dependsOn = dependsOnSourceIds.map((id) =>
      mapSpeckitTaskIdToTaskKey(id),
    );

    const ordinal = parsed.length;
    const canonical: CanonicalTaskDefinitionV1 = {
      schemaVersion: "task-definition/speckit-v1",
      taskKey,
      sourceTaskId,
      parallelizable,
      story: storyId,
      instruction,
      dependsOn,
    };

    parsed.push({
      sourceTaskId,
      taskKey,
      parallelizable,
      story: storyId,
      instruction,
      dependsOnSourceIds,
      dependsOn,
      ordinal,
      canonical,
    });

    if (parsed.length > PLAN_MAX_TASK_COUNT) {
      failPlan("plan_bounds_exceeded", "plan exceeds maximum task count");
    }
  }

  if (parsed.length === 0) {
    failPlan("plan_parse_failed", "plan contains no recognized Speckit tasks");
  }

  // Second pass: dependency existence + no self-deps + cycle detection.
  const keySet = new Set(parsed.map((t) => t.taskKey));
  for (const task of parsed) {
    for (const dep of task.dependsOn) {
      if (dep === task.taskKey) {
        failPlan("ambiguous_task_syntax", "task cannot depend on itself");
      }
      if (!keySet.has(dep)) {
        failPlan(
          "unknown_dependency",
          "dependsOn references a taskKey absent from the plan",
        );
      }
    }
  }
  assertNoDependencyCycles(parsed);

  return { tasks: parsed };
}

function assertNoDependencyCycles(tasks: readonly ParsedSpeckitTask[]): void {
  const byKey = new Map(tasks.map((t) => [t.taskKey, t] as const));
  const visiting = new Set<string>();
  const visited = new Set<string>();

  function visit(key: string): void {
    if (visited.has(key)) {
      return;
    }
    if (visiting.has(key)) {
      failPlan("dependency_cycle", "plan dependency graph contains a cycle");
    }
    visiting.add(key);
    const task = byKey.get(key);
    if (task === undefined) {
      failPlan("unknown_dependency", "dependency graph references missing task");
    }
    for (const dep of task.dependsOn) {
      visit(dep);
    }
    visiting.delete(key);
    visited.add(key);
  }

  for (const task of tasks) {
    visit(task.taskKey);
  }
}
