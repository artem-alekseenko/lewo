/**
 * TA030 replay compatibility notes exercised by the committed history corpus.
 *
 * New campaigns record patched("ta030-resource-budget-v1"),
 * patched("ta030-run-task-resource-usage-v1"), and
 * patched("ta030-current-orchestration-policy-v1"). Pre-TA030 fixtures lack
 * those markers, so replay must not manufacture budget policy, the extra pass,
 * or current-policy start authority.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import { describe, it } from "node:test";
import { extractWorkflowExecutionStartedInput } from "../../src/replay/event-history-safety.js";
import {
  listCommittedReplayHistoryFilenames,
  resolveReplayFixturePath,
} from "../helpers/replay-fixtures.js";

function startedInput(filename: string): Record<string, unknown> {
  const history = JSON.parse(
    fs.readFileSync(resolveReplayFixturePath(filename), "utf8"),
  ) as unknown;
  const input = extractWorkflowExecutionStartedInput(history);
  assert.ok(input !== null && typeof input === "object");
  return input as Record<string, unknown>;
}

describe("TA030 replay compatibility (76a/76b/74/75)", () => {
  it("74/75. committed histories do not freeze TA030 budget policy", () => {
    const dirFilenames = listCommittedReplayHistoryFilenames();
    assert.ok(dirFilenames.length > 0);
    for (const filename of dirFilenames) {
      const raw = fs.readFileSync(resolveReplayFixturePath(filename), "utf8");
      assert.equal(raw.includes("campaign-resource-budget/1"), false);
      assert.equal(raw.includes("resource_budget_exhausted"), false);
      assert.equal(raw.includes("resource_accounting_unproven"), false);
    }
  });

  it("B5. committed histories do not freeze RunTask resourceUsage", () => {
    for (const filename of listCommittedReplayHistoryFilenames()) {
      const raw = fs.readFileSync(resolveReplayFixturePath(filename), "utf8");
      assert.equal(raw.includes("run-task-resource-usage/1"), false);
    }
  });

  it("L6. committed histories do not freeze current-policy patch authority", () => {
    for (const filename of listCommittedReplayHistoryFilenames()) {
      const raw = fs.readFileSync(resolveReplayFixturePath(filename), "utf8");
      assert.equal(raw.includes("ta030-current-orchestration-policy-v1"), false);
    }
  });

  it("76b/L1. committed RunTask histories freeze orchestrationPolicyVersion 1.0.0", () => {
    const runTask = startedInput("run-task-ta011-happy.history.json");
    assert.equal(runTask.orchestrationPolicyVersion, "1.0.0");
    const cancelA = startedInput("run-task-cancel-scope-a.history.json");
    assert.equal(cancelA.orchestrationPolicyVersion, "1.0.0");
  });

  it("L2. committed DevelopmentRun initial history freezes 1.0.0", () => {
    const started = startedInput("development-run-ta016-ready.history.json");
    assert.equal(started.orchestrationPolicyVersion, "1.0.0");
  });

  it("L3. committed DevelopmentRun Continue-As-New history freezes 1.0.0", () => {
    const continuation = startedInput(
      "development-run-ta017-can-continuation.history.json",
    );
    assert.equal(continuation.orchestrationPolicyVersion, "1.0.0");
  });
});
