/**
 * Trusted completion-tracking projection for the LEWO product plan.
 *
 * It runs only inside the isolated task worktree. Its edits therefore become
 * durable only when the already validated/reviewed task snapshot is committed;
 * a failed or cancelled task loses the provisional markers during cleanup.
 * The executor never supplies a task id, path, or completion claim.
 */

import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../storage/errors.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { parseSpeckitTasksMarkdown } from "../plan/parse-speckit.js";
import { digestTaskDefinitionV1 } from "../plan/canonicalize.js";
import { readPlanBlobAtRevision } from "../plan/git-plan-source.js";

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

function parseBaseline(root: string, relative: string): BaselineSource {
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
  const repositoryRoot = input.repositoryRoot;
  if (authority === undefined || repositoryRoot === undefined ||
      authority.sourceRepositoryKey !== input.repositoryKey || authority.taskKey !== input.taskKey) {
    fail("authority identity mismatch");
  }
  const proven = resolveExactTaskDefinitionFromAuthority(authority, {
    resolveRepositoryRoot: (key) => {
      if (key !== input.repositoryKey) fail("repository mismatch");
      return repositoryRoot;
    },
  });
  synchronizeSingleFileFeature(input.worktreeAbs, repositoryRoot, authority, proven.canonical.sourceTaskId);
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

function synchronizeSingleFileFeature(
  root: string, repositoryRoot: string, authority: TrustedTaskExecutionAuthority, taskId: string,
): void {
  const locator = authority.sourcePlanLocator;
  if (!/^specs\/[0-9]{3,}-[a-z0-9]+(?:-[a-z0-9]+)*\/tasks\.md$/.test(locator)) fail("unsupported feature tracking source");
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
