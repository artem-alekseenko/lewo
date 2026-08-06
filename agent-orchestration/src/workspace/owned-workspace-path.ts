import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { failBoundary, type LookupResult } from "../storage/errors.js";
import { runRootSegments } from "../storage/layout.js";
import {
  assertSafePathSegment,
  isInsideRoot,
} from "../storage/safe-path.js";
import {
  assertOwnedDetachedWorktree,
  assertWorktreeOwnedByConfiguredRepository,
} from "./git-workspace.js";

/** Current single-workspace TA007 slot segments under the run root. */
export const DETERMINISTIC_WORKTREE_SEGMENTS = ["workspaces", "wt0"] as const;

/**
 * ExecutionScopeKey filesystem isolation for the canonical workspace slot.
 *
 * For scope S, any usable workspace path must satisfy:
 * 1. lexical identity = runs/<S>/workspaces/wt0
 * 2. leaf wt0 is a real directory (not a symbolic link)
 * 3. resolved location ∈ runs/<S>/
 * 4. optional Git ownership by the configured repository
 *
 * Generic storage `lookupContainedPath` only proves containment under
 * the workspaces capability root; this helper imposes the stronger per-scope boundary.
 */
export function lexicalDeterministicWorkspacePath(input: {
  workspacesRoot: string;
  executionScopeKey: ExecutionScopeKey;
}): string {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const storageReal = realpathOrFail(input.workspacesRoot, "workspaces root unavailable");
  for (const segment of [...runRootSegments(scope), ...DETERMINISTIC_WORKTREE_SEGMENTS]) {
    assertSafePathSegment(segment, "path");
  }
  const lexical = path.resolve(
    storageReal,
    ...runRootSegments(scope),
    ...DETERMINISTIC_WORKTREE_SEGMENTS,
  );
  if (!isInsideRoot(lexical, storageReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path escapes storage root",
    );
  }
  return lexical;
}

/**
 * Narrow lookup of the owned workspace directory for the current scope.
 * - true absence → missing
 * - leaf symlink / cross-scope resolve / unsafe → fail closed (never "missing")
 */
export function lookupOwnedWorkspacePath(input: {
  workspacesRoot: string;
  executionScopeKey: ExecutionScopeKey;
}): LookupResult<string> {
  const proved = proveScopeWorkspaceLocation(input);
  if (proved.kind === "missing") {
    return { kind: "missing" };
  }
  return { kind: "found", value: proved.resolvedAbs };
}

/**
 * Resolve the owned workspace directory (must exist) for scope S.
 */
export function resolveOwnedWorkspacePath(input: {
  workspacesRoot: string;
  executionScopeKey: ExecutionScopeKey;
  repositoryRoot?: string;
  expectedHeadCommit?: string;
}): string {
  const proved = proveScopeWorkspaceLocation(input);
  if (proved.kind === "missing") {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace worktree path missing",
    );
  }
  if (input.repositoryRoot !== undefined) {
    if (input.expectedHeadCommit !== undefined) {
      assertOwnedDetachedWorktree({
        repositoryRoot: input.repositoryRoot,
        worktreePath: proved.resolvedAbs,
        expectedHeadCommit: input.expectedHeadCommit,
      });
    } else {
      assertWorktreeOwnedByConfiguredRepository({
        repositoryRoot: input.repositoryRoot,
        worktreePath: proved.resolvedAbs,
      });
    }
  }
  return proved.resolvedAbs;
}

function proveScopeWorkspaceLocation(input: {
  workspacesRoot: string;
  executionScopeKey: ExecutionScopeKey;
}):
  | { kind: "found"; lexicalAbs: string; resolvedAbs: string }
  | { kind: "missing" } {
  const scope = decodeExecutionScopeKey(input.executionScopeKey);
  const storageReal = realpathOrFail(input.workspacesRoot, "workspaces root unavailable");
  for (const segment of [...runRootSegments(scope), ...DETERMINISTIC_WORKTREE_SEGMENTS]) {
    assertSafePathSegment(segment, "path");
  }

  const runLexical = path.resolve(storageReal, ...runRootSegments(scope));
  if (!isInsideRoot(runLexical, storageReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "run root escapes storage root",
    );
  }

  // runs/<S> must be a real directory — not a symlink to another scope.
  const runLst = lstatOrMissing(runLexical);
  if (runLst.kind === "missing") {
    return { kind: "missing" };
  }
  assertRealDirectoryNotSymlink(runLexical, runLst.stats);
  const runReal = realpathOrFail(runLexical, "run root unavailable");
  if (!isInsideRoot(runReal, storageReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "run root escapes storage root",
    );
  }

  const workspacesLexical = path.join(runReal, DETERMINISTIC_WORKTREE_SEGMENTS[0]!);
  const workspacesLst = lstatOrMissing(workspacesLexical);
  if (workspacesLst.kind === "missing") {
    return { kind: "missing" };
  }
  assertRealDirectoryNotSymlink(workspacesLexical, workspacesLst.stats);
  const workspacesReal = realpathOrFail(
    workspacesLexical,
    "workspace parent unavailable",
  );
  if (!isInsideRoot(workspacesReal, runReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path escapes run root",
    );
  }

  const wt0Lexical = path.join(workspacesReal, DETERMINISTIC_WORKTREE_SEGMENTS[1]!);
  const wt0Lst = lstatOrMissing(wt0Lexical);
  if (wt0Lst.kind === "missing") {
    return { kind: "missing" };
  }
  // Canonical workspace slot must be a real directory, never a symlink.
  if (wt0Lst.stats.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path must not be a symbolic link",
    );
  }
  if (!wt0Lst.stats.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path is not a directory",
    );
  }
  const wt0Real = realpathOrFail(wt0Lexical, "workspace path unavailable");
  if (!isInsideRoot(wt0Real, runReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path escapes run root",
    );
  }
  return { kind: "found", lexicalAbs: wt0Lexical, resolvedAbs: wt0Real };
}

function assertRealDirectoryNotSymlink(absPath: string, stats: fs.Stats): void {
  if (stats.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path must not be a symbolic link",
    );
  }
  if (!stats.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path is not a directory",
    );
  }
  void absPath;
}

function lstatOrMissing(
  absPath: string,
): { kind: "found"; stats: fs.Stats } | { kind: "missing" } {
  try {
    return { kind: "found", stats: fs.lstatSync(absPath) };
  } catch (error) {
    const code =
      error !== null && typeof error === "object" && "code" in error
        ? String((error as { code: unknown }).code)
        : "";
    if (code === "ENOENT") {
      return { kind: "missing" };
    }
    failBoundary(
      "orchestration_invariant_failed",
      "workspace path unavailable",
    );
  }
}

function realpathOrFail(absPath: string, message: string): string {
  try {
    return fs.realpathSync(absPath);
  } catch {
    failBoundary("orchestration_invariant_failed", message);
  }
}
