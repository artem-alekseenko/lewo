/**
 * Trusted completion-tracking projection for the LEWO product plan.
 *
 * It runs only inside the isolated task worktree. Its edits therefore become
 * durable only when the already validated/reviewed task snapshot is committed;
 * a failed or cancelled task loses the provisional markers during cleanup.
 * The executor never supplies a task id, path, or completion claim.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../storage/errors.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { parseSpeckitTasksMarkdown } from "../plan/parse-speckit.js";
import { digestTaskDefinitionV1 } from "../plan/canonicalize.js";
import { readPlanBlobAtRevision } from "../plan/git-plan-source.js";

const FEATURE = "specs/001-language-profile-onboarding";
const TASKS_DIR = `${FEATURE}/tasks`;
const BASELINE = `${FEATURE}/development-baseline.json`;
const COMPACT = `${FEATURE}/tasks.md`;
const MANIFEST = `${TASKS_DIR}/manifest.txt`;
const TASK_LINE = /^- \[([ x])\] (T\d{3})\b/m;
const TASK_LINE_GLOBAL = /^- \[([ x])\] (T\d{3})\b/gm;

interface BaselineSource {
  schemaVersion: "development-completion-baseline/1";
  completedSourceTaskIds: string[];
}

function fail(message: string): never {
  failBoundary("orchestration_invariant_failed", `completion tracking: ${message}`);
}

function readUtf8(root: string, relative: string): string {
  try {
    return fs.readFileSync(path.join(root, relative), "utf8");
  } catch {
    fail(`cannot read ${relative}`);
  }
}

function writeUtf8(root: string, relative: string, content: string): void {
  try {
    fs.writeFileSync(path.join(root, relative), content, "utf8");
  } catch {
    fail(`cannot write ${relative}`);
  }
}

function manifestFragments(root: string): string[] {
  const lines = readUtf8(root, MANIFEST)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0 && !line.startsWith("#"));
  if (lines.length === 0 || lines.some((line) => line.startsWith("/") || line.includes(".."))) {
    fail("task manifest is empty or unsafe");
  }
  return lines.map((line) => `${TASKS_DIR}/${line}`);
}

function parseBaseline(root: string, relative = BASELINE): BaselineSource {
  let raw: unknown;
  try {
    raw = JSON.parse(readUtf8(root, relative));
  } catch {
    fail("baseline is not valid JSON");
  }
  const candidate = raw as Record<string, unknown>;
  const rawIds = candidate?.completedSourceTaskIds;
  if (
    raw === null ||
    typeof raw !== "object" ||
    candidate.schemaVersion !== "development-completion-baseline/1" ||
    !Array.isArray(rawIds) ||
    !rawIds.every((id: unknown) => typeof id === "string" && /^T\d{3,}$/.test(id))
  ) {
    fail("baseline schema is invalid");
  }
  const completedSourceTaskIds = [
    ...(rawIds as string[]),
  ];
  if (new Set(completedSourceTaskIds).size !== completedSourceTaskIds.length) {
    fail("baseline contains duplicate task ids");
  }
  return { schemaVersion: "development-completion-baseline/1", completedSourceTaskIds };
}

function sourceTaskId(taskKey: string): string {
  if (!/^t\d{3}$/.test(taskKey)) fail("taskKey is malformed");
  return `T${taskKey.slice(1)}`;
}

function updateCompactStatus(root: string, fragments: readonly string[]): void {
  const rows: Array<{ id: string; complete: boolean; phase: number | null }> = [];
  for (const fragment of fragments) {
    const body = readUtf8(root, fragment);
    const phase = /^specs\/001-language-profile-onboarding\/tasks\/phase-(\d+)-/.exec(fragment);
    for (const match of body.matchAll(TASK_LINE_GLOBAL)) {
      rows.push({ id: match[2]!, complete: match[1] === "x", phase: phase === null ? null : Number(phase[1]) });
    }
  }
  if (rows.length === 0 || new Set(rows.map((row) => row.id)).size !== rows.length) {
    fail("task fragments have missing or duplicate task ids");
  }
  const completed = rows.filter((row) => row.complete).length;
  const next = rows.find((row) => !row.complete)?.id ?? "none";
  const phases = [...new Set(rows.map((row) => row.phase).filter((phase): phase is number => phase !== null))].sort((a, b) => a - b);
  const completedPhases: number[] = [];
  for (const phase of phases) {
    if (rows.filter((row) => row.phase === phase).every((row) => row.complete)) completedPhases.push(phase);
    else break;
  }
  const completedPhaseLabel = completedPhases.length === 0
    ? "none"
    : completedPhases.length === 1
      ? String(completedPhases[0])
      : `${completedPhases[0]}–${completedPhases.at(-1)}`;
  const activePhase = rows.find((row) => !row.complete)?.phase;

  let compact = readUtf8(root, COMPACT);
  const replacements: ReadonlyArray<[string, string]> = [
    ["Completed phases", completedPhaseLabel],
    ["Completed tasks", `${completed} / ${rows.length}`],
    ["Active phase", activePhase === undefined ? "none" : String(activePhase)],
    ["Next incomplete task", next],
  ];
  for (const [label, value] of replacements) {
    const pattern = new RegExp(`(\\| ${label.replace(/[.*+?^${}()|[\\]\\]/g, "\\$&")} \\| )[^|]+( \\|)`);
    if (!pattern.test(compact)) fail(`compact status row missing: ${label}`);
    compact = compact.replace(pattern, `$1${value}$2`);
  }
  writeUtf8(root, COMPACT, compact);
}

function runTaskTool(root: string, args: readonly string[]): void {
  const result = spawnSync("python3", args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 4 * 1024 * 1024,
  });
  if (result.error !== undefined || result.status !== 0) {
    const reason =
      result.error !== undefined
        ? result.error.message
        : `exit status ${String(result.status)}`;
    fail(`task tooling failed: ${args.at(-1) ?? "unknown"} (${reason})`);
  }
}

/** Apply the deterministic, current-task-only tracking projection. */
export function synchronizeTrustedTaskCompletionTracking(input: {
  repositoryKey: string;
  worktreeAbs: string;
  taskKey: string;
  repositoryRoot?: string;
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
}): void {
  if (input.repositoryKey !== "lewo") return;
  const authority = input.taskDefinitionAuthority;
  if (authority !== undefined) {
    if (authority.sourceRepositoryKey !== input.repositoryKey || authority.taskKey !== input.taskKey ||
        input.repositoryRoot === undefined) fail("authority identity mismatch");
    const repositoryRoot = input.repositoryRoot;
    const proven = resolveExactTaskDefinitionFromAuthority(authority, {
      resolveRepositoryRoot: (key) => {
        if (key !== input.repositoryKey) fail("repository mismatch");
        return repositoryRoot;
      },
    });
    if (authority.sourcePlanLocator !== `${FEATURE}/tasks.generated.md`) {
      synchronizeSingleFileFeature(input.worktreeAbs, repositoryRoot, authority, proven.canonical.sourceTaskId);
      return;
    }
  }
  // Legacy activity histories without authority keep their original projection.
  // New campaigns supply Git-proven authority and can never fall through here
  // for another feature, even when task numbers are identical.
  const taskId = sourceTaskId(input.taskKey);
  const fragments = manifestFragments(input.worktreeAbs);
  const baseline = parseBaseline(input.worktreeAbs);
  const baselineSet = new Set(baseline.completedSourceTaskIds);
  let found: { relative: string; body: string; checked: boolean } | null = null;
  for (const relative of fragments) {
    const body = readUtf8(input.worktreeAbs, relative);
    const matches = [...body.matchAll(TASK_LINE_GLOBAL)].filter((match) => match[2] === taskId);
    if (matches.length > 1 || (matches.length === 1 && found !== null)) fail(`task ${taskId} is ambiguous`);
    if (matches.length === 1) found = { relative, body, checked: matches[0]![1] === "x" };
    for (const match of body.matchAll(TASK_LINE_GLOBAL)) {
      if (
        match[2] !== taskId &&
        (match[1] === "x") !== baselineSet.has(match[2]!)
      ) {
        fail(`baseline and checkbox disagree for ${match[2]}`);
      }
    }
  }
  if (found === null) fail(`task ${taskId} is absent from task fragments`);

  const baselineContains = baseline.completedSourceTaskIds.includes(taskId);
  if (found.checked && baselineContains) {
    return; // Activity retry/recovery after a successful prior projection.
  }

  if (!found.checked) {
    const exact = new RegExp(`^- \\[ \\] ${taskId}\\b`, "m");
    const updated = found.body.replace(exact, `- [x] ${taskId}`);
    if (updated === found.body) fail(`task ${taskId} checkbox could not be updated`);
    writeUtf8(input.worktreeAbs, found.relative, updated);
  }
  if (!baselineContains) {
    baseline.completedSourceTaskIds.push(taskId);
    writeUtf8(input.worktreeAbs, BASELINE, `${JSON.stringify(baseline, null, 2)}\n`);
  }
  updateCompactStatus(input.worktreeAbs, fragments);
  runTaskTool(input.worktreeAbs, ["scripts/tasks/generate-language-profile-onboarding-tasks.py"]);
  runTaskTool(input.worktreeAbs, ["scripts/tasks/generate-language-profile-onboarding-tasks.py", "--check"]);
  runTaskTool(input.worktreeAbs, ["scripts/tasks/verify-language-profile-onboarding-tasks.py"]);
}

function assertRegularTrackingPath(root: string, relative: string): void {
  let current = root;
  const segments = relative.split("/");
  for (let i = 0; i < segments.length; i++) {
    current = path.join(current, segments[i]!);
    const stat = fs.lstatSync(current);
    if (stat.isSymbolicLink() || (i === segments.length - 1 ? !stat.isFile() : !stat.isDirectory())) {
      fail("tracking path must not traverse symlinks or non-regular files");
    }
  }
}

/** Single-file Speckit features: no legacy generator, manifest or status table. */
function synchronizeSingleFileFeature(
  root: string, repositoryRoot: string, authority: TrustedTaskExecutionAuthority, taskId: string,
): void {
  const locator = authority.sourcePlanLocator;
  if (!/^specs\/[0-9]{3,}-[a-z0-9]+(?:-[a-z0-9]+)*\/tasks\.md$/.test(locator) ||
      locator.startsWith(`${FEATURE}/`)) fail("unsupported feature tracking source");
  const baselinePath = `${path.posix.dirname(locator)}/development-baseline.json`;
  assertRegularTrackingPath(root, locator);
  assertRegularTrackingPath(root, baselinePath);
  const body = readUtf8(root, locator);
  const frozen = parseSpeckitTasksMarkdown(readPlanBlobAtRevision({
    repositoryRoot, planSourceRevision: authority.planSourceRevision, sourcePlanLocator: locator,
  })).tasks;
  const current = parseSpeckitTasksMarkdown(body).tasks;
  if (current.length !== frozen.length || current.some((task, i) =>
    digestTaskDefinitionV1(task.canonical) !== digestTaskDefinitionV1(frozen[i]!.canonical))) {
    fail("task definitions differ from frozen plan");
  }
  const baseline = parseBaseline(root, baselinePath);
  const ids = new Set(current.map((task) => task.sourceTaskId));
  if (baseline.completedSourceTaskIds.some((id) => !ids.has(id))) fail("baseline task absent from feature");
  const marks = [...body.matchAll(/^- \[([ xX])\] (T\d{3,})\b/gm)];
  const completed = new Set(baseline.completedSourceTaskIds);
  for (const mark of marks) {
    if (mark[2] !== taskId && (mark[1] !== " ") !== completed.has(mark[2]!)) {
      fail("feature baseline and checkbox disagree");
    }
  }
  const exact = new RegExp(`^- \\[[ xX]\\] ${taskId}\\b`, "m");
  if (!exact.test(body)) fail("current task absent from feature");
  const updated = body.replace(exact, `- [x] ${taskId}`);
  // Both changes remain provisional inside the isolated worktree. Retries repair
  // either half; only reviewed commit settlement makes the projection durable.
  if (updated !== body) writeUtf8(root, locator, updated);
  if (!completed.has(taskId)) {
    baseline.completedSourceTaskIds.push(taskId);
    writeUtf8(root, baselinePath, `${JSON.stringify(baseline, null, 2)}\n`);
  }
}
