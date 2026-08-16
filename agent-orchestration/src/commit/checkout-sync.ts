/**
 * Fail-closed, non-destructive post-commit checkout synchronization (TA025).
 *
 * After a successful `update-ref` CAS to a target ref that is checked out,
 * synchronize that worktree's index + worktree to the new commit WITHOUT
 * using `git add` / `git commit` and WITHOUT `reset --hard` over dirty state.
 *
 * Protocol:
 * 0. Prove configured targetRef == NEW via exact ref plumbing (settlement
 *    authority). Worktree contents are never target-ref authority.
 * 1. Enumerate worktrees via `git worktree list --porcelain`
 * 2. Select the unique worktree whose branch == configured targetRef
 * 3. Prove containment (same git-common-dir as configured repositoryRoot)
 * 4. If already coherent at NEW → synchronized (idempotent)
 * 5. Else if index+worktree exactly match OLD → `git read-tree -u -m OLD NEW`
 * 6. Else → failed (dirty / unexpected); never destroy operator changes
 *
 * Successful `not_required` / `synchronized` ALWAYS implies targetRef == NEW
 * at the observation boundary. Zero matching worktrees never alone grants
 * success when the configured ref has drifted or is absent.
 *
 * `read-tree -u -m` holds the index lock and refuses dirty / conflicting
 * untracked paths — covering the TOCTOU window between observation and sync.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import type {
  CheckoutCoherenceProofResult,
  CheckoutSynchronizationFailureCode,
  CheckoutSynchronizationOutcome,
  TargetRefReadResult,
} from "../contracts/checkout-sync.js";

const MAX_GIT_BUFFER = 32 * 1024 * 1024;
const MAX_PORCELAIN_BYTES = 256 * 1024;
const COMMIT_OID_RE = /^[0-9a-f]{40}$|^[0-9a-f]{64}$/;

function baseTrustedGitEnv(): NodeJS.ProcessEnv {
  return {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
}

function runGitTrusted(
  args: readonly string[],
  options: { cwd: string },
): {
  stdout: string;
  stderr: string;
  status: number | null;
  error: Error | undefined;
} {
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", ...args],
    {
      cwd: options.cwd,
      env: baseTrustedGitEnv(),
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  return {
    stdout: (result.stdout ?? "").trim(),
    stderr: (result.stderr ?? "").trim(),
    status: result.status,
    error: result.error,
  };
}

function failed(
  failureCode: CheckoutSynchronizationFailureCode,
): CheckoutSynchronizationOutcome {
  return { status: "failed", failureCode };
}

function isCommitOid(value: string): boolean {
  return COMMIT_OID_RE.test(value);
}

interface WorktreePorcelainEntry {
  readonly worktreePath: string;
  readonly head: string | null;
  readonly branch: string | null;
  readonly detached: boolean;
  readonly prunable: boolean;
  readonly locked: boolean;
}

/**
 * Parse `git worktree list --porcelain` into structured entries.
 * Never treats free-form `git status` text as authority.
 */
export function parseWorktreeListPorcelain(
  porcelain: string,
): WorktreePorcelainEntry[] {
  if (porcelain.length > MAX_PORCELAIN_BYTES) {
    throw new Error("worktree_list_porcelain_oversized");
  }
  const entries: WorktreePorcelainEntry[] = [];
  let worktreePath: string | null = null;
  let head: string | null = null;
  let branch: string | null = null;
  let detached = false;
  let prunable = false;
  let locked = false;

  const flush = (): void => {
    if (worktreePath === null) {
      return;
    }
    entries.push({
      worktreePath,
      head,
      branch,
      detached,
      prunable,
      locked,
    });
    worktreePath = null;
    head = null;
    branch = null;
    detached = false;
    prunable = false;
    locked = false;
  };

  for (const rawLine of porcelain.split("\n")) {
    const line = rawLine.replace(/\r$/, "");
    if (line.length === 0) {
      flush();
      continue;
    }
    if (line.startsWith("worktree ")) {
      flush();
      worktreePath = line.slice("worktree ".length);
      continue;
    }
    if (line.startsWith("HEAD ")) {
      head = line.slice("HEAD ".length).trim();
      continue;
    }
    if (line.startsWith("branch ")) {
      branch = line.slice("branch ".length).trim();
      continue;
    }
    if (line === "detached") {
      detached = true;
      continue;
    }
    if (line.startsWith("prunable") || line === "prunable") {
      prunable = true;
      continue;
    }
    if (line.startsWith("locked") || line === "locked") {
      locked = true;
      continue;
    }
    // Ignore other porcelain keys (bare, etc.) without treating them as status text.
  }
  flush();
  return entries;
}

function listWorktrees(repositoryRoot: string):
  | { ok: true; entries: WorktreePorcelainEntry[] }
  | { ok: false; failureCode: CheckoutSynchronizationFailureCode } {
  const result = runGitTrusted(["worktree", "list", "--porcelain"], {
    cwd: repositoryRoot,
  });
  if (result.error || result.status !== 0) {
    return { ok: false, failureCode: "checkout_unavailable" };
  }
  try {
    return { ok: true, entries: parseWorktreeListPorcelain(result.stdout) };
  } catch {
    return { ok: false, failureCode: "checkout_sync_technical" };
  }
}

function resolveCommonDirReal(cwd: string): string | null {
  const result = runGitTrusted(
    ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    { cwd },
  );
  if (result.error || result.status !== 0 || result.stdout.length === 0) {
    return null;
  }
  try {
    return fs.realpathSync(result.stdout);
  } catch {
    return null;
  }
}

function assertContainedWorktree(input: {
  repositoryRoot: string;
  worktreePath: string;
}):
  | { ok: true; worktreeReal: string }
  | { ok: false; failureCode: CheckoutSynchronizationFailureCode } {
  let repoReal: string;
  let worktreeReal: string;
  try {
    repoReal = fs.realpathSync(input.repositoryRoot);
    worktreeReal = fs.realpathSync(input.worktreePath);
  } catch {
    return { ok: false, failureCode: "checkout_containment_unsafe" };
  }
  if (!fs.existsSync(worktreeReal) || !fs.statSync(worktreeReal).isDirectory()) {
    return { ok: false, failureCode: "checkout_unavailable" };
  }
  const repoCommon = resolveCommonDirReal(repoReal);
  const wtCommon = resolveCommonDirReal(worktreeReal);
  if (repoCommon === null || wtCommon === null || repoCommon !== wtCommon) {
    return { ok: false, failureCode: "checkout_containment_unsafe" };
  }
  // Reject symlink-escape of the worktree path relative to itself: require the
  // lexical path's realpath to stay stable (already realpathed above).
  if (path.isAbsolute(input.worktreePath) === false) {
    return { ok: false, failureCode: "checkout_containment_unsafe" };
  }
  return { ok: true, worktreeReal };
}

function selectTargetWorktrees(
  entries: readonly WorktreePorcelainEntry[],
  targetRef: string,
): WorktreePorcelainEntry[] {
  return entries.filter((e) => e.branch === targetRef);
}

function diffIndexQuiet(
  worktreeAbs: string,
  commitOid: string,
): "match" | "differ" | "error" {
  const result = runGitTrusted(["diff-index", "--quiet", "--cached", commitOid], {
    cwd: worktreeAbs,
  });
  if (result.error) {
    return "error";
  }
  if (result.status === 0) {
    return "match";
  }
  if (result.status === 1) {
    return "differ";
  }
  return "error";
}

function diffFilesQuiet(worktreeAbs: string): "clean" | "dirty" | "error" {
  // Refresh stat cache under index lock semantics before structured dirty check.
  runGitTrusted(["update-index", "--refresh"], { cwd: worktreeAbs });
  const result = runGitTrusted(["diff-files", "--quiet"], { cwd: worktreeAbs });
  if (result.error) {
    return "error";
  }
  if (result.status === 0) {
    return "clean";
  }
  if (result.status === 1) {
    return "dirty";
  }
  return "error";
}

function readHeadCommit(worktreeAbs: string): string | null {
  const result = runGitTrusted(["rev-parse", "--verify", "HEAD^{commit}"], {
    cwd: worktreeAbs,
  });
  if (result.error || result.status !== 0 || !isCommitOid(result.stdout)) {
    return null;
  }
  return result.stdout;
}

/**
 * Exact target-ref observation via `git show-ref --verify --hash <targetRef>`.
 *
 * Distinguishes present OID / absent / technical failure without parsing
 * free-form git status text and without consulting worktree contents.
 */
export function readTargetRefCommit(
  repositoryRoot: string,
  targetRef: string,
): TargetRefReadResult {
  if (typeof targetRef !== "string" || targetRef.length === 0) {
    return { status: "technical_failure" };
  }
  const result = runGitTrusted(
    ["show-ref", "--verify", "--hash", targetRef],
    { cwd: repositoryRoot },
  );
  if (result.error) {
    return { status: "technical_failure" };
  }
  if (result.status !== 0) {
    return { status: "absent" };
  }
  if (!isCommitOid(result.stdout)) {
    return { status: "technical_failure" };
  }
  return { status: "present", commitOid: result.stdout };
}

/**
 * Fail-closed proof that configured targetRef still points at expectedCommit.
 * Never mutates refs. Never treats worktree HEAD as ref authority.
 */
function proveTargetRefExact(input: {
  repositoryRoot: string;
  targetRef: string;
  expectedCommit: string;
}):
  | { ok: true; commitOid: string }
  | { ok: false; failureCode: CheckoutSynchronizationFailureCode } {
  const observed = readTargetRefCommit(input.repositoryRoot, input.targetRef);
  if (observed.status === "technical_failure") {
    return { ok: false, failureCode: "checkout_sync_technical" };
  }
  if (observed.status === "absent") {
    return { ok: false, failureCode: "checkout_unavailable" };
  }
  if (observed.commitOid !== input.expectedCommit) {
    return { ok: false, failureCode: "checkout_target_ref_mismatch" };
  }
  return { ok: true, commitOid: observed.commitOid };
}

function observeCoherenceAtCommit(
  worktreeAbs: string,
  expectedCommit: string,
): "coherent" | "incoherent" | "error" {
  const head = readHeadCommit(worktreeAbs);
  if (head === null) {
    return "error";
  }
  if (head !== expectedCommit) {
    return "incoherent";
  }
  const index = diffIndexQuiet(worktreeAbs, expectedCommit);
  if (index === "error") {
    return "error";
  }
  if (index !== "match") {
    return "incoherent";
  }
  const files = diffFilesQuiet(worktreeAbs);
  if (files === "error") {
    return "error";
  }
  if (files !== "clean") {
    return "incoherent";
  }
  return "coherent";
}

function classifyReadTreeFailure(
  stderr: string,
): CheckoutSynchronizationFailureCode {
  // Bounded classification from stable C-locale plumbing messages only.
  // Never surface stderr content to callers / Temporal payloads.
  const lower = stderr.toLowerCase();
  if (
    lower.includes("not uptodate") ||
    lower.includes("local changes") ||
    lower.includes("would be overwritten") ||
    lower.includes("untracked working tree file")
  ) {
    return "checkout_dirty";
  }
  if (lower.includes("index") && lower.includes("lock")) {
    return "checkout_concurrent_modification";
  }
  return "checkout_sync_technical";
}

export interface SynchronizeCheckedOutTargetInput {
  readonly repositoryRoot: string;
  readonly targetRef: string;
  /** Pre-commit tip (trusted base / CAS old value). */
  readonly oldCommit: string;
  /** Post-CAS tip (deterministic commit OID). */
  readonly newCommit: string;
  /** Test-only seam: run immediately before read-tree. */
  readonly beforeReadTree?: () => void;
}

/**
 * Synchronize the unique worktree that has `targetRef` checked out, if any.
 * Never rolls the target ref backwards. Never uses reset --hard.
 *
 * Every successful outcome (`synchronized` | `not_required`) implies
 * configured targetRef == input.newCommit at the observation boundary.
 */
export function synchronizeCheckedOutTarget(
  input: SynchronizeCheckedOutTargetInput,
): CheckoutSynchronizationOutcome {
  if (!isCommitOid(input.oldCommit) || !isCommitOid(input.newCommit)) {
    return failed("checkout_unexpected_state");
  }
  if (input.oldCommit === input.newCommit) {
    return failed("checkout_unexpected_state");
  }

  // Settlement authority: targetRef must still tip at NEW before any
  // worktree-dependent outcome (including not_required).
  const refExact = proveTargetRefExact({
    repositoryRoot: input.repositoryRoot,
    targetRef: input.targetRef,
    expectedCommit: input.newCommit,
  });
  if (!refExact.ok) {
    return failed(refExact.failureCode);
  }

  const listed = listWorktrees(input.repositoryRoot);
  if (!listed.ok) {
    return failed(listed.failureCode);
  }

  const matches = selectTargetWorktrees(listed.entries, input.targetRef);

  if (matches.length === 0) {
    // Detached primary / other-branch checkouts do not require sync —
    // but only after target-ref proof above.
    const recheck = proveTargetRefExact({
      repositoryRoot: input.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommit: input.newCommit,
    });
    if (!recheck.ok) {
      return failed(recheck.failureCode);
    }
    return { status: "not_required" };
  }

  if (matches.length > 1) {
    return failed("checkout_ambiguous");
  }

  const match = matches[0]!;
  if (match.prunable || match.locked) {
    return failed("checkout_unavailable");
  }
  if (match.detached) {
    // Porcelain should not report both branch and detached; fail closed.
    return failed("checkout_unexpected_state");
  }

  const contained = assertContainedWorktree({
    repositoryRoot: input.repositoryRoot,
    worktreePath: match.worktreePath,
  });
  if (!contained.ok) {
    return failed(contained.failureCode);
  }
  const worktreeAbs = contained.worktreeReal;

  // HEAD must already be NEW via symbolic ref after successful update-ref.
  // This is checkout coherence, not target-ref authority (ref proven above).
  const head = readHeadCommit(worktreeAbs);
  if (head === null) {
    return failed("checkout_unavailable");
  }
  if (head !== input.newCommit) {
    return failed("checkout_unexpected_state");
  }

  const already = observeCoherenceAtCommit(worktreeAbs, input.newCommit);
  if (already === "coherent") {
    const recheck = proveTargetRefExact({
      repositoryRoot: input.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommit: input.newCommit,
    });
    if (!recheck.ok) {
      return failed(recheck.failureCode);
    }
    return { status: "synchronized" };
  }
  if (already === "error") {
    return failed("checkout_sync_technical");
  }

  // Require index == OLD and worktree == index before attempting sync.
  const indexOld = diffIndexQuiet(worktreeAbs, input.oldCommit);
  if (indexOld === "error") {
    return failed("checkout_sync_technical");
  }
  if (indexOld !== "match") {
    // Index is neither cleanly OLD nor NEW (NEW already handled above).
    return failed("checkout_dirty");
  }
  const files = diffFilesQuiet(worktreeAbs);
  if (files === "error") {
    return failed("checkout_sync_technical");
  }
  if (files !== "clean") {
    return failed("checkout_dirty");
  }

  input.beforeReadTree?.();

  // Re-check under the impending read-tree index lock path: read-tree itself
  // refuses dirty / conflicting untracked paths (TOCTOU safety).
  const readTree = runGitTrusted(
    ["read-tree", "-u", "-m", input.oldCommit, input.newCommit],
    { cwd: worktreeAbs },
  );
  if (readTree.error) {
    return failed("checkout_sync_technical");
  }
  if (readTree.status !== 0) {
    return failed(classifyReadTreeFailure(readTree.stderr));
  }

  const after = observeCoherenceAtCommit(worktreeAbs, input.newCommit);
  if (after === "coherent") {
    const recheck = proveTargetRefExact({
      repositoryRoot: input.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommit: input.newCommit,
    });
    if (!recheck.ok) {
      return failed(recheck.failureCode);
    }
    return { status: "synchronized" };
  }
  if (after === "error") {
    return failed("checkout_sync_technical");
  }
  // read-tree reported success but coherence not proven — fail closed without
  // attempting destructive repair.
  return failed("checkout_unexpected_state");
}

export interface ProveCheckedOutTargetCoherentArgs {
  readonly repositoryRoot: string;
  readonly targetRef: string;
  readonly expectedCommitRevision: string;
}

/**
 * Resume-time proof: targetRef tips at expectedCommit, AND either the target
 * checkout is coherent at that commit or the target ref is not checked out
 * (`not_required`). Never mutates Git state.
 *
 * Every `coherent: true` result implies targetRef == expectedCommitRevision.
 */
export function proveCheckedOutTargetCoherent(
  input: ProveCheckedOutTargetCoherentArgs,
): CheckoutCoherenceProofResult {
  if (!isCommitOid(input.expectedCommitRevision)) {
    return { coherent: false, failureCode: "checkout_unexpected_state" };
  }

  const refExact = proveTargetRefExact({
    repositoryRoot: input.repositoryRoot,
    targetRef: input.targetRef,
    expectedCommit: input.expectedCommitRevision,
  });
  if (!refExact.ok) {
    return { coherent: false, failureCode: refExact.failureCode };
  }

  const listed = listWorktrees(input.repositoryRoot);
  if (!listed.ok) {
    return { coherent: false, failureCode: listed.failureCode };
  }

  const matches = selectTargetWorktrees(listed.entries, input.targetRef);
  if (matches.length === 0) {
    const recheck = proveTargetRefExact({
      repositoryRoot: input.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommit: input.expectedCommitRevision,
    });
    if (!recheck.ok) {
      return { coherent: false, failureCode: recheck.failureCode };
    }
    return { coherent: true, status: "not_required" };
  }
  if (matches.length > 1) {
    return { coherent: false, failureCode: "checkout_ambiguous" };
  }

  const match = matches[0]!;
  if (match.prunable || match.locked) {
    return { coherent: false, failureCode: "checkout_unavailable" };
  }

  const contained = assertContainedWorktree({
    repositoryRoot: input.repositoryRoot,
    worktreePath: match.worktreePath,
  });
  if (!contained.ok) {
    return { coherent: false, failureCode: contained.failureCode };
  }

  const observed = observeCoherenceAtCommit(
    contained.worktreeReal,
    input.expectedCommitRevision,
  );
  if (observed === "coherent") {
    const recheck = proveTargetRefExact({
      repositoryRoot: input.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommit: input.expectedCommitRevision,
    });
    if (!recheck.ok) {
      return { coherent: false, failureCode: recheck.failureCode };
    }
    return { coherent: true, status: "synchronized" };
  }
  if (observed === "error") {
    return { coherent: false, failureCode: "checkout_sync_technical" };
  }
  return { coherent: false, failureCode: "checkout_dirty" };
}
