#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: generate one TA012 happy-path Event History fixture
 * for CommitTaskWorkflow using a deterministic fake commit Activity (no real Git).
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Usage:
 *   npm run build
 *   npm exec -- tsc -p tsconfig.test.json
 *   node scripts/generate-ta012-replay-fixture.cjs
 *   node scripts/generate-ta012-replay-fixture.cjs --force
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
const FILENAME = "commit-task-ta012-happy.history.json";

const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
const {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} = require("../dist/workers/commit-worker-options.js");
const {
  assertEventHistorySafe,
} = require("../dist/replay/event-history-safety.js");
const { TASK_QUEUES } = require("../dist/runtime/task-queues.js");
const { buildCommitWorkflowId } = require("../dist/pure/commit-workflow-id.js");
const { ORDINARY_WORKFLOW_START_ID_POLICIES } = require("../dist/client/start.js");
const { COMMIT_TASK_WORKFLOW_NAME } = require("../dist/client/start-commit.js");
const { decodeCommitTaskInput } = require("../dist/decode/commit.js");

const SOURCE_RUN_ID = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const SCOPE =
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ";
const TREE = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BASE = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const COMMIT = "cccccccccccccccccccccccccccccccccccccccc";
const HEX32 = (b) => b.repeat(32);

function fail(message) {
  console.error(`generate-ta012-replay-fixture: ${message}`);
  process.exit(1);
}

function binding(label, hexByte) {
  const stem = Buffer.from(label).toString("hex").padEnd(64, "0").slice(0, 64);
  return {
    ref: `ar1.${stem}`,
    digest: `sha256:${HEX32(hexByte)}`,
  };
}

function buildReadyForCommit() {
  const report = binding("impl-report", "a1");
  const validationResult = binding("validation-passed", "b1");
  const evidenceItem = binding("evidence-1", "c1");
  const reviewBinding = binding("review-0-0", "e1");
  const evidenceDigest = `sha256:${HEX32("d1")}`;
  const impl = {
    status: "completed",
    report,
    executionScopeKey: SCOPE,
    taskKey: "demo-task",
    reportTaskId: "T012",
    requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
    logicalImplementationAttempt: 0,
    source: {
      kind: "validation",
      validationKind: "passed",
      validationResult,
      treeRevision: TREE,
    },
    validatedTreeRevision: TREE,
    reviewerEvidenceSet: {
      payload: {
        schemaVersion: "reviewer-evidence-set/1",
        items: [evidenceItem],
      },
      digest: evidenceDigest,
    },
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
  };
  const review = {
    verdict: "accepted",
    review: reviewBinding,
    executionScopeKey: SCOPE,
    reviewedEvidenceSetDigest: evidenceDigest,
    reviewedImplementationReport: report,
    reviewedTreeRevision: TREE,
    reviewedSnapshotId: `snap.${"1".repeat(64)}`,
    reviewedSnapshotContentDigest: `sha256:${HEX32("f1")}`,
    reviewedSnapshotAuthorizationDigest: `sha256:${HEX32("f2")}`,
    taskKey: "demo-task",
    requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
    logicalReviewAttempt: 0,
    renderAttempt: 0,
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
    blockingFindingCount: 0,
  };
  return {
    outcome: "ready_for_commit",
    executionScopeKey: SCOPE,
    taskKey: "demo-task",
    requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
    attempts: 0,
    implementation: impl,
    review,
    acceptedRevision: TREE,
  };
}

function createFakeCommitActivities() {
  return {
    async commitAcceptedRevision(input) {
      return {
        outcome: "committed",
        sourceWorkflowId: input.sourceWorkflowId,
        sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
        executionScopeKey: input.readyForCommit.executionScopeKey,
        taskKey: input.readyForCommit.taskKey,
        requestCorrelationId: input.readyForCommit.requestCorrelationId,
        acceptedRevision: input.readyForCommit.acceptedRevision,
        baseRevision: BASE,
        commitRevision: COMMIT,
        targetRef: "refs/heads/main",
        implementationReport: input.readyForCommit.implementation.report,
        review: input.readyForCommit.review.review,
        reviewedSnapshotId: input.readyForCommit.review.reviewedSnapshotId,
        reviewedSnapshotAuthorizationDigest:
          input.readyForCommit.review.reviewedSnapshotAuthorizationDigest,
        disposition: "created",
        checkoutSynchronization: { status: "synchronized" },
      };
    },
    async proveCheckedOutTargetCoherent() {
      return { coherent: true, status: "synchronized" };
    },
  };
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

  const env = await TestWorkflowEnvironment.createLocal({
    server: { namespace: NAMESPACE },
  });
  try {
    const namespace = env.namespace ?? NAMESPACE;
    const fakes = createFakeCommitActivities();
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: WORKFLOWS_PATH,
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);

    const commitOptions = buildCommitWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      activities: fakes,
    });
    assertCommitWorkerIsActivityOnly(commitOptions);
    const commitWorker = await Worker.create(commitOptions);

    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      const readyForCommit = buildReadyForCommit();
      const input = decodeCommitTaskInput({
        sourceWorkflowId: "lewo:v1:demo-repo:demo-task",
        sourceFirstExecutionRunId: SOURCE_RUN_ID,
        readyForCommit,
      });
      const workflowId = buildCommitWorkflowId(SOURCE_RUN_ID);
      const handle = await env.client.workflow.start(COMMIT_TASK_WORKFLOW_NAME, {
        taskQueue: TASK_QUEUES.orchestration,
        workflowId,
        args: [input],
        ...ORDINARY_WORKFLOW_START_ID_POLICIES,
      });
      const result = await handle.result();
      if (result.outcome !== "committed") {
        fail(`expected committed, got ${result.outcome}`);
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
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  } finally {
    await env.teardown();
  }
  console.log("generate-ta012-replay-fixture: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
