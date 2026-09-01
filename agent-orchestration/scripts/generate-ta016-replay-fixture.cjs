#!/usr/bin/env node
"use strict";

/**
 * Explicit developer tool: generate one TA016 DevelopmentRunWorkflow Event
 * History fixture (ready_for_explicit_commit) using a real TrustedPlanSnapshot
 * bound from a temp Speckit plan plus deterministic TA011 fake Activities.
 *
 * Never invoked by test:unit / test:integration / test:replay / check.
 *
 * Usage:
 *   npm run build
 *   npm exec -- tsc -p tsconfig.test.json
 *   node scripts/generate-ta016-replay-fixture.cjs
 *   node scripts/generate-ta016-replay-fixture.cjs --force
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
const FILENAME = "development-run-ta016-ready.history.json";

const REPO_KEY = "ta016-replay";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const FROZEN_SENTINEL = "TA016_REPLAY_FROZEN_SENTINEL";
const FIXED_CORRELATION = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

const {
  buildOrchestrationWorkerOptions,
  assertOrchestrationWorkerIsWorkflowOnly,
} = require("../dist/workers/orchestration-worker-options.js");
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

function fail(message) {
  console.error(`generate-ta016-replay-fixture: ${message}`);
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
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-replay-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta016-replay@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA016 Replay"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);

  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(
    abs,
    [
      "# Tasks",
      "",
      "## Phase 1: Test",
      "",
      `- [ ] T001 Replay ready task ${FROZEN_SENTINEL} (depends: none)`,
      "",
    ].join("\n"),
  );
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "ta016 replay plan"]);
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

async function main() {
  const force = process.argv.includes("--force");
  const outPath = path.join(FIXTURES_DIR, FILENAME);
  if (fs.existsSync(outPath) && !force) {
    fail(`${FILENAME} already exists; pass --force to overwrite`);
  }
  if (!fs.existsSync(WORKFLOWS_PATH)) {
    fail("missing dist/workflows/index.js — run npm run build first");
  }
  if (
    !fs.existsSync(
      path.join(ROOT, "dist-test/test/helpers/ta011-fake-pipeline.js"),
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
      if (result.outcome !== "ready_for_explicit_commit") {
        fail(`expected ready_for_explicit_commit, got ${result.outcome}`);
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
      if (json.includes(FROZEN_SENTINEL)) {
        fail(
          `history JSON must not contain frozen task sentinel ${FROZEN_SENTINEL}`,
        );
      }
      fs.mkdirSync(FIXTURES_DIR, { recursive: true });
      fs.writeFileSync(outPath, json, "utf8");
      const eventCount = JSON.parse(json).events.length;
      console.log(
        `wrote ${FILENAME} workflowId=${handle.workflowId} runId=${handle.firstExecutionRunId} events≈${eventCount}`,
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
  console.log("generate-ta016-replay-fixture: ok");
}

main().catch((error) => {
  fail(error instanceof Error ? error.stack || error.message : String(error));
});
