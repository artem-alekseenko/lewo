#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: generate one TA011 happy-path Event History fixture
 * using deterministic fake Activities (no real models/network).
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Usage:
 *   npm run build
 *   node scripts/generate-ta011-replay-fixture.cjs
 *   node scripts/generate-ta011-replay-fixture.cjs --force
 */

const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { TestWorkflowEnvironment } = require("@temporalio/testing");
const { Worker } = require("@temporalio/worker");

const ROOT = path.resolve(__dirname, "..");
const FIXTURES_DIR = path.join(ROOT, "test", "fixtures", "replay");
const WORKFLOWS_PATH = path.join(ROOT, "dist", "workflows", "index.js");
const NAMESPACE = "lewo-agent-dev";
const FILENAME = "run-task-ta011-happy.history.json";

const { startRunTaskWorkflow } = require("../dist/client/start.js");
const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
const {
  assertEventHistorySafe,
} = require("../dist/replay/event-history-safety.js");
const { TASK_QUEUES } = require("../dist/runtime/task-queues.js");
const {
  createTa011FakeActivities,
} = require("../dist-test/test/helpers/ta011-fake-pipeline.js");

function fail(message) {
  console.error(`generate-ta011-replay-fixture: ${message}`);
  process.exit(1);
}

function exportHistoryJson(address, namespace, workflowId, runId) {
  const res = spawnSync(
    "temporal",
    [
      "workflow",
      "show",
      "--workflow-id",
      workflowId,
      "--run-id",
      runId,
      "--namespace",
      namespace,
      "--address",
      address,
      "--output",
      "json",
    ],
    { encoding: "utf8", maxBuffer: 20 * 1024 * 1024 },
  );
  if (res.status !== 0) {
    fail(
      `temporal workflow show failed (exit ${res.status}): ${res.stderr || res.stdout}`,
    );
  }
  const parsed = JSON.parse(res.stdout);
  if (!parsed || !Array.isArray(parsed.events) || parsed.events.length === 0) {
    fail("temporal workflow show returned empty/invalid history JSON");
  }
  return `${JSON.stringify(parsed, null, 2)}\n`;
}

async function main() {
  const force = process.argv.includes("--force");
  const outPath = path.join(FIXTURES_DIR, FILENAME);
  if (fs.existsSync(outPath) && !force) {
    fail(`${FILENAME} already exists; pass --force to overwrite`);
  }
  if (!fs.existsSync(WORKFLOWS_PATH)) {
    fail("missing dist/workflows/index.js — run npm run build first");
  }
  if (!fs.existsSync(path.join(ROOT, "dist-test/test/helpers/ta011-fake-pipeline.js"))) {
    fail("missing dist-test helpers — run tsc -p tsconfig.test.json first");
  }

  const env = await TestWorkflowEnvironment.createLocal({
    server: { namespace: NAMESPACE },
  });
  try {
    const namespace = env.namespace ?? NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: WORKFLOWS_PATH,
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);
    const activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: fakes.workspaceActivities,
      }),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.executor,
        activities: fakes.executorActivities,
      }),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.validation,
        activities: fakes.validationActivities,
      }),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.reportValidator,
        activities: fakes.reportValidatorActivities,
      }),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.reviewer,
        activities: fakes.reviewerActivities,
      }),
    ];
    const runs = [orchWorker.run(), ...activityWorkers.map((w) => w.run())];
    try {
      const started = await startRunTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: "replay-repo-ta011",
          taskKey: "replay-task-ta011",
          baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
      );
      const handle = env.client.workflow.getHandle(started.workflowId);
      const result = await handle.result();
      if (result.outcome !== "ready_for_commit") {
        fail(`expected ready_for_commit, got ${result.outcome}`);
      }
      const json = exportHistoryJson(
        env.address,
        namespace,
        started.workflowId,
        started.runId,
      );
      try {
        assertEventHistorySafe(json, FILENAME);
      } catch (error) {
        fail(error instanceof Error ? error.message : String(error));
      }
      fs.mkdirSync(FIXTURES_DIR, { recursive: true });
      fs.writeFileSync(outPath, json, "utf8");
      console.log(
        `wrote ${FILENAME} workflowId=${started.workflowId} runId=${started.runId}`,
      );
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  } finally {
    await env.teardown();
  }
  console.log("generate-ta011-replay-fixture: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
