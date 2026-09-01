#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: generate TA017 DevelopmentRunWorkflow Event History
 * fixtures that prove Continue-As-New (two-task campaign).
 *
 * Writes:
 *   - development-run-ta017-can-source.history.json
 *       First Run: initial input → RunTask → CommitTask → TrustedTaskCompletion
 *       → WorkflowExecutionContinuedAsNew with compact DevelopmentRunCheckpoint
 *   - development-run-ta017-can-continuation.history.json
 *       Second Run in the same chain: checkpoint input → second task → completed
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Usage:
 *   npm run build
 *   npm exec -- tsc -p tsconfig.test.json
 *   node scripts/generate-ta017-replay-fixture.cjs
 *   node scripts/generate-ta017-replay-fixture.cjs --force
 *
 * NOTE: Do NOT overwrite the TA016 Ready fixture with this tool. TA016 replay
 * remains regression evidence for the unpatched ReadyForExplicitCommit path.
 */

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { TestWorkflowEnvironment } = require("@temporalio/testing");
const { Worker } = require("@temporalio/worker");

const ROOT = path.resolve(__dirname, "..");
const FIXTURES_DIR = path.join(ROOT, "test", "fixtures", "replay");
const WORKFLOWS_PATH = path.join(ROOT, "dist", "workflows", "index.js");
const NAMESPACE = "lewo-agent-dev";
const SOURCE_FILENAME = "development-run-ta017-can-source.history.json";
const CONTINUATION_FILENAME =
  "development-run-ta017-can-continuation.history.json";
const LEGACY_AUTONOMOUS = "development-run-ta017-autonomous.history.json";

const REPO_KEY = "ta017-replay";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const FROZEN_SENTINEL = "TA017_REPLAY_FROZEN_SENTINEL";
const FIXED_CORRELATION = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
const {
  buildCommitWorkerOptions,
  assertCommitWorkerIsActivityOnly,
} = require("../dist/workers/commit-worker-options.js");
const {
  assertEventHistorySafe,
} = require("../dist/replay/event-history-safety.js");
const { TASK_QUEUES } = require("../dist/runtime/task-queues.js");
const {
  DEVELOPMENT_RUN_WORKFLOW_NAME,
  DEVELOPMENT_RUN_START_ID_POLICIES,
} = require("../dist/client/start-development-run.js");
const {
  decodeDevelopmentRunInput,
} = require("../dist/decode/development-run.js");
const {
  bindTrustedPlanWithRegistry,
} = require("../dist/plan/bind.js");
const { createPlanActivities } = require("../dist/plan/activities.js");
const {
  buildDevelopmentRunWorkflowId,
} = require("../dist/pure/development-run-workflow-id.js");
const {
  ConfigRepositoryRegistry,
} = require("../dist/workspace/repository-registry.js");
const {
  createTa011FakeActivities,
} = require("../dist-test/test/helpers/ta011-fake-pipeline.js");
const {
  createTa017FakeCommitActivities,
} = require("../dist-test/test/helpers/ta017-fake-commit.js");

function fail(message) {
  console.error(`generate-ta017-replay-fixture: ${message}`);
  process.exit(1);
}

function runGit(cwd, args) {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    fail(`git ${args.join(" ")} failed: ${result.stderr || result.stdout}`);
  }
  return (result.stdout ?? "").trim();
}

function makeReplayPlanRepo() {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta017-replay-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta017-replay@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA017 Replay"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);

  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  // Two independent tasks so the first Run Continue-As-New's after the first
  // TrustedTaskCompletion (genuine TA017 CAN evidence).
  fs.writeFileSync(
    abs,
    [
      "# Tasks",
      "",
      "## Phase 1: Test",
      "",
      `- [ ] T001 Replay CAN first ${FROZEN_SENTINEL} (depends: none)`,
      `- [ ] T002 Replay CAN second ${FROZEN_SENTINEL} (depends: none)`,
      "",
    ].join("\n"),
  );
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "ta017 replay two-task plan"]);
  const revision = runGit(repoRoot, ["rev-parse", "HEAD"]);

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  return { repoRoot, revision, registry };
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

function payloadTexts(events) {
  const texts = [];
  for (const event of events) {
    const attrs =
      event.workflowExecutionContinuedAsNewEventAttributes ||
      event.workflowExecutionStartedEventAttributes ||
      event.startChildWorkflowExecutionInitiatedEventAttributes ||
      {};
    const payloads =
      attrs.input?.payloads ||
      attrs.result?.payloads ||
      [];
    for (const p of payloads) {
      if (typeof p?.data === "string") {
        try {
          texts.push(Buffer.from(p.data, "base64").toString("utf8"));
        } catch {
          // ignore non-utf8
        }
      }
    }
  }
  return texts.join("\n");
}

function assertSourceHistory(json) {
  try {
    assertEventHistorySafe(json, SOURCE_FILENAME);
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
  if (json.includes(FROZEN_SENTINEL)) {
    fail(`source history must not contain frozen sentinel ${FROZEN_SENTINEL}`);
  }
  if (!json.includes("CommitTaskWorkflow")) {
    fail("source history must include CommitTaskWorkflow child");
  }
  if (!json.includes("RunTaskWorkflow")) {
    fail("source history must include RunTaskWorkflow child");
  }
  if (!json.includes("core_patch")) {
    fail("source history must include Temporal core_patch marker for TA017");
  }
  if (!json.includes("EVENT_TYPE_WORKFLOW_EXECUTION_CONTINUED_AS_NEW")) {
    fail("source history must include WorkflowExecutionContinuedAsNew");
  }
  const decoded = payloadTexts(JSON.parse(json).events);
  if (!decoded.includes("development-run-checkpoint/1")) {
    fail(
      "source history CAN payload must include DevelopmentRunCheckpoint schemaVersion",
    );
  }
  if (decoded.includes(FROZEN_SENTINEL)) {
    fail("decoded payloads must not contain full task sentinel");
  }
}

function assertContinuationHistory(json) {
  try {
    assertEventHistorySafe(json, CONTINUATION_FILENAME);
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
  if (json.includes(FROZEN_SENTINEL)) {
    fail(
      `continuation history must not contain frozen sentinel ${FROZEN_SENTINEL}`,
    );
  }
  if (!json.includes("CommitTaskWorkflow")) {
    fail("continuation history must include CommitTaskWorkflow child");
  }
  if (!json.includes("RunTaskWorkflow")) {
    fail("continuation history must include RunTaskWorkflow child");
  }
  const decoded = payloadTexts(JSON.parse(json).events);
  if (!decoded.includes("development-run-checkpoint/1")) {
    fail("continuation input must be DevelopmentRunCheckpoint");
  }
  if (
    json.includes("EVENT_TYPE_WORKFLOW_EXECUTION_CONTINUED_AS_NEW")
  ) {
    fail("continuation history must not Continue-As-New again");
  }
}

async function main() {
  const force = process.argv.includes("--force");
  const sourcePath = path.join(FIXTURES_DIR, SOURCE_FILENAME);
  const continuationPath = path.join(FIXTURES_DIR, CONTINUATION_FILENAME);
  if (
    (fs.existsSync(sourcePath) || fs.existsSync(continuationPath)) &&
    !force
  ) {
    fail(
      `${SOURCE_FILENAME} and/or ${CONTINUATION_FILENAME} already exist; pass --force to overwrite`,
    );
  }
  if (!fs.existsSync(WORKFLOWS_PATH)) {
    fail("missing dist/workflows/index.js — run npm run build first");
  }
  if (
    !fs.existsSync(
      path.join(ROOT, "dist-test/test/helpers/ta011-fake-pipeline.js"),
    ) ||
    !fs.existsSync(
      path.join(ROOT, "dist-test/test/helpers/ta017-fake-commit.js"),
    )
  ) {
    fail("missing dist-test helpers — run tsc -p tsconfig.test.json first");
  }

  const { repoRoot, revision, registry } = makeReplayPlanRepo();
  const env = await TestWorkflowEnvironment.createLocal({
    server: { namespace: NAMESPACE },
  });
  try {
    const namespace = env.namespace ?? NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const planActs = createPlanActivities(registry);
    const commitFakes = createTa017FakeCommitActivities({
      initialBaseRevision: revision,
    });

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
      activities: commitFakes.activities,
    });
    assertCommitWorkerIsActivityOnly(commitOptions);

    const activityWorkers = [
      await Worker.create(commitOptions),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
          assertDevelopmentRuntimeIdentity: planActs.assertDevelopmentRuntimeIdentity,
        },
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
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
        },
        registry,
      );
      const input = decodeDevelopmentRunInput({
        plan,
        executionBaseRevision: revision,
        runTaskRequestCorrelationId: FIXED_CORRELATION,
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
      });
      const workflowId = buildDevelopmentRunWorkflowId(
        plan.sourceRepositoryKey,
        plan.planDigest,
      );
      const handle = await env.client.workflow.start(
        DEVELOPMENT_RUN_WORKFLOW_NAME,
        {
          taskQueue: TASK_QUEUES.orchestration,
          workflowId,
          args: [input],
          ...DEVELOPMENT_RUN_START_ID_POLICIES,
        },
      );
      const result = await handle.result();
      if (result.outcome !== "completed") {
        fail(`expected completed, got ${JSON.stringify(result.outcome)}`);
      }
      if (!Array.isArray(result.completed) || result.completed.length !== 2) {
        fail(`expected 2 completions, got ${result.completed?.length}`);
      }

      const firstRunId = handle.firstExecutionRunId;
      const desc = await handle.describe();
      const finalRunId = desc.runId;
      if (finalRunId === firstRunId) {
        fail("expected Continue-As-New (final runId must differ from first)");
      }

      const sourceJson = exportHistoryJson(
        env.address,
        namespace,
        handle.workflowId,
        firstRunId,
      );
      assertSourceHistory(sourceJson);

      const continuationJson = exportHistoryJson(
        env.address,
        namespace,
        handle.workflowId,
        finalRunId,
      );
      assertContinuationHistory(continuationJson);

      fs.mkdirSync(FIXTURES_DIR, { recursive: true });
      fs.writeFileSync(sourcePath, sourceJson, "utf8");
      fs.writeFileSync(continuationPath, continuationJson, "utf8");

      // Remove legacy single-task fixture if present (replaced by CAN pair).
      const legacyPath = path.join(FIXTURES_DIR, LEGACY_AUTONOMOUS);
      if (fs.existsSync(legacyPath)) {
        fs.unlinkSync(legacyPath);
        console.log(`removed legacy ${LEGACY_AUTONOMOUS}`);
      }

      const sourceEvents = JSON.parse(sourceJson).events.length;
      const contEvents = JSON.parse(continuationJson).events.length;
      console.log(
        `wrote ${SOURCE_FILENAME} workflowId=${handle.workflowId} runId=${firstRunId} events≈${sourceEvents}`,
      );
      console.log(
        `wrote ${CONTINUATION_FILENAME} workflowId=${handle.workflowId} runId=${finalRunId} events≈${contEvents}`,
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
    fs.rmSync(repoRoot, { recursive: true, force: true });
  }
  console.log("generate-ta017-replay-fixture: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
