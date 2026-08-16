/**
 * TA025 — Checked-out Target Ref Synchronization after Autonomous Commit
 *
 * Real Git integration matrix (not mocks): proves CommitTask plumbing
 * (`commit-tree` + `update-ref`) is followed by fail-closed, non-destructive
 * checkout synchronization via `read-tree -u -m OLD NEW`.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  parseWorktreeListPorcelain,
  proveCheckedOutTargetCoherent,
  readTargetRefCommit,
  synchronizeCheckedOutTarget,
} from "../src/commit/checkout-sync.js";
import { CHECKOUT_SYNCHRONIZATION_FAILURE_CODES } from "../src/contracts/checkout-sync.js";
import { createCommitTreeObject, updateRefCas } from "../src/commit/git-commit.js";
import {
  decodeCommittedResult,
  hasExplicitCheckoutSynchronization,
} from "../src/decode/commit.js";
import { decodeProveCheckedOutTargetCoherentInput } from "../src/decode/prove-checkout-coherent.js";
import {
  commitAcceptedRevisionInput,
  makeCommitRuntimeConfig,
  makeCommitService,
  prepareReadyForCommitFixture,
  TA012_REPO_KEY,
  TA012_TARGET_REF,
} from "./helpers/ta012-fixtures.js";
import { makeGitRepo } from "./helpers/ta007-fixtures.js";

function runGit(cwd: string, args: readonly string[]): string {
  const result = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    env: {
      ...process.env,
      LANG: "C",
      LC_ALL: "C",
      GIT_TERMINAL_PROMPT: "0",
    },
  });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function treeOf(cwd: string, commit: string): string {
  return runGit(cwd, ["rev-parse", `${commit}^{tree}`]);
}

function writeTree(cwd: string): string {
  return runGit(cwd, ["write-tree"]);
}

function assertCoherentAt(cwd: string, commit: string): void {
  assert.equal(runGit(cwd, ["rev-parse", "HEAD"]), commit);
  assert.equal(writeTree(cwd), treeOf(cwd, commit));
  const diffFiles = spawnSync("git", ["diff-files", "--quiet"], {
    cwd,
    encoding: "utf8",
  });
  assert.equal(diffFiles.status, 0);
}

function assertIndexMatchesCommit(cwd: string, commit: string): void {
  const diff = spawnSync("git", ["diff-index", "--quiet", "--cached", commit], {
    cwd,
    encoding: "utf8",
  });
  assert.equal(diff.status, 0, `index must match ${commit}`);
}

/** Reproduce the live TA025 defect: ref advanced, index/worktree remain OLD. */
function leaveCheckoutStaleAtOld(input: {
  repoRoot: string;
  targetRef: string;
  oldCommit: string;
  newCommit: string;
}): void {
  // Start clean at OLD.
  runGit(input.repoRoot, ["update-ref", input.targetRef, input.oldCommit]);
  runGit(input.repoRoot, ["reset", "--hard", input.oldCommit]);
  // Plumbing-only ref advance (CommitTask style).
  updateRefCas({
    repositoryRoot: input.repoRoot,
    ref: input.targetRef,
    newCommit: input.newCommit,
    expectedOldCommit: input.oldCommit,
  });
  assert.equal(runGit(input.repoRoot, ["rev-parse", "HEAD"]), input.newCommit);
  assertIndexMatchesCommit(input.repoRoot, input.oldCommit);
  const wt = spawnSync("git", ["diff-files", "--quiet"], {
    cwd: input.repoRoot,
    encoding: "utf8",
  });
  assert.equal(wt.status, 0);
}

describe("TA025 checkout sync plumbing", () => {
  it("1 — clean checked-out target: autonomous commit syncs index/worktree", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    assert.equal(result.checkoutSynchronization.status, "synchronized");
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", TA012_TARGET_REF]),
      result.commitRevision,
    );
    assertCoherentAt(prepared.repoRoot, result.commitRevision);
  });

  it("2 — live reproduction: plumbing CAS leaves stale index; sync repairs", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);

    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "synchronized");
    assertCoherentAt(repoRoot, newCommit);
  });

  it("3 — dirty unstaged operator file is never lost", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    fs.writeFileSync(path.join(repoRoot, "README.md"), "operator-dirty\n", "utf8");

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_dirty");
    }
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "README.md"), "utf8"),
      "operator-dirty\n",
    );
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), newCommit);
  });

  it("4 — dirty staged operator file is never lost", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    fs.writeFileSync(path.join(repoRoot, "README.md"), "staged-op\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_dirty");
    }
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "README.md"), "utf8"),
      "staged-op\n",
    );
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), newCommit);
  });

  it("5 — new untracked operator file is never overwritten/deleted", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "only-new.txt"), "from-commit\n", "utf8");
    runGit(repoRoot, ["add", "only-new.txt"]);
    runGit(repoRoot, ["commit", "-m", "add only-new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    fs.writeFileSync(path.join(repoRoot, "only-new.txt"), "operator-untracked\n", "utf8");

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "only-new.txt"), "utf8"),
      "operator-untracked\n",
    );
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), newCommit);
  });

  it("6 — concurrent modification between check and sync is never lost", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
      beforeReadTree: () => {
        fs.writeFileSync(
          path.join(repoRoot, "README.md"),
          "race-operator\n",
          "utf8",
        );
      },
    });
    assert.equal(sync.status, "failed");
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "README.md"), "utf8"),
      "race-operator\n",
    );
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), newCommit);
  });

  it("7 — target ref not checked out: commit succeeds; no checkout mutation", () => {
    const prepared = prepareReadyForCommitFixture();
    // Move primary checkout off main onto a side branch.
    runGit(prepared.repoRoot, ["checkout", "-b", "operator-side"]);
    const beforeReadme = fs.readFileSync(
      path.join(prepared.repoRoot, "README.md"),
      "utf8",
    );

    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    assert.equal(result.checkoutSynchronization.status, "not_required");
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", TA012_TARGET_REF]),
      result.commitRevision,
    );
    assert.equal(
      runGit(prepared.repoRoot, ["symbolic-ref", "--short", "HEAD"]),
      "operator-side",
    );
    assert.equal(
      fs.readFileSync(path.join(prepared.repoRoot, "README.md"), "utf8"),
      beforeReadme,
    );
  });

  it("8 — detached primary worktree: not_required (target branch not checked out)", () => {
    const prepared = prepareReadyForCommitFixture();
    runGit(prepared.repoRoot, ["checkout", "--detach", "HEAD"]);
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    assert.equal(result.checkoutSynchronization.status, "not_required");
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", TA012_TARGET_REF]),
      result.commitRevision,
    );
  });

  it("9 — linked worktree owns target branch: sync that worktree", () => {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);

    // Primary leaves main; linked worktree checks out main.
    runGit(repoRoot, ["checkout", "-b", "other"]);
    const linked = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta025-wt-"));
    runGit(repoRoot, ["worktree", "add", linked, "main"]);

    // Stale linked checkout at OLD while ref moves to NEW.
    runGit(linked, ["reset", "--hard", oldCommit]);
    updateRefCas({
      repositoryRoot: repoRoot,
      ref: "refs/heads/main",
      newCommit,
      expectedOldCommit: oldCommit,
    });
    assert.equal(runGit(linked, ["rev-parse", "HEAD"]), newCommit);
    assertIndexMatchesCommit(linked, oldCommit);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "synchronized");
    assertCoherentAt(linked, newCommit);
    // Primary (other branch) untouched beyond shared objects.
    assert.equal(
      runGit(repoRoot, ["symbolic-ref", "--short", "HEAD"]),
      "other",
    );
  });

  it("10 — commit retry/crash recovery: same OID; no second product commit", () => {
    const prepared = prepareReadyForCommitFixture();
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      afterUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash after update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);
    assert.ok(firstOid);
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", TA012_TARGET_REF]),
      firstOid,
    );

    const retry = service.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome !== "committed") return;
    assert.equal(retry.commitRevision, firstOid);
    assert.equal(retry.disposition, "recovered");
    assert.equal(retry.checkoutSynchronization.status, "synchronized");
    assertCoherentAt(prepared.repoRoot, firstOid);
  });

  it("11/12 — CommitService dirty sync failure preserves commit; clean sync allows coherence proof", () => {
    const prepared = prepareReadyForCommitFixture();
    // Dirty the primary checkout before commit so sync fails after CAS.
    fs.writeFileSync(
      path.join(prepared.repoRoot, "README.md"),
      "keep-me\n",
      "utf8",
    );

    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    assert.equal(result.checkoutSynchronization.status, "failed");
    if (result.checkoutSynchronization.status === "failed") {
      assert.equal(result.checkoutSynchronization.failureCode, "checkout_dirty");
    }
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", TA012_TARGET_REF]),
      result.commitRevision,
    );
    assert.equal(
      fs.readFileSync(path.join(prepared.repoRoot, "README.md"), "utf8"),
      "keep-me\n",
    );

    const incoherent = proveCheckedOutTargetCoherent({
      repositoryRoot: prepared.repoRoot,
      targetRef: TA012_TARGET_REF,
      expectedCommitRevision: result.commitRevision,
    });
    assert.equal(incoherent.coherent, false);

    // Operator repairs without rolling the ref back.
    runGit(prepared.repoRoot, ["reset", "--hard", result.commitRevision]);
    const coherent = proveCheckedOutTargetCoherent({
      repositoryRoot: prepared.repoRoot,
      targetRef: TA012_TARGET_REF,
      expectedCommitRevision: result.commitRevision,
    });
    assert.equal(coherent.coherent, true);
  });
});

describe("TA025 target-ref settlement authority (ref drift)", () => {
  function makeOldNewPair(): {
    repoRoot: string;
    oldCommit: string;
    newCommit: string;
    driftedCommit: string;
  } {
    const { repoRoot, headCommit: oldCommit } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "README.md"), "new\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "new"]);
    const newCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    fs.writeFileSync(path.join(repoRoot, "README.md"), "drift\n", "utf8");
    runGit(repoRoot, ["add", "README.md"]);
    runGit(repoRoot, ["commit", "-m", "drift"]);
    const driftedCommit = runGit(repoRoot, ["rev-parse", "HEAD"]);
    // Leave main at NEW for CAS-settled tip before optional drift tests.
    runGit(repoRoot, ["update-ref", "refs/heads/main", newCommit]);
    runGit(repoRoot, ["reset", "--hard", newCommit]);
    return { repoRoot, oldCommit, newCommit, driftedCommit };
  }

  it("R1 — target ref not checked out, still exactly NEW → not_required", () => {
    const { repoRoot, oldCommit, newCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), newCommit);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "not_required");
    const observed = readTargetRefCommit(repoRoot, "refs/heads/main");
    assert.equal(observed.status, "present");
    if (observed.status === "present") {
      assert.equal(observed.commitOid, newCommit);
    }
  });

  it("R2 — target ref not checked out, moved NEW → X after CAS → FAILED never not_required", () => {
    const { repoRoot, oldCommit, newCommit, driftedCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    // External/operator mutation after successful CAS.
    runGit(repoRoot, ["update-ref", "refs/heads/main", driftedCommit]);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_target_ref_mismatch");
    }
    assert.notEqual(sync.status, "not_required");
    assert.equal(
      runGit(repoRoot, ["rev-parse", "refs/heads/main"]),
      driftedCommit,
    );
  });

  it("R3 — target ref missing after settlement → fail closed (checkout_unavailable)", () => {
    const { repoRoot, oldCommit, newCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    runGit(repoRoot, ["update-ref", "-d", "refs/heads/main"]);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_unavailable");
    }
    const observed = readTargetRefCommit(repoRoot, "refs/heads/main");
    assert.equal(observed.status, "absent");
  });

  it("R4 — resume proof: no worktree + ref == expected → coherent not_required", () => {
    const { repoRoot, newCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);

    const proof = proveCheckedOutTargetCoherent({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      expectedCommitRevision: newCommit,
    });
    assert.deepEqual(proof, { coherent: true, status: "not_required" });
  });

  it("R5 — resume proof: no worktree + ref != expected → coherent=false mismatch", () => {
    const { repoRoot, newCommit, driftedCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    runGit(repoRoot, ["update-ref", "refs/heads/main", driftedCommit]);

    const proof = proveCheckedOutTargetCoherent({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      expectedCommitRevision: newCommit,
    });
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_target_ref_mismatch");
    }
  });

  it("R6 — resume proof: no worktree + target ref absent → coherent=false", () => {
    const { repoRoot, newCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    runGit(repoRoot, ["update-ref", "-d", "refs/heads/main"]);

    const proof = proveCheckedOutTargetCoherent({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      expectedCommitRevision: newCommit,
    });
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_unavailable");
    }
  });

  it("R7 — checked-out target + exact ref + coherent checkout → synchronized", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    assert.equal(result.checkoutSynchronization.status, "synchronized");
    const observed = readTargetRefCommit(prepared.repoRoot, TA012_TARGET_REF);
    assert.equal(observed.status, "present");
    if (observed.status === "present") {
      assert.equal(observed.commitOid, result.commitRevision);
    }
    assertCoherentAt(prepared.repoRoot, result.commitRevision);
  });

  it("R8 — checked-out target + ref drift → sync failed / prove incoherent", () => {
    const { repoRoot, oldCommit, newCommit, driftedCommit } = makeOldNewPair();
    // Stale checkout at OLD while ref is NEW, then drift ref to X.
    leaveCheckoutStaleAtOld({
      repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    runGit(repoRoot, ["update-ref", "refs/heads/main", driftedCommit]);

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_target_ref_mismatch");
    }

    const proof = proveCheckedOutTargetCoherent({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      expectedCommitRevision: newCommit,
    });
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_target_ref_mismatch");
    }
  });

  it("R9 — target-ref mismatch never triggers ref rollback / hard reset / untracked deletion", () => {
    const { repoRoot, oldCommit, newCommit, driftedCommit } = makeOldNewPair();
    runGit(repoRoot, ["checkout", "-b", "operator-side"]);
    runGit(repoRoot, ["update-ref", "refs/heads/main", driftedCommit]);
    fs.writeFileSync(path.join(repoRoot, "keep-untracked.txt"), "mine\n", "utf8");
    fs.writeFileSync(path.join(repoRoot, "README.md"), "operator-dirty\n", "utf8");

    const sync = synchronizeCheckedOutTarget({
      repositoryRoot: repoRoot,
      targetRef: "refs/heads/main",
      oldCommit,
      newCommit,
    });
    assert.equal(sync.status, "failed");
    if (sync.status === "failed") {
      assert.equal(sync.failureCode, "checkout_target_ref_mismatch");
    }
    // No automatic update-ref rollback to NEW or OLD.
    assert.equal(
      runGit(repoRoot, ["rev-parse", "refs/heads/main"]),
      driftedCommit,
    );
    // No reset --hard / checkout overwrite of operator dirty file.
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "README.md"), "utf8"),
      "operator-dirty\n",
    );
    // Untracked preserved.
    assert.equal(
      fs.readFileSync(path.join(repoRoot, "keep-untracked.txt"), "utf8"),
      "mine\n",
    );
    assert.equal(
      runGit(repoRoot, ["symbolic-ref", "--short", "HEAD"]),
      "operator-side",
    );
  });

  it("invariant — every successful sync/prove path implies targetRef == expected", () => {
    const cases: Array<{
      name: string;
      run: () => {
        repoRoot: string;
        targetRef: string;
        expected: string;
        syncStatus?: "not_required" | "synchronized";
        proveStatus?: "not_required" | "synchronized";
      };
    }> = [
      {
        name: "not_required zero-worktree",
        run: () => {
          const { repoRoot, oldCommit, newCommit } = makeOldNewPair();
          runGit(repoRoot, ["checkout", "-b", "operator-side"]);
          const sync = synchronizeCheckedOutTarget({
            repositoryRoot: repoRoot,
            targetRef: "refs/heads/main",
            oldCommit,
            newCommit,
          });
          assert.equal(sync.status, "not_required");
          const proof = proveCheckedOutTargetCoherent({
            repositoryRoot: repoRoot,
            targetRef: "refs/heads/main",
            expectedCommitRevision: newCommit,
          });
          assert.deepEqual(proof, {
            coherent: true,
            status: "not_required",
          });
          return {
            repoRoot,
            targetRef: "refs/heads/main",
            expected: newCommit,
            syncStatus: "not_required",
            proveStatus: "not_required",
          };
        },
      },
      {
        name: "synchronized checked-out",
        run: () => {
          const prepared = prepareReadyForCommitFixture();
          const service = makeCommitService(prepared.config);
          const result = service.commitAcceptedRevision(
            commitAcceptedRevisionInput(prepared),
          );
          assert.equal(result.outcome, "committed");
          if (result.outcome !== "committed") {
            throw new Error("expected committed");
          }
          assert.equal(result.checkoutSynchronization.status, "synchronized");
          const proof = proveCheckedOutTargetCoherent({
            repositoryRoot: prepared.repoRoot,
            targetRef: TA012_TARGET_REF,
            expectedCommitRevision: result.commitRevision,
          });
          assert.deepEqual(proof, {
            coherent: true,
            status: "synchronized",
          });
          return {
            repoRoot: prepared.repoRoot,
            targetRef: TA012_TARGET_REF,
            expected: result.commitRevision,
            syncStatus: "synchronized",
            proveStatus: "synchronized",
          };
        },
      },
    ];

    for (const c of cases) {
      const out = c.run();
      const observed = readTargetRefCommit(out.repoRoot, out.targetRef);
      assert.equal(
        observed.status,
        "present",
        `${c.name}: target ref must be present`,
      );
      if (observed.status === "present") {
        assert.equal(
          observed.commitOid,
          out.expected,
          `${c.name}: targetRef must equal expected commit`,
        );
      }
    }

    assert.ok(
      CHECKOUT_SYNCHRONIZATION_FAILURE_CODES.includes(
        "checkout_target_ref_mismatch",
      ),
    );
  });
});

describe("TA025 resume prove — CommitService frozen authority / config drift", () => {
  function proveInput(overrides?: {
    sourceRepositoryKey?: string;
    targetRef?: string;
    expectedCommitRevision?: string;
  }) {
    return {
      sourceRepositoryKey: overrides?.sourceRepositoryKey ?? TA012_REPO_KEY,
      targetRef: overrides?.targetRef ?? TA012_TARGET_REF,
      expectedCommitRevision:
        overrides?.expectedCommitRevision ?? "a".repeat(40),
    };
  }

  it("A1 — matching repositoryKey + targetRef + coherent checkout → coherent=true", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const committed = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(committed.outcome, "committed");
    if (committed.outcome !== "committed") return;
    assert.equal(committed.checkoutSynchronization.status, "synchronized");

    const proof = service.proveCheckedOutTargetCoherent(
      proveInput({
        expectedCommitRevision: committed.commitRevision,
      }),
    );
    assert.equal(proof.coherent, true);
    if (proof.coherent) {
      assert.equal(proof.status, "synchronized");
    }
  });

  it("A2 — matching authority + no checkout + exact ref → coherent not_required", () => {
    const prepared = prepareReadyForCommitFixture();
    runGit(prepared.repoRoot, ["checkout", "-b", "operator-side"]);
    const service = makeCommitService(prepared.config);
    const committed = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(committed.outcome, "committed");
    if (committed.outcome !== "committed") return;
    assert.equal(committed.checkoutSynchronization.status, "not_required");

    const proof = service.proveCheckedOutTargetCoherent(
      proveInput({
        expectedCommitRevision: committed.commitRevision,
      }),
    );
    assert.deepEqual(proof, { coherent: true, status: "not_required" });
  });

  it("A3 — targetRef config drift (same OID on recovery) → checkout_configuration_mismatch", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const committed = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(committed.outcome, "committed");
    if (committed.outcome !== "committed") return;

    // Alternate Worker config: different targetRef that also tips at NEW.
    runGit(prepared.repoRoot, [
      "update-ref",
      "refs/heads/recovery",
      committed.commitRevision,
    ]);
    const drifted = makeCommitService(
      makeCommitRuntimeConfig({
        layout: prepared.layout,
        repositoryRoot: prepared.repoRoot,
        repositoryKey: TA012_REPO_KEY,
        targetRef: "refs/heads/recovery",
      }),
    );

    const proof = drifted.proveCheckedOutTargetCoherent(
      proveInput({
        // Frozen original CommitTask authority still names refs/heads/main.
        targetRef: TA012_TARGET_REF,
        expectedCommitRevision: committed.commitRevision,
      }),
    );
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_configuration_mismatch");
    }
    // Worker must not silently prove recovery in place of main.
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", "refs/heads/main"]),
      committed.commitRevision,
    );
    assert.equal(
      runGit(prepared.repoRoot, ["rev-parse", "refs/heads/recovery"]),
      committed.commitRevision,
    );
  });

  it("A4 — repositoryKey config drift → checkout_configuration_mismatch", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const committed = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(committed.outcome, "committed");
    if (committed.outcome !== "committed") return;

    const drifted = makeCommitService(
      makeCommitRuntimeConfig({
        layout: prepared.layout,
        repositoryRoot: prepared.repoRoot,
        repositoryKey: "other-repo",
        targetRef: TA012_TARGET_REF,
      }),
    );
    const proof = drifted.proveCheckedOutTargetCoherent(
      proveInput({
        sourceRepositoryKey: TA012_REPO_KEY,
        expectedCommitRevision: committed.commitRevision,
      }),
    );
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_configuration_mismatch");
    }
  });

  it("A5 — missing/unknown Activity input fields fail closed at decode", () => {
    assert.throws(
      () => decodeProveCheckedOutTargetCoherentInput({}),
      /missing field/,
    );
    assert.throws(
      () =>
        decodeProveCheckedOutTargetCoherentInput({
          sourceRepositoryKey: TA012_REPO_KEY,
          targetRef: TA012_TARGET_REF,
          expectedCommitRevision: "a".repeat(40),
          extra: true,
        }),
      /unknown field/,
    );
    assert.throws(
      () =>
        decodeProveCheckedOutTargetCoherentInput({
          sourceRepositoryKey: "BadKey",
          targetRef: TA012_TARGET_REF,
          expectedCommitRevision: "a".repeat(40),
        }),
      /invalid_repository_key|non-canonical/,
    );
    assert.throws(
      () =>
        decodeProveCheckedOutTargetCoherentInput({
          sourceRepositoryKey: TA012_REPO_KEY,
          targetRef: "refs/tags/v1",
          expectedCommitRevision: "a".repeat(40),
        }),
      /fully-qualified|targetRef/,
    );
    assert.throws(
      () =>
        decodeProveCheckedOutTargetCoherentInput({
          sourceRepositoryKey: TA012_REPO_KEY,
          targetRef: TA012_TARGET_REF,
          expectedCommitRevision: "not-a-commit",
        }),
      /expectedCommitRevision|TreeRevision|hex/,
    );
  });

  it("A6 — Worker config must not substitute its targetRef for frozen input", () => {
    const prepared = prepareReadyForCommitFixture();
    // Commit under main.
    const service = makeCommitService(prepared.config);
    const committed = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(committed.outcome, "committed");
    if (committed.outcome !== "committed") return;

    runGit(prepared.repoRoot, [
      "update-ref",
      "refs/heads/recovery",
      committed.commitRevision,
    ]);
    // Drift main away so proving recovery would incorrectly succeed if substituted.
    const side = runGit(prepared.repoRoot, ["rev-parse", "HEAD~1"]);
    runGit(prepared.repoRoot, ["update-ref", "refs/heads/main", side]);

    const driftedWorker = makeCommitService(
      makeCommitRuntimeConfig({
        layout: prepared.layout,
        repositoryRoot: prepared.repoRoot,
        repositoryKey: TA012_REPO_KEY,
        targetRef: "refs/heads/recovery",
      }),
    );
    const proof = driftedWorker.proveCheckedOutTargetCoherent(
      proveInput({
        targetRef: TA012_TARGET_REF,
        expectedCommitRevision: committed.commitRevision,
      }),
    );
    assert.equal(proof.coherent, false);
    if (proof.coherent === false) {
      assert.equal(proof.failureCode, "checkout_configuration_mismatch");
    }
  });
});

describe("TA025 decode / worktree porcelain", () => {
  it("pre-TA025 CommittedResult without checkoutSynchronization still decodes", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") return;
    const { checkoutSynchronization: _drop, ...legacy } = result;
    assert.equal(hasExplicitCheckoutSynchronization(legacy), false);
    assert.equal(hasExplicitCheckoutSynchronization(result), true);
    const decoded = decodeCommittedResult(legacy);
    // Compatibility synthesis only — NOT positive TA025 sync authority.
    assert.equal(decoded.checkoutSynchronization.status, "not_required");
    assert.equal(
      hasExplicitCheckoutSynchronization(decoded),
      true,
      "decoded object always carries the field after synthesis",
    );
  });

  it("hasExplicitCheckoutSynchronization distinguishes ABSENT from explicit not_required", () => {
    assert.equal(
      hasExplicitCheckoutSynchronization({
        checkoutSynchronization: { status: "not_required" },
      }),
      true,
    );
    assert.equal(
      hasExplicitCheckoutSynchronization({
        checkoutSynchronization: { status: "synchronized" },
      }),
      true,
    );
    assert.equal(
      hasExplicitCheckoutSynchronization({
        checkoutSynchronization: {
          status: "failed",
          failureCode: "checkout_dirty",
        },
      }),
      true,
    );
    assert.equal(hasExplicitCheckoutSynchronization({}), false);
    assert.equal(
      hasExplicitCheckoutSynchronization({
        checkoutSynchronization: undefined,
      }),
      false,
    );
  });

  it("parseWorktreeListPorcelain is structured and bounded", () => {
    const porcelain = [
      "worktree /tmp/repo",
      "HEAD " + "a".repeat(40),
      "branch refs/heads/main",
      "",
      "worktree /tmp/linked",
      "HEAD " + "b".repeat(40),
      "detached",
      "",
    ].join("\n");
    const entries = parseWorktreeListPorcelain(porcelain);
    assert.equal(entries.length, 2);
    assert.equal(entries[0]?.branch, "refs/heads/main");
    assert.equal(entries[1]?.detached, true);
  });

  it("createCommitTreeObject + updateRefCas remain exact-tree authority (no git commit)", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const tree = treeOf(repoRoot, headCommit);
    const oid = createCommitTreeObject({
      repositoryRoot: repoRoot,
      tree: tree as never,
      parent: headCommit,
      message: "plumbing-only\n",
      authorName: "t",
      authorEmail: "t@t",
      committerName: "t",
      committerEmail: "t@t",
      timestampUnixSeconds: 1,
    });
    updateRefCas({
      repositoryRoot: repoRoot,
      ref: "refs/heads/main",
      newCommit: oid,
      expectedOldCommit: headCommit,
    });
    assert.equal(runGit(repoRoot, ["rev-parse", "refs/heads/main"]), oid);
    assert.equal(treeOf(repoRoot, oid), tree);
  });
});
