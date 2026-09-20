/**
 * TA030 Temporal integration: campaign resource budget, extra-pass accounting,
 * cap extension, and precedence with TA028 phase boundaries.
 */

import assert from "node:assert/strict";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import { startDevelopmentRunWorkflow, adoptDevelopmentRunWorkflow, DEVELOPMENT_RUN_WORKFLOW_NAME, DEVELOPMENT_RUN_START_ID_POLICIES } from "../../src/client/start-development-run.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import { StartRejectionError } from "../../src/contracts/start-rejection.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import { setDevelopmentRunBudgetCapUpdate, syncDevelopmentRunBudgetDefaults } from "../../src/client/development-budget.js";
import {
  pauseDevelopmentRun,
  resumeDevelopmentRun,
  REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL,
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
import {
  createTa011FakeActivities,
  type PipelineScenario,
} from "../helpers/ta011-fake-pipeline.js";
import {
  createTa017FakeCommitActivities,
  type Ta017CommitScenario,
} from "../helpers/ta017-fake-commit.js";
import { orchestrationWorkflowsPath, ta016HarnessWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import {
  installTestRuntimeIdentityEnv,
  proveTestRuntimeFreshness,
} from "../helpers/ta026-runtime-freshness.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";
import { bindTrustedPlanWithRegistry } from "../../src/plan/bind.js";
import { decodeDevelopmentRunInput } from "../../src/decode/development-run.js";
import { buildDevelopmentRunWorkflowId } from "../../src/pure/development-run-workflow-id.js";
import { randomUUID } from "node:crypto";

const REPO_KEY = "ta030-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const ZERO_REVISION = "0".repeat(40);

const SAME_PHASE_PLAN = `# Tasks

## Phase 12: Only

- [ ] T100 First (depends: none)
- [ ] T101 Second (depends: T100)
- [ ] T102 Third (depends: T101)
`;

const TWO_PHASE_PLAN = `# Tasks

## Phase 12: First

- [ ] T100 First (depends: none)
- [ ] T101 Second (depends: T100)

## Phase 13: Second

- [ ] T102 Third (depends: T101)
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
  runGit(repoRoot, ["config", "user.email", "ta030@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA030"]);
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
  const unique = `${ensureTestPhaseHeading(content).trimEnd()}\n\n### Fixture ${message}\n`;
  fs.writeFileSync(abs, unique);
  runGit(repoRoot, ["add", PLAN_LOCATOR]);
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

async function countNamedChildren(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
  workflowTypeName: string,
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
          ?.name === workflowTypeName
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

async function countRunTaskChildren(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
): Promise<number> {
  return countNamedChildren(env, workflowId, firstRunId, "RunTaskWorkflow");
}

interface Ta030Harness {
  env: TestWorkflowEnvironment;
  commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  startCampaign: (
    repoRoot: string,
    planRev: string,
    budget?: {
      maxProviderInvocationAttempts?: number;
      maxTotalTokens?: number;
      budgetStopThresholdPercent?: number;
    },
  ) => Promise<StartDevelopmentRunResponse>;
  shutdown: () => Promise<void>;
}

async function createTa030Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario?: PipelineScenario;
  commitScenario?: Ta017CommitScenario;
  trustedTokensPerInvocation?: number;
  initialBaseRevision: string;
}): Promise<Ta030Harness> {
  installTestRuntimeIdentityEnv();
  const env = await createOrchestrationTestEnv();
  const namespace = env.namespace ?? TEST_NAMESPACE;
  const fakes = createTa011FakeActivities(input.pipelineScenario ?? "happy", {
    ...(input.trustedTokensPerInvocation !== undefined
      ? { trustedTokensPerInvocation: input.trustedTokensPerInvocation }
      : {}),
  });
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
    startCampaign: async (repoRoot, planRev, budget) => {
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
          ...(budget?.maxProviderInvocationAttempts !== undefined
            ? {
                maxProviderInvocationAttempts:
                  budget.maxProviderInvocationAttempts,
              }
            : {}),
          ...(budget?.maxTotalTokens !== undefined
            ? { maxTotalTokens: budget.maxTotalTokens }
            : {}),
          ...(budget?.budgetStopThresholdPercent !== undefined
            ? {
                budgetStopThresholdPercent: budget.budgetStopThresholdPercent,
              }
            : {}),
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(repoRoot)),
          proveRuntimeFreshness: proveTestRuntimeFreshness,
          ...(budget?.maxTotalTokens !== undefined
            ? {
                assertTokenBudgetSupported: () => {
                  return;
                },
              }
            : {}),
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

describe("TA030 same-phase budget continuation", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-same-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("32/34. no budget keeps existing start/complete behavior", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "no budget");
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    const status = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    ).catch(() => null);
    void status;
  });

  it("35/36/37/40. same-phase invocation budget exhausts before next RunTask", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "inv cap");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 2,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "resource_budget_exhausted",
    );
    assert.equal(paused.resumeAllowed, false);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.completedCount, 1);
    assert.ok(
      paused.resourceBudget?.exhaustedDimensions.includes(
        "provider_invocations",
      ),
    );
    const runTasks = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(runTasks, 1);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    await new Promise((r) => setTimeout(r, 500));
    const still = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(still.pauseReason, "resource_budget_exhausted");
    assert.equal(still.resumeAllowed, false);
  });
});

describe("TA030 cap extension and resume", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-cap-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("48/54/55/56. sufficient absolute cap then explicit resume starts next task once", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "cap raise");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 2,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_exhausted",
    );
    const insufficient = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxProviderInvocationAttempts: 2 },
    );
    assert.equal(insufficient.kind, "applied");
    if (insufficient.kind === "applied") {
      assert.equal(insufficient.noop, true);
    }
    const stillPaused = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(stillPaused.resumeAllowed, false);
    const raised = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxProviderInvocationAttempts: 100 },
    );
    assert.equal(raised.kind, "applied");
    if (raised.kind === "applied") {
      assert.equal(raised.resumeAllowed, true);
      assert.equal(raised.noop, false);
    }
    const afterRaise = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(afterRaise.campaignStatus, "paused");
    assert.equal(afterRaise.resumeAllowed, true);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      1,
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 3);
    }
  });
});

describe("TA030 resource vs phase two-gate", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-phase-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("65/66/67. budget pause wins; after cap+resume phase_boundary; then next-phase starts once", async () => {
    const planRev = writeCommitPlan(repoRoot, TWO_PHASE_PLAN, "two gate");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 4,
    });
    const budgetPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "resource_budget_exhausted",
    );
    assert.equal(budgetPaused.completedCount, 2);
    assert.equal(budgetPaused.phaseBoundary, null);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
    await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxProviderInvocationAttempts: 50 },
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const phasePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" && s.pauseReason === "phase_boundary",
    );
    assert.equal(phasePaused.phaseBoundary?.nextTaskKey, "t102");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      3,
    );
  });
});

describe("TA030 operator pause then resource", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-op-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("59/60. operator pause wins; after resume resource pause before next task", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "op then budget");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 2,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t100",
    );
    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    const opPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(opPaused.pauseReason, "after_commit_before_next");
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const resourcePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_exhausted",
    );
    assert.equal(resourcePaused.completedCount, 1);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      1,
    );
  });
});

describe("TA030 checkout then resource", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-co-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      commitScenario: "checkout_sync_failed",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("61/62. checkout sync wins; after proof resource pause before next task", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "sync budget");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 2,
    });
    const syncPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(syncPaused.completedCount, 1);
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const resourcePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_exhausted",
    );
    assert.equal(resourcePaused.completedCount, 1);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      1,
    );
  });
});

describe("TA030 blocked usage retained", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-blk-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      pipelineScenario: "executor_external_block",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("63/64. blocked reason wins and usage remains cumulative", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "blocked usage");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 50,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "run_task_blocked",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.ok(
      (paused.resourceBudget?.usage.providerInvocationAttempts ?? 0) >= 1,
    );
  });
});

describe("TA030 accounting unproven token cap", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-unp-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("43/44/45. unavailable tokens with token cap pause unproven; resume cannot bypass", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "unproven");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxTotalTokens: 1_000_000,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_accounting_unproven",
    );
    assert.equal(paused.resumeAllowed, false);
    assert.equal(paused.resourceBudget?.accountingStatus, "unproven");
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    await new Promise((r) => setTimeout(r, 400));
    const still = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(still.pauseReason, "resource_accounting_unproven");
    assert.equal(still.resumeAllowed, false);
  });

  it("C7/C8. cap update result matches query; resume still starts zero next RunTask", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "unproven cap");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxTotalTokens: 1_000_000,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_accounting_unproven",
    );
    const updated = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxTotalTokens: 9_000_000 },
    );
    assert.equal(updated.kind, "applied");
    if (updated.kind === "applied") {
      assert.equal(updated.resumeAllowed, false);
    }
    const queried = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(queried.resumeAllowed, false);
    if (updated.kind === "applied") {
      assert.equal(queried.resumeAllowed, updated.resumeAllowed);
    }
    const childrenBefore = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    await new Promise((r) => setTimeout(r, 400));
    const still = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(still.pauseReason, "resource_accounting_unproven");
    assert.equal(still.resumeAllowed, false);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      childrenBefore,
    );
  });
});

describe("TA030 final-task completion despite budget", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-fin-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("39. last task may overshoot continuation budget and campaign still completes", async () => {
    const oneTask = `# Tasks

## Phase 12: Only

- [ ] T100 Only (depends: none)
`;
    const planRev = writeCommitPlan(repoRoot, oneTask, "final overshoot");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 1,
    });
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
  });
});

describe("TA030 correction A — start/adopt current policy", () => {
  it("A1. development:start 1.0.0 rejected before Temporal start", async () => {
    let starts = 0;
    await assert.rejects(
      () =>
        startDevelopmentRunWorkflow(
          {
            workflow: {
              start: async () => {
                starts += 1;
                throw new Error("must not start");
              },
            },
          } as never,
          { address: "127.0.0.1:7233", namespace: TEST_NAMESPACE },
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: ZERO_REVISION,
            sourcePlanLocator: PLAN_LOCATOR,
            orchestrationPolicyVersion: "1.0.0",
            policyVersion: "1.0.0",
          },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    assert.equal(starts, 0);
  });

  it("A2. development:adopt 1.0.0 rejected before Temporal start", async () => {
    let starts = 0;
    await assert.rejects(
      () =>
        adoptDevelopmentRunWorkflow(
          {
            workflow: {
              start: async () => {
                starts += 1;
                throw new Error("must not start");
              },
            },
          } as never,
          { address: "127.0.0.1:7233", namespace: TEST_NAMESPACE },
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: ZERO_REVISION,
            sourcePlanLocator: PLAN_LOCATOR,
            baselineSourceLocator: "specs/demo/baseline.json",
            orchestrationPolicyVersion: "1.0.0",
            policyVersion: "1.0.0",
          },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    assert.equal(starts, 0);
  });
});

describe("TA030 correction B — missing resourceUsage fail-closed", () => {
  it("B1/B2. budget enabled + missing child resourceUsage => invariant, next RunTask=0", async () => {
    const repoRoot = initGitRepo("lewo-ta030-b1-");
    const twoTask = `# Tasks

## Phase 12: Only

- [ ] T080 First (depends: none)
- [ ] T101 Second (depends: T080)
`;
    const planRev = writeCommitPlan(repoRoot, twoTask, "missing usage");
    const env = await createOrchestrationTestEnv();
    installTestRuntimeIdentityEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const registry = makeRegistry(repoRoot);
    const planActs = createPlanActivities(registry);
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: ta016HarnessWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);
    const activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...planActs,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
          assertDevelopmentRuntimeIdentity:
            planActs.assertDevelopmentRuntimeIdentity,
        },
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
          maxProviderInvocationAttempts: 1_000_000,
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority(baseAuthorityEnv(repoRoot)),
          proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      const result = await getDevelopmentRunResult(
        env.client,
        started.workflowId,
      );
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.kind, "supervisor");
        assert.equal(result.supervisorFailureKind, "campaign_invariant_failed");
      }
      assert.equal(
        await countRunTaskChildren(env, started.workflowId, started.runId),
        1,
      );
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
      await env.teardown();
    }
  });
});

describe("TA030 correction B7 — failed retry-safe usage folded", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-b7-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
      pipelineScenario: "impl_report_rejected",
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("B7. failed retry-safe RunTask with resourceUsage is folded before pause", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "failed usage");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 50,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "run_task_failed_retryable",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.ok(
      (paused.resourceBudget?.usage.providerInvocationAttempts ?? 0) >= 1,
    );
  });
});

function decodeFirstHistoryPayload(payloads: unknown): unknown {
  assert.ok(Array.isArray(payloads) && payloads.length > 0, "missing history payload");
  const first = payloads[0] as { data?: Uint8Array | string | null };
  assert.ok(first?.data, "missing history payload data");
  const buf =
    typeof first.data === "string"
      ? Buffer.from(first.data, "base64")
      : Buffer.from(first.data);
  return JSON.parse(buf.toString("utf8"));
}

describe("TA030 correction #2 — raw DevelopmentRun current-policy Workflow gate", () => {
  it("D1. raw new DevelopmentRun 1.0.0 fails closed; zero RunTask/CommitTask children", async () => {
    const repoRoot = initGitRepo("lewo-ta030-d1-");
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "d1 raw 1.0.0");
    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);
    const run = orchWorker.run();
    try {
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: planRev,
          sourcePlanLocator: PLAN_LOCATOR,
        },
        makeRegistry(repoRoot),
      );
      const input = decodeDevelopmentRunInput({
        plan,
        executionBaseRevision: planRev,
        runTaskRequestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa30",
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
      });
      const handle = await env.client.workflow.start(
        DEVELOPMENT_RUN_WORKFLOW_NAME,
        {
          taskQueue: TASK_QUEUES.orchestration,
          workflowId: buildDevelopmentRunWorkflowId(
            plan.sourceRepositoryKey,
            plan.planDigest,
          ),
          args: [input],
          ...DEVELOPMENT_RUN_START_ID_POLICIES,
        },
      );
      await assert.rejects(
        () => handle.result(),
        (error: unknown) => {
          const parts: string[] = [];
          let cur: unknown = error;
          for (let i = 0; i < 8 && cur instanceof Error; i += 1) {
            parts.push(cur.message);
            cur = cur.cause;
          }
          const joined = parts.join(" | ");
          return (
            joined.includes("orchestration_invariant_failed") ||
            joined.includes("current orchestration policy required")
          );
        },
      );
      assert.equal(
        await countRunTaskChildren(env, handle.workflowId, handle.firstExecutionRunId),
        0,
      );
      assert.equal(
        await countNamedChildren(
          env,
          handle.workflowId,
          handle.firstExecutionRunId,
          "CommitTaskWorkflow",
        ),
        0,
      );
      const history = await env.client.workflowService.getWorkflowExecutionHistory({
        namespace,
        execution: {
          workflowId: handle.workflowId,
          runId: handle.firstExecutionRunId,
        },
      });
      const scheduled = (history.history?.events ?? []).filter(
        (event) => event.activityTaskScheduledEventAttributes != null,
      );
      assert.equal(scheduled.length, 0);
    } finally {
      orchWorker.shutdown();
      await Promise.allSettled([run.catch(() => undefined)]);
      await env.teardown();
    }
  });

  it("D3. brand-new raw start with a v4 checkpoint is rejected as forged continuation", async () => {
    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    const orchWorker = await Worker.create(orchOptions);
    const run = orchWorker.run();
    try {
      const workflowId = buildDevelopmentRunWorkflowId(
        REPO_KEY,
        `sha256:${"d".repeat(64)}`,
      );
      await assert.rejects(
        () =>
          env.client.workflow.execute(DEVELOPMENT_RUN_WORKFLOW_NAME, {
            workflowId,
            taskQueue: TASK_QUEUES.orchestration,
            args: [
              {
                schemaVersion: "development-run-checkpoint/4",
                plan: {},
                completed: [],
                executionBaseRevision: ZERO_REVISION,
                orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
                policyVersion: "1.0.0",
                status: "running",
              },
            ],
            ...DEVELOPMENT_RUN_START_ID_POLICIES,
          }),
        (error: unknown) => {
          const parts: string[] = [];
          let cur: unknown = error;
          for (let i = 0; i < 8 && cur instanceof Error; i += 1) {
            parts.push(cur.message);
            cur = cur.cause;
          }
          const joined = parts.join(" | ");
          return (
            joined.includes("orchestration_invariant_failed") ||
            joined.includes("initial start rejected")
          );
        },
      );
    } finally {
      orchWorker.shutdown();
      await Promise.allSettled([run.catch(() => undefined)]);
      await env.teardown();
    }
  });
});

describe("TA030 correction #2 — current-policy initial and Continue-As-New", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-d2-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("D2. raw new DevelopmentRun passes the current-policy gate", async () => {
    const oneTask = `# Tasks

## Phase 12: Only

- [ ] T100 Only (depends: none)
`;
    const planRev = writeCommitPlan(repoRoot, oneTask, "d2 raw current policy");
    const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
    harness.commitFakes.control.resetBaseRevision(tip);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      makeRegistry(repoRoot),
    );
    installTestRuntimeIdentityEnv();
    const freshness = proveTestRuntimeFreshness();
    const input = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: tip,
      runTaskRequestCorrelationId: randomUUID(),
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: "1.0.0",
      completionBaseline: null,
      requiredRuntimeIdentity: freshness.runtimeIdentity,
    });
    const handle = await harness.env.client.workflow.start(
      DEVELOPMENT_RUN_WORKFLOW_NAME,
      {
        taskQueue: TASK_QUEUES.orchestration,
        workflowId: buildDevelopmentRunWorkflowId(
          plan.sourceRepositoryKey,
          plan.planDigest,
        ),
        args: [input],
        ...DEVELOPMENT_RUN_START_ID_POLICIES,
      },
    );
    const result = await getDevelopmentRunResult(
      harness.env.client,
      handle.workflowId,
    );
    assert.equal(result.outcome, "completed");
  });

  it("D4. genuine TA030 Continue-As-New preserves the current orchestration policy", async () => {
    const twoTask = `# Tasks

## Phase 12: Only

- [ ] T100 First (depends: none)
- [ ] T101 Second (depends: T100)
`;
    const planRev = writeCommitPlan(repoRoot, twoTask, "d4 can current policy");
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    const history = await harness.env.client.workflowService.getWorkflowExecutionHistory(
      {
        namespace: harness.env.namespace ?? TEST_NAMESPACE,
        execution: { workflowId: started.workflowId, runId: started.runId },
      },
    );
    const can = (history.history?.events ?? []).find(
      (event) => event.workflowExecutionContinuedAsNewEventAttributes != null,
    );
    assert.ok(can, "expected Continue-As-New after first task");
    const checkpoint = decodeFirstHistoryPayload(
      can.workflowExecutionContinuedAsNewEventAttributes?.input?.payloads,
    ) as { orchestrationPolicyVersion?: string };
    assert.equal(checkpoint.orchestrationPolicyVersion, SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  });
});

describe("TA030 correction #3 — threshold pause and policy updates", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-thr-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      pipelineScenario: "every_task_one_changes_required",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("T31/T32/T33/T34. same-phase 80% pause after T101; T102 does not start", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "threshold 80");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "resource_budget_threshold_reached",
    );
    assert.equal(paused.completedCount, 2);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.resumeAllowed, false);
    assert.equal(paused.resourceBudget?.policy.stopThresholdBasisPoints, 8000);
    assert.equal(
      paused.resourceBudget?.continuationThreshold.providerInvocationAttempts,
      8,
    );
    assert.equal(
      paused.resourceBudget?.remainingToThreshold.providerInvocationAttempts,
      0,
    );
    assert.ok(
      (paused.resourceBudget?.remainingToHardCap.providerInvocationAttempts ?? -1) >= 1,
    );
    assert.deepEqual(paused.resourceBudget?.thresholdReachedDimensions, [
      "provider_invocations",
    ]);
    assert.deepEqual(paused.resourceBudget?.exhaustedDimensions, []);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });

  it("T36. cap raise 10->12 clears threshold eligibility without auto-resume", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "cap raise thr");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    const raised = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxProviderInvocationAttempts: 12 },
    );
    assert.equal(raised.kind, "applied");
    if (raised.kind === "applied") {
      assert.equal(raised.resumeAllowed, true);
    }
    const after = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(after.campaignStatus, "paused");
    assert.equal(after.resumeAllowed, true);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });

  it("T37. threshold raise 8000->9000 clears eligibility without auto-resume", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "thr raise");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    const raised = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { stopThresholdBasisPoints: 9000 },
    );
    assert.equal(raised.kind, "applied");
    if (raised.kind === "applied") {
      assert.equal(raised.resumeAllowed, true);
      assert.equal(raised.noop, false);
    }
    const after = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(after.campaignStatus, "paused");
    assert.equal(after.pauseReason, "resource_budget_threshold_reached");
    assert.equal(after.resumeAllowed, true);
    assert.equal(after.resourceBudget?.policy.stopThresholdBasisPoints, 9000);
  });

  it("T38/T39. lower threshold stays ineligible; same-value update is noop", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "thr lower");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    const same = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { stopThresholdBasisPoints: 8000 },
    );
    assert.equal(same.kind, "applied");
    if (same.kind === "applied") {
      assert.equal(same.noop, true);
    }
    const lowered = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { stopThresholdBasisPoints: 7000 },
    );
    assert.equal(lowered.kind, "applied");
    if (lowered.kind === "applied") {
      assert.equal(lowered.resumeAllowed, false);
      assert.equal(lowered.noop, false);
    }
  });

  it("T40/T42/T44. sync-defaults same value is noop and does not auto-resume", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "sync defaults");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    const synced = await syncDevelopmentRunBudgetDefaults(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(synced.kind, "applied");
    if (synced.kind === "applied") {
      assert.equal(synced.noop, true);
    }
    const changed = await syncDevelopmentRunBudgetDefaults(
      harness.env.client,
      started.workflowId,
      { stopThresholdBasisPoints: 7500 },
    );
    assert.equal(changed.kind, "applied");
    if (changed.kind === "applied") {
      assert.equal(changed.noop, false);
      assert.equal(changed.currentPolicy.stopThresholdBasisPoints, 7500);
    }
    const after = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(after.campaignStatus, "paused");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });

  it("T47. raw resume signal cannot bypass threshold pause", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "raw resume thr");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    const before = await countRunTaskChildren(
      harness.env,
      started.workflowId,
      started.runId,
    );
    const handle = harness.env.client.workflow.getHandle(started.workflowId);
    await handle.signal(REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL);
    await new Promise((r) => setTimeout(r, 400));
    const still = await queryDevelopmentRunStatus(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(still.pauseReason, "resource_budget_threshold_reached");
    assert.equal(still.resumeAllowed, false);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      before,
    );
  });
});

describe("TA030 correction #3 — hard overshoot vs threshold", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-ov-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("T35. task that crosses hard cap pauses exhausted not threshold", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "overshoot");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 3,
    });
    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        (s.pauseReason === "resource_budget_exhausted" ||
          s.pauseReason === "resource_budget_threshold_reached"),
    );
    assert.equal(paused.pauseReason, "resource_budget_exhausted");
    assert.notEqual(paused.pauseReason, "resource_budget_threshold_reached");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });
});

describe("TA030 correction #3 — resource threshold then phase two-gate", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-tg-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      pipelineScenario: "every_task_one_changes_required",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("T48. threshold pause before phase_boundary; second resume starts Phase-13 once", async () => {
    const planRev = writeCommitPlan(repoRoot, TWO_PHASE_PLAN, "thr two gate");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    const thresholdPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    assert.equal(thresholdPaused.phaseBoundary, null);
    assert.equal(thresholdPaused.completedCount, 2);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
    const raised = await setDevelopmentRunBudgetCapUpdate(
      harness.env.client,
      started.workflowId,
      { maxProviderInvocationAttempts: 100 },
    );
    assert.equal(raised.kind, "applied");
    if (raised.kind === "applied") {
      assert.equal(raised.resumeAllowed, true);
    }
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const phasePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "phase_boundary",
    );
    assert.equal(phasePaused.phaseBoundary?.nextPhaseKey, "phase-13");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      3,
    );
  });
});

describe("TA030 correction #3 — operator then threshold", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-op2-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      pipelineScenario: "every_task_one_changes_required",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("T49/T50. operator pause wins; after resume threshold pause before next task", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "op then thr");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.stage === "TASK_RUNNING" && s.activeTaskKey === "t101",
    );
    await pauseDevelopmentRun(harness.env.client, started.workflowId);
    const opPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.campaignStatus === "paused",
    );
    assert.equal(opPaused.pauseReason, "after_commit_before_next");
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const resourcePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    assert.equal(resourcePaused.completedCount, 2);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });
});

describe("TA030 correction #3 — checkout then threshold", () => {
  let harness: Ta030Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta030-co2-");
    harness = await createTa030Harness({
      registry: makeRegistry(repoRoot),
      pipelineScenario: "every_task_one_changes_required",
      commitScenario: "checkout_sync_failed",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("T51/T52. checkout wins first; after proof threshold pause before next task", async () => {
    const planRev = writeCommitPlan(repoRoot, SAME_PHASE_PLAN, "co then thr");
    const started = await harness.startCampaign(repoRoot, planRev, {
      maxProviderInvocationAttempts: 10,
    });
    const syncPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(syncPaused.completedCount, 1);
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const resourcePaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) => s.pauseReason === "resource_budget_threshold_reached",
    );
    assert.equal(resourcePaused.completedCount, 2);
    assert.equal(
      await countRunTaskChildren(
        harness.env,
        started.workflowId,
        started.runId,
      ),
      2,
    );
  });
});
