/**
 * TA028 Temporal integration: phase-boundary pause, resume, precedence,
 * adoption, and replay. Production Workflow code always runs; only leaf
 * Activities are faked.
 */

import assert from "node:assert/strict";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { historyToJSON } from "@temporalio/common/lib/proto-utils";
import { Worker } from "@temporalio/worker";
import {
  adoptDevelopmentRunWorkflow,
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import {
  pauseDevelopmentRun,
  resumeDevelopmentRun,
} from "../../src/client/development-run-control.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import { createPlanActivities } from "../../src/plan/activities.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} from "../../src/workers/commit-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { ConfigRepositoryRegistry } from "../../src/workspace/repository-registry.js";
import { assertEventHistorySafe } from "../helpers/event-history-safety.js";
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
import {
  installTestRuntimeIdentityEnv,
  proveTestRuntimeFreshness,
} from "../helpers/ta026-runtime-freshness.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";

const REPO_KEY = "ta028-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const BASELINE_LOCATOR = "specs/demo/development-baseline.json";
const ZERO_REVISION = "0".repeat(40);

const SAME_PHASE_PLAN = `# Tasks

## Phase 1: Only

- [ ] T001 First (depends: none)
- [ ] T002 Second (depends: T001)
- [ ] T003 Third (depends: T002)
`;

const TWO_PHASE_PLAN = `# Tasks

## Phase 1: First

- [ ] T001 First (depends: none)
- [ ] T002 Second (depends: T001)

## Phase 2: Second

- [ ] T003 Third (depends: T002)
`;

const THREE_PHASE_PLAN = `# Tasks

## Phase 1: First

- [ ] T001 One (depends: none)

## Phase 2: Second

- [ ] T002 Two (depends: T001)
- [ ] T003 Three (depends: T002)

## Phase 3: Third

- [ ] T004 Four (depends: T003)
`;

const MID_PHASE_ADOPT_PLAN = `# Tasks

## Phase 1: First

- [x] T001 Baseline (depends: none)
- [x] T002 Baseline (depends: T001)
- [ ] T003 Rest of phase (depends: T002)

## Phase 2: Second

- [ ] T004 Next phase (depends: T003)
`;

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
  runGit(repoRoot, ["config", "user.email", "ta028@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA028"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  return repoRoot;
}

function writeCommitPlan(
  repoRoot: string,
  content: string,
  message: string,
): string {
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, ensureTestPhaseHeading(content));
  runGit(repoRoot, ["add", PLAN_LOCATOR]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function writeCommitPlanAndBaseline(
  repoRoot: string,
  planContent: string,
  baselineContent: string,
  message: string,
): string {
  const planAbs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(planAbs), { recursive: true });
  fs.writeFileSync(planAbs, ensureTestPhaseHeading(planContent));
  const baselineAbs = path.join(repoRoot, BASELINE_LOCATOR);
  fs.mkdirSync(path.dirname(baselineAbs), { recursive: true });
  fs.writeFileSync(baselineAbs, baselineContent);
  runGit(repoRoot, ["add", PLAN_LOCATOR, BASELINE_LOCATOR]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makeRegistry(repoRoot: string): ConfigRepositoryRegistry {
  return new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
}

function baseAuthorityEnv(repoRoot: string): NodeJS.ProcessEnv {
  return {
    ...process.env,
    LEWO_REPOSITORY_KEY: REPO_KEY,
    LEWO_REPOSITORY_ROOT: repoRoot,
    LEWO_COMMIT_TARGET_REF: "refs/heads/main",
  };
}

async function pollStatus(
  client: TestWorkflowEnvironment["client"],
  workflowId: string,
  pred: (s: Awaited<ReturnType<typeof queryDevelopmentRunStatus>>) => boolean,
  timeoutMs = 60_000,
): Promise<Awaited<ReturnType<typeof queryDevelopmentRunStatus>>> {
  const start = Date.now();
  for (;;) {
    const status = await queryDevelopmentRunStatus(client, workflowId);
    if (pred(status)) {
      return status;
    }
    if (Date.now() - start > timeoutMs) {
      throw new Error(
        `pollStatus timeout: stage=${status.stage} campaignStatus=${status.campaignStatus} pauseReason=${String(status.pauseReason)} completed=${status.completedCount}`,
      );
    }
    await new Promise((r) => setTimeout(r, 100));
  }
}

async function countRunTaskChildren(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
): Promise<number> {
  let runId: string | undefined = firstRunId;
  let count = 0;
  while (runId !== undefined) {
    const history: Awaited<
      ReturnType<typeof env.client.workflowService.getWorkflowExecutionHistory>
    > = await env.client.workflowService.getWorkflowExecutionHistory({
      namespace: env.namespace ?? TEST_NAMESPACE,
      execution: { workflowId, runId },
    });
    const events = history.history?.events ?? [];
    for (const event of events) {
      if (
        event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
          ?.name === "RunTaskWorkflow"
      ) {
        count += 1;
      }
    }
    const can = events.find(
      (event) => event.workflowExecutionContinuedAsNewEventAttributes != null,
    );
    runId =
      can?.workflowExecutionContinuedAsNewEventAttributes?.newExecutionRunId ??
      undefined;
  }
  return count;
}

interface Ta028Harness {
  env: TestWorkflowEnvironment;
  commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  startCampaign: (
    repoRoot: string,
    planRev: string,
  ) => Promise<StartDevelopmentRunResponse>;
  startAdoptCampaign: (input: {
    repoRoot: string;
    planRev: string;
  }) => Promise<StartDevelopmentRunResponse>;
  shutdown: () => Promise<void>;
}

async function createTa028Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario?: PipelineScenario;
  commitScenario?: Ta017CommitScenario;
  initialBaseRevision: string;
}): Promise<Ta028Harness> {
  installTestRuntimeIdentityEnv();
  const env = await createOrchestrationTestEnv();
  const namespace = env.namespace ?? TEST_NAMESPACE;
  const fakes = createTa011FakeActivities(input.pipelineScenario ?? "happy");
  const commitFakes = createTa017FakeCommitActivities({
    initialBaseRevision: input.initialBaseRevision,
    scenario: input.commitScenario ?? "happy",
    proveWorkerAuthority: {
      repositoryKey: REPO_KEY,
      targetRef: "refs/heads/main",
    },
  });
  const planActs = createPlanActivities(input.registry);

  const orchOptions = buildOrchestrationWorkerOptions({
    connection: env.nativeConnection,
    namespace,
    workflowsPath: orchestrationWorkflowsPath(),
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
    await Worker.create({
      connection: env.nativeConnection,
      namespace,
      taskQueue: TASK_QUEUES.workspace,
      activities: { ...planActs, ...fakes.workspaceActivities },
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
    await Worker.create(commitOptions),
  ];

  const runs = [orchWorker.run(), ...activityWorkers.map((w) => w.run())];
  const config = { address: env.address, namespace };

  return {
    env,
    commitFakes,
    startCampaign: async (repoRoot, planRev) => {
      const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
      commitFakes.control.resetBaseRevision(tip);
      return startDevelopmentRunWorkflow(
        env.client,
        config,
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
    },
    startAdoptCampaign: async ({ repoRoot, planRev }) => {
      const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
      commitFakes.control.resetBaseRevision(tip);
      return adoptDevelopmentRunWorkflow(
        env.client,
        config,
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: planRev,
          sourcePlanLocator: PLAN_LOCATOR,
          baselineSourceLocator: BASELINE_LOCATOR,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(repoRoot)),
          proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
    },
    shutdown: async () => {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
      await env.teardown();
    },
  };
}

describe("TA028 same-phase autonomy and final completion", () => {
  let harness: Ta028Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta028-same-");
    harness = await createTa028Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("8/13. three same-phase tasks complete without phase_boundary", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "same phase");
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") return;
    assert.equal(result.completed.length, 3);
    const runTasks = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 3);
  });
});

describe("TA028 phase-boundary pause / resume / replay", () => {
  let harness: Ta028Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta028-bound-");
    harness = await createTa028Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("9/10/11/21. pauses at phase boundary with zero next-phase RunTask; resume starts once; replay preserves pause", async () => {
    const planRev = writeCommitPlan(repoRoot, TWO_PHASE_PLAN, "two phases");
    const started = await harness.startCampaign(repoRoot, planRev);
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.completedCount, 2);
    assert.equal(paused.autonomousCompletedCount, 2);
    assert.deepEqual(paused.phaseBoundary, {
      completedPhaseKey: "phase-1",
      nextPhaseKey: "phase-2",
      nextTaskKey: "t003",
    });
    const beforeResume = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(beforeResume, 2);

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    const history = await harness.env.client.workflowService.getWorkflowExecutionHistory(
      {
        namespace: harness.env.namespace ?? TEST_NAMESPACE,
        execution: { workflowId: started.workflowId, runId: desc.runId },
      },
    );
    assert.ok(history.history);
    // No secrets, host paths or prompts may reach the Event History.
    assertEventHistorySafe(historyToJSON(history.history));
    const replayOptions = {
      workflowsPath: orchestrationWorkflowsPath(),
    };
    Object.assign(replayOptions, { namespace: TEST_NAMESPACE });
    await Worker.runReplayHistory(
      replayOptions,
      history.history,
      started.workflowId,
    );

    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") return;
    assert.equal(result.completed.length, 3);
    assert.equal(result.completed[2]!.taskKey, "t003");
    const afterResume = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(afterResume, 3);
  });

  it("12. resumed campaign pauses again at the following phase boundary", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      THREE_PHASE_PLAN,
      "three phases",
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const first = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(first.phaseBoundary?.nextTaskKey, "t002");
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const second = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "phase_boundary" &&
        s.completedCount === 3,
    );
    assert.deepEqual(second.phaseBoundary, {
      completedPhaseKey: "phase-2",
      nextPhaseKey: "phase-3",
      nextTaskKey: "t004",
    });
    const mid = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(mid, 3);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
  });
});

describe("TA028 operator pause precedence", () => {
  let harness: Ta028Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta028-op-");
    harness = await createTa028Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("14. latched operator pause is not rewritten as phase_boundary", async () => {
    const planRev = writeCommitPlan(repoRoot, TWO_PHASE_PLAN, "op pause");
    const started = await harness.startCampaign(repoRoot, planRev);
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t002",
    );
    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(paused.pauseReason, "after_commit_before_next");
    assert.notEqual(paused.pauseReason, "phase_boundary");
    assert.equal(paused.phaseBoundary, null);
    assert.equal(paused.completedCount, 2);

    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const boundary = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(boundary.phaseBoundary?.nextTaskKey, "t003");
    const runTasks = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 2);
  });
});

describe("TA028 checkout synchronization precedence", () => {
  let harness: Ta028Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta028-sync-");
    harness = await createTa028Harness({
      registry: makeRegistry(repoRoot),
      commitScenario: "checkout_sync_failed",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("15. checkout_synchronization_required wins; phase boundary still applies after proof", async () => {
    const planRev = writeCommitPlan(repoRoot, TWO_PHASE_PLAN, "sync then phase");
    const started = await harness.startCampaign(repoRoot, planRev);
    const syncPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(syncPaused.completedCount, 1);
    assert.equal(syncPaused.phaseBoundary, null);
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const boundary = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(boundary.completedCount, 2);
    assert.equal(boundary.phaseBoundary?.nextTaskKey, "t003");
    const runTasks = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 2);
  });
});

describe("TA028 blocked/failure precedence and mid-phase adoption", () => {
  let blockedHarness: Ta028Harness;
  let adoptHarness: Ta028Harness;
  let blockedRoot: string;
  let adoptRoot: string;

  before(async () => {
    blockedRoot = initGitRepo("lewo-ta028-block-");
    blockedHarness = await createTa028Harness({
      registry: makeRegistry(blockedRoot),
      pipelineScenario: "executor_external_block",
      initialBaseRevision: ZERO_REVISION,
    });
    adoptRoot = initGitRepo("lewo-ta028-adopt-");
    adoptHarness = await createTa028Harness({
      registry: makeRegistry(adoptRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await blockedHarness.shutdown();
    await adoptHarness.shutdown();
  });

  it("16. blocked current task keeps run_task_blocked; phase boundary is irrelevant", async () => {
    const planRev = writeCommitPlan(blockedRoot, TWO_PHASE_PLAN, "blocked");
    const started = await blockedHarness.startCampaign(blockedRoot, planRev);
    const paused = await pollStatus(
      blockedHarness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "run_task_blocked",
    );
    assert.equal(paused.activeTaskKey, "t001");
    assert.equal(paused.phaseBoundary, null);
    assert.equal(paused.completedCount, 0);
  });

  it("18. mid-phase adoption starts T003 then pauses before T004", async () => {
    const planRev = writeCommitPlanAndBaseline(
      adoptRoot,
      MID_PHASE_ADOPT_PLAN,
      JSON.stringify({
        schemaVersion: "development-completion-baseline/1",
        completedSourceTaskIds: ["T001", "T002"],
      }),
      "mid-phase adopt",
    );
    const started = await adoptHarness.startAdoptCampaign({
      repoRoot: adoptRoot,
      planRev,
    });
    const paused = await pollStatus(
      adoptHarness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(paused.completedCount, 1);
    assert.equal(paused.baselineCompletedCount, 2);
    assert.equal(paused.phaseBoundary?.nextTaskKey, "t004");
    const runTasks = await countRunTaskChildren(
      adoptHarness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 1);
  });

  it("19. adoption at a phase edge starts the first next-phase task", async () => {
    const planRev = writeCommitPlanAndBaseline(
      adoptRoot,
      `# Tasks

## Phase 1: First

- [x] T001 Baseline (depends: none)
- [x] T002 Baseline (depends: T001)

## Phase 2: Second

- [ ] T003 First of next phase (depends: T002)
`,
      JSON.stringify({
        schemaVersion: "development-completion-baseline/1",
        completedSourceTaskIds: ["T001", "T002"],
      }),
      "boundary adopt",
    );
    const started = await adoptHarness.startAdoptCampaign({
      repoRoot: adoptRoot,
      planRev,
    });
    const result = await getDevelopmentRunResult(
      adoptHarness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") return;
    assert.equal(result.completed.length, 1);
    assert.equal(result.completed[0]!.taskKey, "t003");
    const runTasks = await countRunTaskChildren(
      adoptHarness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 1);
  });
});
