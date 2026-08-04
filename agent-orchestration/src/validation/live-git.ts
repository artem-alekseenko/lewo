import { spawnSync } from "node:child_process";
import { failBoundary } from "../storage/errors.js";
import { parseChangedPathsFromPorcelainZ } from "./gates.js";

const MAX_PORCELAIN_BYTES = 1_048_576;
const MAX_CHANGED_PATHS = 10_000;

/**
 * Trusted changed-path set from live Git against the owned worktree.
 * Uses machine-safe `git status -z --porcelain`. Fail-closed on overflow.
 *
 * NOT TreeRevision authority — measureTrustedTreeRevision remains authoritative.
 */
export function listChangedPathsFromOwnedWorktree(worktreeAbs: string): {
  paths: readonly string[];
} {
  const result = spawnSync(
    "git",
    ["status", "-z", "--porcelain"],
    {
      cwd: worktreeAbs,
      encoding: "utf8",
      maxBuffer: MAX_PORCELAIN_BYTES + 1,
      env: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        LANG: process.env.LANG ?? "C",
        GIT_TERMINAL_PROMPT: "0",
      },
    },
  );
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "validation live git status -z failed",
    );
  }
  const stdout = result.stdout ?? "";
  if (Buffer.byteLength(stdout, "utf8") > MAX_PORCELAIN_BYTES) {
    failBoundary(
      "orchestration_invariant_failed",
      "validation live git status overflow",
    );
  }
  const parsed = parseChangedPathsFromPorcelainZ(stdout, {
    maxPaths: MAX_CHANGED_PATHS,
    maxBytes: MAX_PORCELAIN_BYTES,
  });
  if (parsed.overflow) {
    failBoundary(
      "orchestration_invariant_failed",
      "validation live git status path overflow",
    );
  }
  if (parsed.malformed === true) {
    failBoundary(
      "orchestration_invariant_failed",
      "validation live git status porcelain malformed/truncated",
    );
  }
  return { paths: parsed.paths };
}
