import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import type { RunExecutorInput } from "../src/contracts/executor.js";
import { createTa011FakeActivities } from "./helpers/ta011-fake-pipeline.js";
import { workspaceRef } from "./helpers/ta011-fixtures.js";

const SCOPE = brandExecutionScopeKey(
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
);

function executorInput(attempt: number): RunExecutorInput {
  return {
    workspaceRef: workspaceRef("ws-pause"),
    executionScopeKey: SCOPE,
    taskKey: "pause-task",
    requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
    logicalImplementationAttempt: attempt,
    renderAttempt: 0,
    agentPolicyVersion: "1.0.0",
  };
}

describe("TA011 fake pipeline pause control", () => {
  it("waitUntilPaused before first pause resolves when that pause is entered", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    let entered = false;
    const waiting = fakes.control.waitUntilPaused().then(() => {
      entered = true;
    });
    assert.equal(entered, false);

    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await waiting;
    assert.equal(entered, true);
    assert.equal(fakes.counters.executorSpawns, 1);

    fakes.control.releasePause();
    const result = await run;
    assert.equal(result.kind, "draft_ready");
  });

  it("waitUntilPaused after pause already entered resolves immediately", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPauseCount(1);

    let resolved = false;
    await fakes.control.waitUntilPaused().then(() => {
      resolved = true;
    });
    assert.equal(resolved, true);

    fakes.control.releasePause();
    await run;
  });

  it("releasePause unblocks the currently paused Activity", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPaused();

    let settled = false;
    const tracked = run.then((r) => {
      settled = true;
      return r;
    });
    await Promise.resolve();
    assert.equal(settled, false);

    fakes.control.releasePause();
    const result = await tracked;
    assert.equal(settled, true);
    assert.equal(result.kind, "draft_ready");
  });

  it("waitUntilPauseCount(1) matches waitUntilPaused for the first occurrence", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPauseCount(1);
    fakes.control.releasePause();
    await run;
  });

  it("after release + second arm, waitUntilPauseCount(2) waits for the second pause", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");

    const first = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPauseCount(1);
    fakes.control.releasePause();
    await first;

    let secondPauseSeen = false;
    const waitingSecond = fakes.control.waitUntilPauseCount(2).then(() => {
      secondPauseSeen = true;
    });
    assert.equal(secondPauseSeen, false);

    const second = fakes.executorActivities.runExecutor(executorInput(1));
    await waitingSecond;
    assert.equal(secondPauseSeen, true);

    fakes.control.releasePause();
    await second;
  });

  it("second occurrence resolves exactly when the second pause is entered", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");

    const first = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPauseCount(1);
    fakes.control.releasePause();
    await first;

    const order: string[] = [];
    const waiting = fakes.control.waitUntilPauseCount(2).then(() => {
      order.push("waiter");
    });

    const second = fakes.executorActivities.runExecutor(executorInput(1)).then((r) => {
      order.push("activity-done");
      return r;
    });

    await waiting;
    assert.deepEqual(order, ["waiter"]);

    fakes.control.releasePause();
    await second;
    assert.deepEqual(order, ["waiter", "activity-done"]);
  });

  it("releasePause before any active pause does not skip a future pause", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    fakes.control.releasePause();
    fakes.control.releasePause();

    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await fakes.control.waitUntilPauseCount(1);

    let settled = false;
    const tracked = run.then((r) => {
      settled = true;
      return r;
    });
    await Promise.resolve();
    assert.equal(
      settled,
      false,
      "future pause must still block despite prior no-op releases",
    );

    fakes.control.releasePause();
    await tracked;
  });

  it("waitUntilPauseCount rejects non-positive / non-integer counts synchronously", () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    assert.throws(() => fakes.control.waitUntilPauseCount(0), TypeError);
    assert.throws(() => fakes.control.waitUntilPauseCount(-1), TypeError);
    assert.throws(() => fakes.control.waitUntilPauseCount(1.5), TypeError);
    assert.throws(() => fakes.control.waitUntilPauseCount(NaN), TypeError);
  });

  it("multiple waiters for the same or lower count all resolve safely", async () => {
    const fakes = createTa011FakeActivities("pause_during_executor");
    const a = fakes.control.waitUntilPauseCount(1);
    const b = fakes.control.waitUntilPauseCount(1);
    const c = fakes.control.waitUntilPaused();

    const run = fakes.executorActivities.runExecutor(executorInput(0));
    await Promise.all([a, b, c]);

    // Lower-than-current counts resolve immediately after the first pause.
    await fakes.control.waitUntilPauseCount(1);

    fakes.control.releasePause();
    await run;
  });
});
