#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: regenerate committed Temporal Event History fixtures
 * from real RunTaskWorkflow executions.
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Export path: Temporal CLI `workflow show --output json` against the ephemeral
 * TestWorkflowEnvironment server (SDK historyToJSON is avoided because payload
 * metadata encodings from fetchHistory are not reliably proto3-JSON serializable
 * in SDK 1.21.1).
 *
 * Usage:
 *   npm run build
 *   node scripts/generate-replay-fixtures.cjs
 *   node scripts/generate-replay-fixtures.cjs --force   # overwrite existing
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

const { startRunTaskWorkflow } = require("../dist/client/start.js");
const { requestRunTaskCancellation } = require("../dist/client/cancel.js");
const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
const {
  assertEventHistorySafe,
} = require("../dist/replay/event-history-safety.js");

/** @type {Array<{ filename: string, repositoryKey: string, taskKey: string, requestCorrelationId: string }>} */
const SCENARIOS = [
  {
    filename: "run-task-cancel-scope-a.history.json",
    repositoryKey: "replay-repo-a",
    taskKey: "replay-task-a",
    requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  },
  {
    filename: "run-task-cancel-scope-b.history.json",
    repositoryKey: "replay-repo-b",
    taskKey: "replay-task-b",
    requestCorrelationId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
  },
];

function fail(message) {
  console.error(`generate-replay-fixtures: ${message}`);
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

async function generateOne(scenario, force) {
  const outPath = path.join(FIXTURES_DIR, scenario.filename);
  if (fs.existsSync(outPath) && !force) {
    fail(
      `${scenario.filename} already exists; pass --force to overwrite (never silent)`,
    );
  }

  // Independent environments so ordinary Workflow ID reuse is never required.
  const env = await TestWorkflowEnvironment.createLocal({
    server: { namespace: NAMESPACE },
  });
  try {
    const namespace = env.namespace ?? NAMESPACE;
    const options = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: WORKFLOWS_PATH,
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    const worker = await Worker.create(options);
    const workerRun = worker.run();

    try {
      const started = await startRunTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: scenario.repositoryKey,
          taskKey: scenario.taskKey,
          baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          requestCorrelationId: scenario.requestCorrelationId,
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
      );

      await requestRunTaskCancellation(env.client, started.workflowId);
      const json = exportHistoryJson(
        env.address,
        namespace,
        started.workflowId,
        started.runId,
      );

      // Shared semantic safety validation before write (FR-ORCH-019 / FR-ORCH-035).
      // Same validator as test:replay — inspects Base64-decoded Temporal payloads.
      try {
        assertEventHistorySafe(json, scenario.filename);
      } catch (error) {
        fail(
          error instanceof Error ? error.message : String(error),
        );
      }

      fs.mkdirSync(FIXTURES_DIR, { recursive: true });
      fs.writeFileSync(outPath, json, "utf8");
      console.log(
        `wrote ${scenario.filename} workflowId=${started.workflowId} runId=${started.runId}`,
      );
    } finally {
      worker.shutdown();
      await workerRun;
    }
  } finally {
    await env.teardown();
  }
}

async function main() {
  const force = process.argv.includes("--force");
  if (!fs.existsSync(WORKFLOWS_PATH)) {
    fail("missing dist/workflows/index.js — run npm run build first");
  }

  for (const scenario of SCENARIOS) {
    await generateOne(scenario, force);
  }
  console.log("generate-replay-fixtures: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
