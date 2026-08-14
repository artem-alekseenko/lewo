#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: generate one TA018 happy-path Event History fixture
 * for RemotePublicationWorkflow using a deterministic fake publish Activity.
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Usage:
 *   npm run build
 *   npm exec -- tsc -p tsconfig.test.json
 *   node scripts/generate-ta018-replay-fixture.cjs
 *   node scripts/generate-ta018-replay-fixture.cjs --force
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
const FILENAME = "remote-publication-ta018-happy.history.json";

const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
const {
  assertPublisherWorkerIsActivityOnly,
  buildPublisherWorkerOptions,
} = require("../dist/workers/publisher-worker-options.js");
const {
  assertEventHistorySafe,
} = require("../dist/replay/event-history-safety.js");
const { TASK_QUEUES } = require("../dist/runtime/task-queues.js");
const {
  buildRemotePublicationWorkflowId,
} = require("../dist/pure/publication-workflow-id.js");
const { ORDINARY_WORKFLOW_START_ID_POLICIES } = require("../dist/client/start.js");
const {
  REMOTE_PUBLICATION_WORKFLOW_NAME,
} = require("../dist/client/start-publication.js");
const {
  decodeRemotePublicationInput,
} = require("../dist/decode/publication.js");

const PLAN_DIGEST =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const REV = "cccccccccccccccccccccccccccccccccccccccc";
const SOURCE_WF =
  "lewo:development:v1:demo-repo:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

function fail(message) {
  console.error(`generate-ta018-replay-fixture: ${message}`);
  process.exit(1);
}

function buildCompleted() {
  return {
    schemaVersion: "development-run-result/1",
    outcome: "completed",
    planDigest: PLAN_DIGEST,
    sourceRepositoryKey: "demo-repo",
    planSourceRevision: REV,
    sourcePlanLocator: "specs/tasks.md",
    executionBaseRevision: REV,
    completed: [
      {
        planDigest: PLAN_DIGEST,
        taskKey: "t001",
        definitionDigest:
          "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        acceptedRevision: REV,
        committedRevision: REV,
        sourceRunTaskWorkflowId: "lewo:run:v1:demo-repo:t001",
        sourceRunTaskFirstExecutionRunId:
          "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        commitWorkflowId: "lewo:commit:v1:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      },
    ],
  };
}

function exportHistoryJson(address, namespace, workflowId, runId) {
  const result = spawnSync(
    "temporal",
    [
      "workflow",
      "show",
      "--address",
      address,
      "--namespace",
      namespace,
      "--workflow-id",
      workflowId,
      "--run-id",
      runId,
      "--output",
      "json",
    ],
    { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 },
  );
  if (result.status !== 0) {
    fail(
      `temporal workflow show failed (exit ${result.status}): ${result.stderr || result.stdout}`,
    );
  }
  const raw = (result.stdout ?? "").trim();
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch {
    fail("temporal workflow show returned empty/invalid history JSON");
  }
  return `${JSON.stringify(parsed, null, 2)}\n`;
}

async function main() {
  const force = process.argv.includes("--force");
  const outPath = path.join(FIXTURES_DIR, FILENAME);
  if (fs.existsSync(outPath) && !force) {
    console.log(`exists ${FILENAME} (pass --force to overwrite)`);
    return;
  }
  if (!fs.existsSync(WORKFLOWS_PATH)) {
    fail("missing dist/workflows/index.js — run npm run build first");
  }

  const env = await TestWorkflowEnvironment.createLocal({
    server: { namespace: NAMESPACE },
  });
  try {
    const namespace = env.namespace ?? NAMESPACE;
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: WORKFLOWS_PATH,
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);

    const fakes = {
      async publishRemoteRevision(raw) {
        const input = decodeRemotePublicationInput(raw);
        return {
          schemaVersion: "remote-publication-result/1",
          outcome: "published",
          sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
          planDigest: input.developmentRunResult.planDigest,
          sourceRepositoryKey: input.developmentRunResult.sourceRepositoryKey,
          publicationRevision: input.developmentRunResult.executionBaseRevision,
          publicationMode: input.publicationMode,
          remoteRef: "refs/heads/publish",
          pushDisposition: "created",
        };
      },
    };
    const pubOptions = buildPublisherWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      activities: fakes,
    });
    assertPublisherWorkerIsActivityOnly(pubOptions);
    const pubWorker = await Worker.create(pubOptions);

    const runs = [orchWorker.run(), pubWorker.run()];
    try {
      const input = decodeRemotePublicationInput({
        sourceDevelopmentRunWorkflowId: SOURCE_WF,
        developmentRunResult: buildCompleted(),
        publicationMode: "push",
      });
      const workflowId = buildRemotePublicationWorkflowId({
        sourceRepositoryKey: "demo-repo",
        planDigest: PLAN_DIGEST,
        publicationRevision: REV,
        publicationMode: "push",
      });
      const handle = await env.client.workflow.start(
        REMOTE_PUBLICATION_WORKFLOW_NAME,
        {
          taskQueue: TASK_QUEUES.orchestration,
          workflowId,
          args: [input],
          ...ORDINARY_WORKFLOW_START_ID_POLICIES,
        },
      );
      const result = await handle.result();
      if (result.outcome !== "published") {
        fail(`expected published, got ${result.outcome}`);
      }
      const json = exportHistoryJson(
        env.address,
        namespace,
        handle.workflowId,
        handle.firstExecutionRunId,
      );
      try {
        assertEventHistorySafe(json, FILENAME);
      } catch (error) {
        fail(error instanceof Error ? error.message : String(error));
      }
      fs.mkdirSync(FIXTURES_DIR, { recursive: true });
      fs.writeFileSync(outPath, json, "utf8");
      console.log(
        `wrote ${FILENAME} workflowId=${handle.workflowId} runId=${handle.firstExecutionRunId}`,
      );
    } finally {
      orchWorker.shutdown();
      pubWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  } finally {
    await env.teardown();
  }
  console.log("generate-ta018-replay-fixture: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
