import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";

import { canonicalizeRunReviewerInput } from "../src/canonical/activity-input.js";
import {
  exportSnapshotToBranch,
  followUpEntry,
  formatWatchLine,
  featureOfPlan,
  runTaskWorkflowIdFor,
  summarizeReviewResult,
  wipBranchName,
} from "../src/client/development-watch.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeRunReviewerInput } from "../src/decode/reviewer-activity.js";
import { buildCorrectionInstruction } from "../src/executor/correction-instruction.js";
import {
  buildReviewerInstruction,
  parsePriorFindings,
} from "../src/reviewer/instruction.js";
import {
  buildCanonicalAcceptedReviewResultExample,
  inspectReviewResultBytes,
} from "../src/reviewer/result-protocol.js";
import { prepareReviewerFixture, reviewerHooks } from "./helpers/ta010-fixtures.js";

const encode = (value: unknown) => new TextEncoder().encode(JSON.stringify(value));

const priorReview = {
  schema_version: "1.0.0",
  task_id: "T010",
  policy_version: "1.0.0",
  verdict: "changes_required",
  summary: "One blocking finding.",
  findings: [
    {
      id: "F001",
      rule_id: "RV-CORE-001",
      severity: "high",
      category: "correctness",
      blocking: true,
      file: "src/scope.ts",
      line_start: 1,
      line_end: 2,
      problem: "Directory scopes with a dot are treated as files.",
      evidence: "isDirectoryScopePath checks only the last segment.",
      required_fix: "Use an explicit file/directory declaration.",
    },
  ],
  scope_violations: [],
  commands_reviewed: [],
  residual_risks: [],
  external_blockers: [],
};

describe("bounded review: reviewer input", () => {
  it("decodes optional finalReviewRound and priorReviewResult and rejects false flags", async () => {
    const f = await prepareReviewerFixture();
    const prior = { ref: f.implementation.report.ref, digest: f.implementation.report.digest };
    const decoded = decodeRunReviewerInput({ ...f.runInput, finalReviewRound: true, priorReviewResult: prior });
    assert.equal(decoded.finalReviewRound, true);
    assert.deepEqual(decoded.priorReviewResult, prior);
    assert.equal("finalReviewRound" in decodeRunReviewerInput(f.runInput), false);
    assert.throws(() => decodeRunReviewerInput({ ...f.runInput, finalReviewRound: false }), DecodeError);
  });

  it("keeps the canonical digest input unchanged when the new fields are absent", async () => {
    const f = await prepareReviewerFixture();
    const base = canonicalizeRunReviewerInput(f.runInput);
    assert.equal(base.includes("finalReviewRound"), false);
    assert.notEqual(canonicalizeRunReviewerInput({ ...f.runInput, finalReviewRound: true }), base);
  });
});

describe("bounded review: reviewer instruction", () => {
  it("always states the hard blocking threshold and acceptance sources", async () => {
    const f = await prepareReviewerFixture();
    const text = buildReviewerInstruction(f.runInput);
    assert.match(text, /BLOCKING THRESHOLD/);
    assert.match(text, /ACCEPTANCE SOURCES/);
    assert.match(text, /gate_gap:/);
    assert.match(text, /ORCHESTRATOR COMPLETION MARKS/);
    assert.doesNotMatch(text, /FINAL REVIEW ROUND/);
    assert.doesNotMatch(text, /RE-REVIEW AFTER CORRECTION/);
  });

  it("adds the final-round rule only when requested", async () => {
    const f = await prepareReviewerFixture();
    const text = buildReviewerInstruction({ ...f.runInput, finalReviewRound: true });
    assert.match(text, /FINAL REVIEW ROUND/);
    assert.match(text, /verdict MUST be "accepted" when no hard reason applies/);
  });

  it("lists prior findings for a re-review", async () => {
    const f = await prepareReviewerFixture();
    const findings = parsePriorFindings(encode(priorReview));
    const text = buildReviewerInstruction(f.runInput, { priorFindings: { kind: "loaded", findings } });
    assert.match(text, /RE-REVIEW AFTER CORRECTION/);
    assert.match(text, /F001 \[high, blocking\] src\/scope\.ts: Directory scopes with a dot/);
  });

  it("clips long prior finding text and tolerates missing findings", () => {
    const long = { ...priorReview, findings: [{ ...priorReview.findings[0], problem: "x".repeat(5000) }] };
    const [finding] = parsePriorFindings(encode(long));
    assert.ok(finding !== undefined && finding.problem.length < 700);
    assert.deepEqual(parsePriorFindings(encode({ verdict: "accepted" })), []);
    assert.throws(() => parsePriorFindings(new TextEncoder().encode("not json")));
  });
});

describe("bounded review: reviewer service", () => {
  it("passes prior findings from the artifact store to the model", async () => {
    const f = await prepareReviewerFixture();
    const prior = f.artifactStore.publish({
      executionScopeKey: f.scope,
      logicalIdentity: "bounded-review:prior",
      bytes: encode(priorReview),
    });
    await f.reviewer.runReviewer({ ...f.runInput, priorReviewResult: prior }, reviewerHooks(f.scope));
    assert.match(f.fakeModel.lastInstruction ?? "", /Directory scopes with a dot are treated as files/);
  });

  it("continues without prior findings when the binding digest does not match", async () => {
    const f = await prepareReviewerFixture();
    const prior = f.artifactStore.publish({
      executionScopeKey: f.scope,
      logicalIdentity: "bounded-review:prior-bad",
      bytes: encode(priorReview),
    });
    await f.reviewer.runReviewer(
      { ...f.runInput, priorReviewResult: { ...prior, digest: f.implementation.report.digest } },
      reviewerHooks(f.scope),
    );
    assert.match(f.fakeModel.lastInstruction ?? "", /Prior review findings are unavailable/);
  });
});

describe("bounded review: severity model", () => {
  const accepted = buildCanonicalAcceptedReviewResultExample({ reportTaskId: "T010", policyVersion: "1.0.0" });

  it("accepts a review with a non-blocking medium finding", () => {
    const result = inspectReviewResultBytes(encode(accepted));
    assert.equal(result.productionValid, true, result.firstRejectionMessage ?? "");
  });

  it("rejects a medium finding marked blocking", () => {
    const findings = (accepted.findings as Record<string, unknown>[]).map((f) => ({ ...f, blocking: true }));
    const result = inspectReviewResultBytes(encode({ ...accepted, findings }));
    assert.equal(result.productionValid, false);
  });
});

describe("bounded review: correction instruction", () => {
  it("asks to fix the class of defect, not only the example", async () => {
    const f = await prepareReviewerFixture();
    const text = buildCorrectionInstruction({
      correction: {
        workspaceRef: f.workspaceRef as never,
        executionScopeKey: f.scope,
        taskKey: "demo-task",
        requestCorrelationId: f.correlation,
        logicalImplementationAttempt: 1,
        renderAttempt: 0,
        agentPolicyVersion: "1.0.0",
        trigger: {
          kind: "changes_required",
          implementationReport: f.implementation.report,
          reviewResult: f.implementation.report,
        },
      },
      evidenceTexts: { primary: "{}", secondary: "{}" },
    });
    assert.match(text, /Fix the class of defect/);
  });
});

describe("development watch helpers", () => {
  it("derives the RunTask workflow id from the campaign id", () => {
    assert.equal(
      runTaskWorkflowIdFor("lewo:development:v1:lewo:abc", "t003"),
      "lewo:development-task:v1:lewo:abc:t003",
    );
  });

  it("takes the feature from the bound plan, not from the checked-out branch", () => {
    assert.equal(featureOfPlan("specs/032-three-fixes/tasks.md"), "032-three-fixes");
    assert.throws(() => featureOfPlan("tasks.md"));
  });

  it("formats a compact progress line", () => {
    const line = formatWatchLine(
      {
        campaignStage: "TASK_RUNNING",
        activeTaskKey: "t003",
        completedCount: 2,
        pauseReason: null,
        taskStage: "REVIEW_RUNNING",
        correctionAttempts: 1,
        reviewAttempt: 1,
      },
      new Date("2026-11-16T10:00:00"),
    );
    assert.equal(line, "10:00:00 TASK_RUNNING task=t003 stage=REVIEW_RUNNING review#2 corrections=1 accepted=2");
  });

  it("summarizes reviews and records follow-ups only for accepted ones", () => {
    assert.match(summarizeReviewResult(encode(priorReview)), /changes_required[\s\S]*F001 high BLOCKING/);
    assert.equal(followUpEntry(encode(priorReview)), null);
    const accepted = buildCanonicalAcceptedReviewResultExample({ reportTaskId: "T003", policyVersion: "1.0.0" });
    const entry = followUpEntry(encode(accepted));
    assert.match(entry ?? "", /^## T003/);
    assert.match(entry ?? "", /\[medium\]/);
    assert.equal(followUpEntry(encode({ ...accepted, findings: [], residual_risks: [] })), null);
  });

  it("names wip branches by feature, task and scope", () => {
    assert.equal(wipBranchName("006-x", "t003", "ABCDEFGHIJK"), "wip/006-x/t003-abcdefgh");
  });

  it("exports a snapshot tar as a verified commit on a new branch", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-watch-"));
    const git = (args: string[], cwd = root) => execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
    git(["init", "-q", "-b", "main"]);
    fs.writeFileSync(path.join(root, "a.txt"), "one\n");
    git(["add", "-A"]);
    git(["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    const base = git(["rev-parse", "HEAD"]);

    const staging = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-watch-tree-"));
    fs.writeFileSync(path.join(staging, "a.txt"), "two\n");
    fs.writeFileSync(path.join(staging, "b.txt"), "new\n");
    const tar = path.join(os.tmpdir(), `lewo-watch-${process.pid}.tar`);
    execFileSync("tar", ["-cf", tar, "a.txt", "b.txt"], { cwd: staging });
    const index = path.join(staging, ".index");
    const env = { ...process.env, GIT_INDEX_FILE: index, GIT_WORK_TREE: staging };
    execFileSync("git", ["add", "-A", "a.txt", "b.txt"], { cwd: root, env });
    const expectedTree = execFileSync("git", ["write-tree"], { cwd: root, env, encoding: "utf8" }).trim();

    exportSnapshotToBranch({
      repositoryRoot: root,
      snapshotTarPath: tar,
      baseRevision: base,
      expectedTreeRevision: expectedTree,
      branch: "wip/f/t001-abc",
      message: "wip",
    });
    assert.equal(git(["rev-parse", "wip/f/t001-abc^{tree}"]), expectedTree);
    assert.equal(git(["rev-parse", "wip/f/t001-abc~1"]), base);
    assert.equal(git(["worktree", "list"]).split("\n").length, 1);

    assert.throws(() =>
      exportSnapshotToBranch({
        repositoryRoot: root,
        snapshotTarPath: tar,
        baseRevision: base,
        expectedTreeRevision: "0".repeat(40),
        branch: "wip/f/t001-bad",
        message: "wip",
      }),
    );
    assert.equal(git(["branch", "--list", "wip/f/t001-bad"]), "");
  });
});
