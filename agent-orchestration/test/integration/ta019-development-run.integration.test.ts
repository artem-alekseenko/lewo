/**
 * TA019 Temporal integration coverage: legacy baseline adoption + operator
 * pause/resume against a real local Temporal server (TestWorkflowEnvironment).
 *
 * Only leaf Activities are faked (executor pipeline via TA011 fakes, commit
 * via TA017 fakes); DevelopmentRunWorkflow / RunTaskWorkflow / CommitTaskWorkflow
 * code always runs for real, same convention as TA016/TA017 integration suites.
 *
 * Scenarios (see agent-orchestration/test/TA019-coverage.md for the full matrix):
 *  1. Adopt — baseline eligibility skips completed roots; only the newly
 *     eligible task's RunTaskWorkflow ever starts.
 *  2. Pause requested before the first task is selected.
 *  3. Pause requested while a RunTaskWorkflow is running — takes effect only
 *     at the next safe boundary (after that task's commit, before the next).
 *  4. Retry-safe blocked task pauses, then resume starts a brand-new
 *     RunTaskWorkflow attempt for the same logical task.
 *  5. Definition proof failure is a terminal supervisor failure — never paused.
 *  6. A paused campaign survives an orchestration Worker restart.
 *  7. Pause requested while the commit child is running — the commit settles
 *     and its completion is retained before the campaign pauses.
 *  8. Three simultaneously eligible independent tasks remain strictly serial
 *     (one RunTask + one CommitTask + one TrustedTaskCompletion per Workflow Run).
 */

import assert from "node:assert/strict";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import {
  ApplicationFailure,
  defaultPayloadConverter,
  fromPayloadsAtIndex,
} from "@temporalio/common";
import type { Client } from "@temporalio/client";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import {
  adoptDevelopmentRunWorkflow,
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import { installTestRuntimeIdentityEnv, proveTestRuntimeFreshness } from "../helpers/ta026-runtime-freshness.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import {
  pauseDevelopmentRun,
  resumeDevelopmentRun,
} from "../../src/client/development-run-control.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import { createPlanActivities } from "../../src/plan/activities.js";
import type { DevelopmentRunStatus } from "../../src/contracts/development-run.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { buildDevelopmentRunTaskWorkflowId } from "../../src/pure/development-run-task-workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} from "../../src/workers/commit-worker-options.js";
import { ConfigRepositoryRegistry } from "../../src/workspace/repository-registry.js";
import {
  createTa011FakeActivities,
  type PipelineScenario,
} from "../helpers/ta011-fake-pipeline.js";
import {
  createTa017FakeCommitActivities,
  type Ta017CommitScenario,
} from "../helpers/ta017-fake-commit.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";

const REPO_KEY = "ta019-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const BASELINE_LOCATOR = "specs/demo/development-baseline.json";
const ZERO_REVISION = "0".repeat(40);

// ————————————————————————————————————————————————————————————————
// Git repo helpers
// ————————————————————————————————————————————————————————————————

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function initGitRepo(prefix: string): string {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta019@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA019"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  return repoRoot;
}

function writeFile(repoRoot: string, locator: string, content: string): void {
  const abs = path.join(repoRoot, locator);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content);
}

function writeCommitPlan(
  repoRoot: string,
  content: string,
  message: string,
): string {
  writeFile(repoRoot, PLAN_LOCATOR, ensureTestPhaseHeading(content));
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

/** Commit the plan markdown AND baseline JSON at the SAME exact revision. */
function writeCommitPlanAndBaseline(
  repoRoot: string,
  planContent: string,
  baselineContent: string,
  message: string,
): string {
  writeFile(repoRoot, PLAN_LOCATOR, ensureTestPhaseHeading(planContent));
  writeFile(repoRoot, BASELINE_LOCATOR, baselineContent);
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makeRegistry(repoRoot: string): ConfigRepositoryRegistry {
  return new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function baseAuthorityEnv(repoRoot: string) {
  return {
    LEWO_REPOSITORY_KEY: REPO_KEY,
    LEWO_REPOSITORY_ROOT: repoRoot,
    LEWO_COMMIT_TARGET_REF: "refs/heads/main",
  };
}

/** Poll `getDevelopmentRunStatus` until `predicate` is satisfied or timeout. */
async function pollStatus(
  client: Client,
  workflowId: string,
  predicate: (status: DevelopmentRunStatus) => boolean,
  attempts = 400,
  intervalMs = 50,
): Promise<DevelopmentRunStatus> {
  let last: DevelopmentRunStatus | null = null;
  for (let i = 0; i < attempts; i += 1) {
    try {
      const status = await queryDevelopmentRunStatus(client, workflowId);
      last = status;
      if (predicate(status)) {
        return status;
      }
    } catch {
      // not queryable yet
    }
    await delay(intervalMs);
  }
  throw new Error(
    `pollStatus timed out after ${attempts * intervalMs}ms; last=${JSON.stringify(last)}`,
  );
}

// ————————————————————————————————————————————————————————————————
// Harness — real DevelopmentRunWorkflow + RunTaskWorkflow + CommitTaskWorkflow
// against a local Temporal server, with controllable TA011/TA017 fakes.
// ————————————————————————————————————————————————————————————————

interface Ta019Harness {
  readonly env: TestWorkflowEnvironment;
  readonly namespace: string;
  readonly fakes: ReturnType<typeof createTa011FakeActivities>;
  readonly commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  config: () => { address: string; namespace: string };
  startCampaign: (
    repoRoot: string,
    planRev: string,
  ) => Promise<StartDevelopmentRunResponse>;
  startAdoptCampaign: (input: {
    repoRoot: string;
    planRev: string;
    baselineSourceLocator: string;
  }) => Promise<StartDevelopmentRunResponse>;
  restartOrchestrationWorker: () => Promise<void>;
  shutdown: () => Promise<void>;
}

async function createTa019Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario: PipelineScenario;
  commitScenario?: Ta017CommitScenario;
  initialBaseRevision: string;
}): Promise<Ta019Harness> {
  const env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
  const namespace = env.namespace ?? TEST_NAMESPACE;
  const fakes = createTa011FakeActivities(input.pipelineScenario);
  const planActs = createPlanActivities(input.registry);
  const commitFakes = createTa017FakeCommitActivities({
    initialBaseRevision: input.initialBaseRevision,
    ...(input.commitScenario !== undefined
      ? { scenario: input.commitScenario }
      : {}),
  });

  async function createOrchWorker(): Promise<Worker> {
    const options = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    return Worker.create(options);
  }

  let orchWorker = await createOrchWorker();

  const commitOptions = buildCommitWorkerOptions({
    connection: env.nativeConnection,
    namespace,
    activities: commitFakes.activities,
  });
  assertCommitWorkerIsActivityOnly(commitOptions);

  const activityWorkers: Worker[] = [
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

  let orchRun = orchWorker.run();
  const activityRuns = activityWorkers.map((w) => w.run());
  const runs: Promise<void>[] = [orchRun, ...activityRuns];

  function config(): { address: string; namespace: string } {
    return { address: env.address, namespace };
  }

  async function startCampaign(
    repoRoot: string,
    planRev: string,
  ): Promise<StartDevelopmentRunResponse> {
    const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
    commitFakes.control.resetBaseRevision(tip);
    return startDevelopmentRunWorkflow(
      env.client,
      config(),
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
      {
        loadBaseAuthority: () =>
          loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(repoRoot)),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
      },
    );
  }

  async function startAdoptCampaign(adoptInput: {
    repoRoot: string;
    planRev: string;
    baselineSourceLocator: string;
  }): Promise<StartDevelopmentRunResponse> {
    const tip = runGit(adoptInput.repoRoot, ["rev-parse", "HEAD"]);
    commitFakes.control.resetBaseRevision(tip);
    return adoptDevelopmentRunWorkflow(
      env.client,
      config(),
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: adoptInput.planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        baselineSourceLocator: adoptInput.baselineSourceLocator,
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
      {
        loadBaseAuthority: () =>
          loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(adoptInput.repoRoot)),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
      },
    );
  }

  async function restartOrchestrationWorker(): Promise<void> {
    const priorRun = orchRun;
    orchWorker.shutdown();
    await Promise.race([priorRun, delay(5000)]);
    orchWorker = await createOrchWorker();
    orchRun = orchWorker.run();
    runs[0] = orchRun;
  }

  async function shutdown(): Promise<void> {
    orchWorker.shutdown();
    for (const w of activityWorkers) {
      w.shutdown();
    }
    await Promise.allSettled(runs);
    await env.teardown();
  }

  return {
    env,
    namespace,
    fakes,
    commitFakes,
    config,
    startCampaign,
    startAdoptCampaign,
    restartOrchestrationWorker,
    shutdown,
  };
}

// ————————————————————————————————————————————————————————————————
// Scenario 1 — Adopt: baseline eligibility skips completed roots.
// ————————————————————————————————————————————————————————————————

describe("TA019 adopt — baseline eligibility skips completed roots", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-adopt-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("adopt binds T001+T002 baseline; only t003's RunTaskWorkflow ever starts; campaign completes with exactly t003", async () => {
    const planRev = writeCommitPlanAndBaseline(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [x] T001 First baseline root (depends: none)",
        "- [x] T002 Second baseline root (depends: none)",
        "- [ ] T003 Depends on both baseline roots (depends: T001, T002)",
        "",
      ].join("\n"),
      JSON.stringify({
        schemaVersion: "development-completion-baseline/1",
        completedSourceTaskIds: ["T001", "T002"],
      }),
      "adopt baseline plan",
    );

    const started = await harness.startAdoptCampaign({
      repoRoot,
      planRev,
      baselineSourceLocator: BASELINE_LOCATOR,
    });

    assert.equal(started.baselineCompletedCount, 2);
    assert.ok(started.baselineDigest && started.baselineDigest.length > 0);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") {
      return;
    }
    assert.equal(result.completed.length, 1);
    assert.equal(result.completed[0]!.taskKey, "t003");
    assert.ok(
      result.completed.every(
        (c) => c.taskKey !== "t001" && c.taskKey !== "t002",
      ),
      "no TrustedTaskCompletion is ever synthesized for baseline-covered tasks",
    );
    assert.ok(
      result.completionBaseline,
      "campaign result retains explicit baseline provenance",
    );
    assert.equal(result.completionBaseline?.tasks.length, 2);
    assert.equal(
      result.completionBaseline?.baselineDigest,
      started.baselineDigest,
    );

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "COMPLETED");

    // Walk Event History: exactly ONE RunTaskWorkflow child ever starts, and
    // it is t003 — t001/t002 (baseline-covered) must never be scheduled.
    const history = await harness.env.client.workflowService.getWorkflowExecutionHistory(
      {
        namespace: harness.namespace,
        execution: { workflowId: started.workflowId, runId: started.runId },
      },
    );
    const events = history.history?.events ?? [];
    const runTaskStarts = events.filter(
      (e) =>
        e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
          ?.name === "RunTaskWorkflow",
    );
    assert.equal(runTaskStarts.length, 1);
    assert.equal(
      runTaskStarts[0]!.startChildWorkflowExecutionInitiatedEventAttributes!
        .workflowId,
      buildDevelopmentRunTaskWorkflowId({
        repositoryKey: REPO_KEY,
        planDigest: started.planDigest,
        taskKey: "t003",
      }),
    );
    assert.equal(harness.fakes.counters.executorSpawns, 1);
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 2 — Pause requested before the first task is selected.
// ————————————————————————————————————————————————————————————————

describe("TA019 pause/resume — before first task selection", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-pause0-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("operator pause immediately after start lands PAUSED with resumeAllowed; resume proceeds to completion", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T001 Single task (depends: none)\n",
      "pause-before-first plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    await pauseDevelopmentRun(harness.env.client, started.workflowId);

    // Pause is only honoured at a safe boundary: either before task selection
    // (operator_requested) or — if the signal raced past that first check —
    // right after this task's commit settles (after_commit_before_next).
    // Either is a valid safe-boundary pause; never mid-task.
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.ok(
      paused.pauseReason === "operator_requested" ||
        paused.pauseReason === "after_commit_before_next",
      `unexpected pauseReason ${String(paused.pauseReason)}`,
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.stage, "PAUSED");

    const descPaused = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(
      descPaused.status.name,
      "RUNNING",
      "a paused campaign stays open — Temporal Workflow status is RUNNING, not paused",
    );

    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 1);
      assert.equal(result.completed[0]!.taskKey, "t001");
    }
  });

  it("resume signal is a no-op while campaignStatus is running (not paused)", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T002 Resume-noop task (depends: none)\n",
      "resume-noop plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    // No pause was ever requested — resume must not perturb the running
    // campaign; it should simply complete normally.
    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 1);
      assert.equal(result.completed[0]!.taskKey, "t002");
    }
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 3 — Pause requested while a RunTaskWorkflow is running.
// ————————————————————————————————————————————————————————————————

describe("TA019 pause/resume — during TASK_RUNNING lands at after_commit_before_next", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-pause-mid-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "pause_during_executor",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("pause signalled mid-TASK_RUNNING never abandons the in-flight task; lands after_commit_before_next; resume runs the second task", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First independent (depends: none)",
        "- [ ] T002 Second independent (depends: none)",
        "",
      ].join("\n"),
      "pause-mid plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t001",
    );
    await harness.fakes.control.waitUntilPaused();

    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    // Give the parent Workflow a moment to process the signal before letting
    // the in-flight executor Activity (and the rest of the real pipeline +
    // commit) proceed to settlement.
    await delay(100);
    harness.fakes.control.releasePause();

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(
      paused.pauseReason,
      "after_commit_before_next",
      "pause requested mid-task must never abandon that task's settlement",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.completedCount, 1);
    assert.equal(paused.autonomousCompletedCount, 1);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.commitWorkflowId, null);

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "RUNNING");

    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    // Second task (t002) also pauses mid-executor under this scenario.
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t002",
    );
    await harness.fakes.control.waitUntilPauseCount(2);
    harness.fakes.control.releasePause();

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
      assert.deepEqual(
        result.completed.map((c) => c.taskKey),
        ["t001", "t002"],
      );
    }
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 4 — Retry-safe blocked task pauses; resume performs a REAL retry.
// ————————————————————————————————————————————————————————————————

describe("TA019 pause/resume — retry-safe blocked task resumes with a fresh RunTask attempt", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-blocked-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "executor_external_block",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("blocked RunTask -> PAUSED(run_task_blocked); resume starts a brand-new RunTaskWorkflow attempt for the same taskKey (not a cached result)", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T001 Perpetually blocked task (depends: none)\n",
      "blocked plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    const firstPause = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(firstPause.pauseReason, "run_task_blocked");
    assert.equal(firstPause.resumeAllowed, true);
    assert.equal(firstPause.activeTaskKey, "t001");
    assert.equal(firstPause.completedCount, 0);

    const desc1 = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(
      desc1.status.name,
      "RUNNING",
      "retry-safe blocked pause must never close the campaign",
    );

    const spawnsBeforeResume = harness.fakes.counters.executorSpawns;
    assert.equal(spawnsBeforeResume, 1);

    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    // Prove this is a REAL retry: a fresh RunTaskWorkflow attempt actually
    // executes (TASK_RUNNING reappears for t001) and the fake executor
    // Activity is invoked again before it blocks a second time.
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t001",
    );
    const secondPause = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(secondPause.pauseReason, "run_task_blocked");
    assert.equal(secondPause.activeTaskKey, "t001");
    assert.equal(
      harness.fakes.counters.executorSpawns,
      spawnsBeforeResume + 1,
      "resume must trigger a genuinely new executor Activity invocation",
    );

    const desc2 = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc2.status.name, "RUNNING");
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 5 — Definition proof failure is terminal, never paused.
// ————————————————————————————————————————————————————————————————

describe("TA019 terminal — definition proof failure never pauses", () => {
  it("prove Activity fails closed -> supervisor definition_proof_failed; Workflow CLOSED (not resumable)", async () => {
    const repoRoot = initGitRepo("lewo-ta019-proof-");
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T001 Proof fail task (depends: none)\n",
      "proof fail plan",
    );

    const env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const executorSpawnsBefore = fakes.counters.executorSpawns;

    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          assertDevelopmentRuntimeIdentity: async () => undefined,
          proveTrustedTaskDefinition: async () => {
            throw ApplicationFailure.nonRetryable(
              "injected TA019 definition proof failure",
              "orchestration_invariant_failed",
            );
          },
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
      const started = await startDevelopmentRunWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: planRev,
          sourcePlanLocator: PLAN_LOCATOR,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(repoRoot)),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "supervisor") {
        assert.equal(result.supervisorFailureKind, "definition_proof_failed");
        assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
        assert.equal(result.taskKey, "t001");
      } else {
        assert.fail(`expected kind=supervisor, got ${JSON.stringify(result)}`);
      }
      assert.equal(fakes.counters.executorSpawns, executorSpawnsBefore);

      const desc = await env.client.workflow
        .getHandle(started.workflowId)
        .describe();
      assert.equal(
        desc.status.name,
        "COMPLETED",
        "terminal supervisor failure closes the Workflow — it is never left PAUSED",
      );
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs);
      await env.teardown();
    }
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 6 — A paused campaign survives an orchestration Worker restart.
// ————————————————————————————————————————————————————————————————

describe("TA019 worker restart while paused", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-restart-paused-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("paused campaign state (query) survives orchestration Worker shutdown+recreate; resume then completes", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T001 Restart-while-paused task (depends: none)\n",
      "restart-while-paused plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    const pausedBefore = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(pausedBefore.resumeAllowed, true);

    await harness.restartOrchestrationWorker();

    // Same durable execution — no new Worker registration/replay changes the
    // observable paused state; query must return the identical paused status.
    const pausedAfter = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(pausedAfter.campaignStatus, "paused");
    assert.equal(pausedAfter.pauseReason, pausedBefore.pauseReason);
    assert.equal(pausedAfter.resumeAllowed, true);
    assert.equal(pausedAfter.stage, "PAUSED");

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "RUNNING");
    assert.equal(desc.runId, started.runId, "no Continue-As-New across the restart");

    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 1);
      assert.equal(result.completed[0]!.taskKey, "t001");
    }
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 7 — Pause requested while CommitTaskWorkflow is running.
// ————————————————————————————————————————————————————————————————

describe("TA019 pause/resume — during COMMIT_RUNNING retains the settled completion", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-pause-commit-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "pause_once",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("pause signalled while the commit child runs lets the commit settle, keeps the completion, then pauses before the next task", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 Commits under pause (depends: none)",
        "- [ ] T002 Runs only after resume (depends: T001)",
        "",
      ].join("\n"),
      "pause-during-commit plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    // The commit Activity holds inside CommitTaskWorkflow until released.
    await harness.commitFakes.control.waitUntilPaused();
    const committing = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "COMMIT_RUNNING",
    );
    assert.equal(committing.activeTaskKey, "t001");
    assert.notEqual(committing.commitWorkflowId, null);
    assert.equal(committing.campaignStatus, "running");

    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    await delay(100);
    harness.commitFakes.control.releasePause();

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(
      paused.pauseReason,
      "after_commit_before_next",
      "a pause during commit must never discard the settling commit",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.completedCount, 1, "t001's completion is retained");
    assert.equal(paused.autonomousCompletedCount, 1);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.commitWorkflowId, null);

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "RUNNING");

    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.deepEqual(
        result.completed.map((c) => c.taskKey),
        ["t001", "t002"],
      );
    }
  });
});

// ————————————————————————————————————————————————————————————————
// Scenario 8 — Three simultaneously eligible tasks remain strictly serial.
// ————————————————————————————————————————————————————————————————

async function fetchTa019RunEvents(
  env: TestWorkflowEnvironment,
  workflowId: string,
  runId: string,
) {
  const history = await env.client.workflowService.getWorkflowExecutionHistory({
    namespace: env.namespace ?? TEST_NAMESPACE,
    execution: { workflowId, runId },
  });
  return history.history?.events ?? [];
}

async function walkTa019DevelopmentRunChain(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
): Promise<{
  runIds: string[];
  eventsByRun: Map<string, Awaited<ReturnType<typeof fetchTa019RunEvents>>>;
  runTaskChildren: number;
  commitChildren: number;
}> {
  let runId: string | undefined = firstRunId;
  const runIds: string[] = [];
  const eventsByRun = new Map<
    string,
    Awaited<ReturnType<typeof fetchTa019RunEvents>>
  >();
  let runTaskChildren = 0;
  let commitChildren = 0;

  while (runId !== undefined) {
    const events = await fetchTa019RunEvents(env, workflowId, runId);
    runIds.push(runId);
    eventsByRun.set(runId, events);

    for (const event of events) {
      const name =
        event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
          ?.name;
      if (name === "RunTaskWorkflow") {
        runTaskChildren += 1;
      }
      if (name === "CommitTaskWorkflow") {
        commitChildren += 1;
      }
    }

    const canEvent = events.find(
      (event) => event.workflowExecutionContinuedAsNewEventAttributes != null,
    );
    runId =
      canEvent?.workflowExecutionContinuedAsNewEventAttributes
        ?.newExecutionRunId ?? undefined;
  }

  return { runIds, eventsByRun, runTaskChildren, commitChildren };
}

function decodeTa019ChildStartInput(
  event: Awaited<ReturnType<typeof fetchTa019RunEvents>>[number],
): unknown {
  const payloads =
    event.startChildWorkflowExecutionInitiatedEventAttributes?.input?.payloads;
  if (!Array.isArray(payloads) || payloads.length === 0) {
    return undefined;
  }
  return fromPayloadsAtIndex<unknown>(defaultPayloadConverter, 0, payloads);
}

describe("TA019 single-task atomicity — three eligible roots stay serial", () => {
  let harness: Ta019Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta019-serial-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa019Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("selects one task per Workflow Run: RunTask → CommitTask → TrustedTaskCompletion → CAN → next", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T040 First eligible independent (depends: none)",
        "- [ ] T041 Second eligible independent (depends: none)",
        "- [ ] T042 Third eligible independent (depends: none)",
        "",
      ].join("\n"),
      "three eligible independent roots",
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );

    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") {
      return;
    }
    assert.deepEqual(
      result.completed.map((c) => c.taskKey),
      ["t040", "t041", "t042"],
    );
    assert.equal(result.completed.length, 3);

    const chain = await walkTa019DevelopmentRunChain(
      harness.env,
      started.workflowId,
      started.runId,
    );

    // v1 remains deliberately sequential: three Workflow Runs, one task each.
    assert.equal(chain.runIds.length, 3);
    assert.equal(chain.runTaskChildren, 3);
    assert.equal(chain.commitChildren, 3);
    assert.equal(harness.fakes.counters.executorSpawns, 3);

    for (let i = 0; i < chain.runIds.length; i += 1) {
      const runId = chain.runIds[i]!;
      const events = chain.eventsByRun.get(runId) ?? [];
      const runTaskStarts = events.filter(
        (e) =>
          e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
            ?.name === "RunTaskWorkflow",
      );
      const commitStarts = events.filter(
        (e) =>
          e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
            ?.name === "CommitTaskWorkflow",
      );
      assert.equal(
        runTaskStarts.length,
        1,
        `Workflow Run ${i} must start exactly one RunTaskWorkflow (no batch/phase)`,
      );
      assert.equal(
        commitStarts.length,
        1,
        `Workflow Run ${i} must start exactly one CommitTaskWorkflow`,
      );

      const expectedTask = ["t040", "t041", "t042"][i]!;
      assert.equal(
        runTaskStarts[0]!.startChildWorkflowExecutionInitiatedEventAttributes!
          .workflowId,
        buildDevelopmentRunTaskWorkflowId({
          repositoryKey: REPO_KEY,
          planDigest: started.planDigest,
          taskKey: expectedTask,
        }),
      );

      const childInput = decodeTa019ChildStartInput(runTaskStarts[0]!);
      assert.ok(childInput !== null && typeof childInput === "object");
      const record = childInput as Record<string, unknown>;
      assert.equal(record.taskKey, expectedTask);
      assert.equal(
        result.completed[i]!.taskKey,
        expectedTask,
        "exactly one TrustedTaskCompletion per settled task before the next Run",
      );

      if (i < chain.runIds.length - 1) {
        const canIndex = events.findIndex(
          (event) =>
            event.workflowExecutionContinuedAsNewEventAttributes != null,
        );
        const runTaskDone = events.findIndex(
          (event) =>
            event.childWorkflowExecutionCompletedEventAttributes?.workflowType
              ?.name === "RunTaskWorkflow",
        );
        const commitDone = events.findIndex(
          (event) =>
            event.childWorkflowExecutionCompletedEventAttributes?.workflowType
              ?.name === "CommitTaskWorkflow",
        );
        assert.notEqual(canIndex, -1);
        assert.ok(runTaskDone < canIndex);
        assert.ok(commitDone < canIndex);
      }
    }
  });
});
