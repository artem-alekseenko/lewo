import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  applyDevelopmentReset,
  developmentResetRefusals,
  planDevelopmentReset,
  type DevelopmentResetState,
} from "../src/client/development-reset.js";

const FINISHED: DevelopmentResetState = {
  openWorkflowIds: [],
  runtimeState: "absent",
};

const KEPT_FILES = [
  "incidents/one.md",
  "followups/031.md",
  "model-runtime-profile/current.json",
  "cap/reviewer-provider-state/codex-home/config.toml",
  "personal-copy/temporal.db",
];

function write(root: string, relative: string, text: string): void {
  const target = path.join(root, relative);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  fs.writeFileSync(target, text);
}

function fixture() {
  const base = fs.realpathSync(
    fs.mkdtempSync(path.join(os.tmpdir(), "lewo-reset-")),
  );
  const repositoryRoot = path.join(base, "repo");
  const storageRoot = path.join(base, "storage");
  fs.mkdirSync(repositoryRoot);
  const git = (cwd: string, ...args: string[]) =>
    execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8" });
  git(repositoryRoot, "init", "-q");
  write(repositoryRoot, "note.txt", "one\n");
  git(repositoryRoot, "add", ".");
  git(
    repositoryRoot,
    "-c", "user.name=Test",
    "-c", "user.email=test@example.invalid",
    "commit", "-q", "-m", "init",
  );
  for (const file of KEPT_FILES) {
    write(storageRoot, file, `kept ${file}\n`);
  }
  write(storageRoot, "runs/a/result.json", "{}\n");
  write(storageRoot, "runtime/target-ref", "refs/heads/x\n");
  write(storageRoot, "cap/artifacts/runs/a/report.md", "report\n");
  write(storageRoot, "cap/reviewer-views/runs/a/view/note.txt", "view\n");
  fs.chmodSync(path.join(storageRoot, "cap/reviewer-views/runs/a/view"), 0o500);
  const outside = path.join(base, "outside.txt");
  fs.writeFileSync(outside, "outside\n");
  fs.symlinkSync(outside, path.join(storageRoot, "runs/a/link"));
  const worktree = path.join(storageRoot, "cap/workspaces/runs/a/wt0");
  git(repositoryRoot, "worktree", "add", "-q", "--detach", worktree);
  return { repositoryRoot, storageRoot, worktree, outside, git };
}

describe("development:reset", () => {
  it("lists what it deletes and keeps, and changes nothing", () => {
    const f = fixture();
    const plan = planDevelopmentReset(f);
    assert.deepEqual(plan.delete, [
      "cap/artifacts",
      "cap/reviewer-views",
      "cap/workspaces",
      "runs",
      "runtime",
    ]);
    assert.deepEqual(
      plan.keep.map((entry) => entry.path),
      [
        "cap/reviewer-provider-state",
        "followups",
        "incidents",
        "model-runtime-profile",
        "personal-copy",
      ],
    );
    assert.deepEqual(plan.worktrees, [{ path: f.worktree, changedFiles: 0 }]);
    assert.deepEqual(developmentResetRefusals(plan, FINISHED), []);
    assert.equal(fs.existsSync(path.join(f.storageRoot, "runs/a/result.json")), true);
  });

  it("deletes only the approved list and keeps the other files byte-identical", () => {
    const f = fixture();
    const plan = planDevelopmentReset(f);
    let temporalResets = 0;
    applyDevelopmentReset({
      plan,
      approvedDigest: plan.digest,
      state: FINISHED,
      repositoryRoot: f.repositoryRoot,
      resetTemporalHistory: () => {
        temporalResets += 1;
      },
    });
    assert.equal(temporalResets, 1);
    for (const relative of plan.delete) {
      assert.equal(fs.existsSync(path.join(f.storageRoot, relative)), false, relative);
    }
    for (const file of KEPT_FILES) {
      assert.equal(
        fs.readFileSync(path.join(f.storageRoot, file), "utf8"),
        `kept ${file}\n`,
      );
    }
    assert.equal(fs.readFileSync(f.outside, "utf8"), "outside\n");
    assert.equal(
      f.git(f.repositoryRoot, "worktree", "list", "--porcelain").includes(f.worktree),
      false,
    );
  });

  it("refuses an open campaign, a running runtime, unsaved work and another list", () => {
    const f = fixture();
    const assertRefused = (
      state: DevelopmentResetState,
      message: RegExp,
      digest?: string,
    ) => {
      const plan = planDevelopmentReset(f);
      assert.throws(
        () =>
          applyDevelopmentReset({
            plan,
            approvedDigest: digest ?? plan.digest,
            state,
            repositoryRoot: f.repositoryRoot,
            resetTemporalHistory: () => assert.fail("must not reset Temporal"),
          }),
        message,
      );
      assert.equal(fs.existsSync(path.join(f.storageRoot, "runs/a/result.json")), true);
    };
    // A paused campaign is also an open Workflow.
    assertRefused(
      { ...FINISHED, openWorkflowIds: ["lewo:devrun:v1:demo"] },
      /not finished: lewo:devrun:v1:demo/,
    );
    assertRefused({ ...FINISHED, runtimeState: "valid" }, /runtime is not stopped/);
    assertRefused({ ...FINISHED, runtimeState: "unreadable" }, /runtime is not stopped/);
    const approvedEarlier = planDevelopmentReset(f).digest;
    write(f.worktree, "unsaved.txt", "work\n");
    assertRefused(FINISHED, /unsaved work/);
    assertRefused(FINISHED, /approved list differs/, approvedEarlier);
  });

  it("deletes no file when the Temporal reset fails", () => {
    const f = fixture();
    const plan = planDevelopmentReset(f);
    assert.throws(
      () =>
        applyDevelopmentReset({
          plan,
          approvedDigest: plan.digest,
          state: FINISHED,
          repositoryRoot: f.repositoryRoot,
          resetTemporalHistory: () => {
            throw new Error("docker is not available");
          },
        }),
      /docker is not available/,
    );
    assert.equal(fs.existsSync(path.join(f.storageRoot, "runs/a/result.json")), true);
    assert.equal(fs.existsSync(f.worktree), true);
  });
});
