import { spawnSync } from "node:child_process";
import { failBoundary } from "../storage/errors.js";

/**
 * Trusted observational worktree change summary.
 * NOT TreeRevision authority — measureWorkspaceRevision remains authoritative.
 */
export interface WorkspaceChangeObservationV1 {
  schemaVersion: "executor-workspace-change/1";
  gitStatusShort: string;
  gitStatusShortTruncated: boolean;
  diffStat: string;
  diffStatTruncated: boolean;
}

const MAX_STATUS_CHARS = 32_768;
const MAX_DIFFSTAT_CHARS = 32_768;

export function observeWorkspaceChange(
  workspaceAbsPath: string,
): WorkspaceChangeObservationV1 {
  const status = runGitText(workspaceAbsPath, ["status", "--short"]);
  const diffStat = runGitText(workspaceAbsPath, [
    "diff",
    "--stat",
    "HEAD",
  ]);
  const statusBound = boundText(status, MAX_STATUS_CHARS);
  const diffBound = boundText(diffStat, MAX_DIFFSTAT_CHARS);
  return {
    schemaVersion: "executor-workspace-change/1",
    gitStatusShort: statusBound.text,
    gitStatusShortTruncated: statusBound.truncated,
    diffStat: diffBound.text,
    diffStatTruncated: diffBound.truncated,
  };
}

function runGitText(cwd: string, args: readonly string[]): string {
  const result = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 2 * 1024 * 1024,
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      LANG: process.env.LANG ?? "C",
      GIT_TERMINAL_PROMPT: "0",
    },
  });
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `executor git observe failed:${args[0] ?? "unknown"}`,
    );
  }
  return result.stdout ?? "";
}

function boundText(
  text: string,
  maxChars: number,
): { text: string; truncated: boolean } {
  if (text.length <= maxChars) {
    return { text, truncated: false };
  }
  return { text: text.slice(0, maxChars), truncated: true };
}
