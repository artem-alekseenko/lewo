/**
 * Operator watch helpers: compact campaign progress lines, reviewer summaries
 * and export of a stopped task's continuation snapshot into a Git branch.
 * Read-only towards Temporal; the only write is a new `wip/…` branch.
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

export interface WatchSnapshot {
  readonly campaignStage: string;
  readonly activeTaskKey: string | null;
  readonly completedCount: number;
  readonly pauseReason: string | null;
  readonly taskStage: string | null;
  readonly correctionAttempts: number | null;
  readonly reviewAttempt: number | null;
}

export function runTaskWorkflowIdFor(
  campaignWorkflowId: string,
  taskKey: string,
): string {
  return `${campaignWorkflowId.replace(":development:", ":development-task:")}:${taskKey}`;
}

export function formatWatchLine(s: WatchSnapshot, now: Date = new Date()): string {
  const time = now.toTimeString().slice(0, 8);
  const parts = [`${time} ${s.campaignStage}`];
  if (s.activeTaskKey !== null) {
    parts.push(`task=${s.activeTaskKey}`);
  }
  if (s.taskStage !== null) {
    parts.push(`stage=${s.taskStage}`);
  }
  if (s.reviewAttempt !== null && s.correctionAttempts !== null) {
    parts.push(`review#${s.reviewAttempt + 1} corrections=${s.correctionAttempts}`);
  }
  parts.push(`accepted=${s.completedCount}`);
  if (s.pauseReason !== null) {
    parts.push(`pause=${s.pauseReason}`);
  }
  return parts.join(" ");
}

export function watchKey(s: WatchSnapshot): string {
  return JSON.stringify(s);
}

/** One-paragraph summary of a stored review-result document. */
export function summarizeReviewResult(bytes: Uint8Array): string {
  const review = JSON.parse(Buffer.from(bytes).toString("utf8")) as {
    task_id?: unknown;
    verdict?: unknown;
    summary?: unknown;
    findings?: unknown;
  };
  const lines = [`review ${String(review.task_id)}: ${String(review.verdict)} — ${String(review.summary)}`];
  if (Array.isArray(review.findings)) {
    for (const raw of review.findings) {
      if (raw === null || typeof raw !== "object") {
        continue;
      }
      const f = raw as Record<string, unknown>;
      const problem = typeof f.problem === "string" ? f.problem : "";
      lines.push(
        `  ${String(f.id)} ${String(f.severity)}${f.blocking === true ? " BLOCKING" : ""} ${String(f.file ?? "")}: ${problem.slice(0, 300)}`,
      );
    }
  }
  return lines.join("\n");
}

/**
 * Markdown follow-up entry for an accepted review that still carries
 * non-blocking findings or residual risks; null when there is nothing to keep.
 */
export function followUpEntry(bytes: Uint8Array): string | null {
  const review = JSON.parse(Buffer.from(bytes).toString("utf8")) as {
    task_id?: unknown;
    verdict?: unknown;
    findings?: unknown;
    residual_risks?: unknown;
  };
  if (review.verdict !== "accepted") {
    return null;
  }
  const items: string[] = [];
  if (Array.isArray(review.findings)) {
    for (const raw of review.findings) {
      if (raw !== null && typeof raw === "object") {
        const f = raw as Record<string, unknown>;
        items.push(`- [${String(f.severity)}] ${String(f.file ?? "")}: ${String(f.problem)} Fix: ${String(f.required_fix)}`);
      }
    }
  }
  if (Array.isArray(review.residual_risks)) {
    for (const raw of review.residual_risks) {
      if (raw !== null && typeof raw === "object") {
        const r = raw as Record<string, unknown>;
        items.push(`- [risk ${String(r.severity)}] ${String(r.description)}`);
      }
    }
  }
  if (items.length === 0) {
    return null;
  }
  return [`## ${String(review.task_id)}`, "", ...items, ""].join("\n");
}

/** Review artifacts written after `sinceMs`, oldest first. */
export function listNewReviewArtifacts(
  storageRoot: string,
  sinceMs: number,
): { path: string; mtimeMs: number }[] {
  const runsRoot = path.join(storageRoot, "cap", "artifacts", "reviewer", "runs");
  if (!fs.existsSync(runsRoot)) {
    return [];
  }
  const out: { path: string; mtimeMs: number }[] = [];
  for (const scope of fs.readdirSync(runsRoot)) {
    const dir = path.join(runsRoot, scope, "artifacts");
    if (!fs.existsSync(dir)) {
      continue;
    }
    for (const name of fs.readdirSync(dir)) {
      const file = path.join(dir, name);
      const stat = fs.statSync(file);
      if (stat.isFile() && stat.mtimeMs > sinceMs) {
        out.push({ path: file, mtimeMs: stat.mtimeMs });
      }
    }
  }
  return out.sort((a, b) => a.mtimeMs - b.mtimeMs);
}

/** Feature directory of a bound plan, whatever branch is checked out now. */
export function featureOfPlan(sourcePlanLocator: string): string {
  const feature = /^specs\/([^/]+)\/[^/]+$/.exec(sourcePlanLocator)?.[1];
  if (feature === undefined) {
    throw new Error(`plan is not in a feature directory: ${sourcePlanLocator}`);
  }
  return feature;
}

export function wipBranchName(feature: string, taskKey: string, scopeKey: string): string {
  return `wip/${feature}/${taskKey}-${scopeKey.slice(0, 8).toLowerCase()}`;
}

/**
 * Materialize a continuation snapshot (tar of the full tree) as one commit on
 * `branch` over `baseRevision`, verifying the resulting tree id.
 */
export function exportSnapshotToBranch(input: {
  repositoryRoot: string;
  snapshotTarPath: string;
  baseRevision: string;
  expectedTreeRevision: string;
  branch: string;
  message: string;
}): void {
  const git = (cwd: string, args: string[]): string =>
    execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
  const exists = execFileSync(
    "git",
    ["branch", "--list", input.branch],
    { cwd: input.repositoryRoot, encoding: "utf8" },
  ).trim();
  if (exists.length > 0) {
    return;
  }
  const worktree = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-wip-"));
  fs.rmSync(worktree, { recursive: true, force: true });
  git(input.repositoryRoot, ["worktree", "add", "-q", "--detach", worktree, input.baseRevision]);
  try {
    for (const tracked of git(worktree, ["ls-files", "-z"]).split("\0")) {
      if (tracked.length > 0) {
        fs.rmSync(path.join(worktree, tracked), { force: true });
      }
    }
    execFileSync("tar", ["-xf", input.snapshotTarPath], { cwd: worktree });
    git(worktree, ["add", "-A"]);
    const tree = git(worktree, ["write-tree"]);
    if (tree !== input.expectedTreeRevision) {
      throw new Error(`snapshot tree ${tree} != expected ${input.expectedTreeRevision}`);
    }
    git(worktree, [
      "-c", "user.name=LEWO Local Agent",
      "-c", "user.email=agent@lewo.local",
      "commit", "-q", "--allow-empty", "-m", input.message,
    ]);
    git(worktree, ["branch", input.branch, "HEAD"]);
  } finally {
    git(input.repositoryRoot, ["worktree", "remove", "--force", worktree]);
  }
}
