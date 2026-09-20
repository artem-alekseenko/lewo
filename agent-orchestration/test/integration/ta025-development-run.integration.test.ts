/**
 * TA025 Temporal campaign coverage:
 * - checkout sync failure after successful commit → PAUSED
 *   (completion retained; no next RunTask)
 * - successful sync → next task may start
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
import {
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import { installTestRuntimeIdentityEnv, proveTestRuntimeFreshness } from "../helpers/ta026-runtime-freshness.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import { resumeDevelopmentRun } from "../../src/client/development-run-control.js";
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
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";

const REPO_KEY = "ta025-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const ZERO_REVISION = "0".repeat(40);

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
  runGit(repoRoot, ["config", "user.email", "ta025@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA025"]);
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

interface Ta025Harness {
  env: TestWorkflowEnvironment;
  commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  startCampaign: (
    repoRoot: string,
    planRev: string,
  ) => Promise<StartDevelopmentRunResponse>;
  shutdown: () => Promise<void>;
}

async function createTa025Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario: PipelineScenario;
  commitScenario?: Ta017CommitScenario;
  initialBaseRevision: string;
  commitPauseOnce?: boolean;
}): Promise<Ta025Harness> {
  const env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
  const namespace = env.namespace ?? TEST_NAMESPACE;
  const fakes = createTa011FakeActivities(input.pipelineScenario);
  const planActs = createPlanActivities(input.registry);
  const commitFakes = createTa017FakeCommitActivities({
    initialBaseRevision: input.initialBaseRevision,
    proveWorkerAuthority: {
      repositoryKey: REPO_KEY,
      targetRef: "refs/heads/main",
    },
    ...(input.commitScenario !== undefined
      ? { scenario: input.commitScenario }
      : {}),
    ...(input.commitPauseOnce === true ? { pauseOnce: true } : {}),
  });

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

  const runs = [orchWorker.run(), ...activityWorkers.map((w) => w.run())];

  return {
    env,
    commitFakes,
    startCampaign: async (repoRoot, planRev) => {
      const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
      commitFakes.control.resetBaseRevision(tip);
      return startDevelopmentRunWorkflow(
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

describe("TA025 campaign — checkout sync failure pauses before next task", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-pause-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "checkout_sync_failed",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("11 — sync failure after commit: completion retained; PAUSED; no next RunTask until coherent", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 two-task plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.completedCount, 1);
    assert.equal(paused.autonomousCompletedCount, 1);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.commitWorkflowId, null);

    // Resume while still incoherent → re-enter pause (no next task).
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const pausedAgain = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required" &&
        s.completedCount === 1,
    );
    assert.equal(pausedAgain.completedCount, 1);

    // Operator repair proof: mark coherent, then resume → campaign completes.
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
      assert.equal(result.completed[0]!.taskKey, "t001");
      assert.equal(result.completed[1]!.taskKey, "t002");
    }
  });
});

describe("TA025 campaign — target-ref mismatch pauses; operator repair on resume", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-refdrift-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "checkout_target_ref_mismatch",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("G — target-ref mismatch after commit: retain completion; PAUSED; resume only after operator restores ref", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 target-ref mismatch plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.completedCount, 1);
    assert.equal(paused.autonomousCompletedCount, 1);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.commitWorkflowId, null);
    // Trusted completion retained: execution base advanced to NEW commit.
    const committed = harness.commitFakes.control.lastCommitRevision();
    assert.ok(committed);
    assert.equal(harness.commitFakes.control.currentBaseRevision(), committed);

    // Resume while ref still drifted / prove fails → re-enter pause (no T002).
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const pausedAgain = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required" &&
        s.completedCount === 1,
    );
    assert.equal(pausedAgain.completedCount, 1);
    assert.equal(pausedAgain.activeTaskKey, null);

    // Operator/external repair: restore target-ref proof (workflow does not
    // roll the ref back automatically).
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
      assert.equal(result.completed[0]!.taskKey, "t001");
      assert.equal(result.completed[1]!.taskKey, "t002");
    }
  });
});

describe("TA025 campaign — successful sync allows next task", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-ok-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("12 — synchronized commit: next task may start and campaign completes", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 happy two-task plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
    }
    assert.equal(harness.commitFakes.counters.commits, 2);
  });
});

describe("TA025 campaign — Commit Worker config drift at resume prove", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-cfgdrift-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "checkout_sync_failed",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("H — drifted Worker targetRef (same OID) keeps PAUSED; restore then T002", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 config-drift plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(paused.completedCount, 1);
    const committed = harness.commitFakes.control.lastCommitRevision();
    assert.ok(committed);
    assert.equal(paused.executionBaseRevision, committed);

    // Simulate Commit Worker restart with drifted LEWO_COMMIT_TARGET_REF.
    // Alternate ref may point at the same NEW OID — still must fail closed.
    harness.commitFakes.control.setProveWorkerAuthority({
      repositoryKey: REPO_KEY,
      targetRef: "refs/heads/recovery",
    });
    harness.commitFakes.control.setCheckoutCoherent(true);

    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const stillPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required" &&
        s.completedCount === 1,
    );
    assert.equal(stillPaused.completedCount, 1);
    assert.equal(stillPaused.activeTaskKey, null);
    assert.equal(stillPaused.executionBaseRevision, committed);
    assert.equal(harness.commitFakes.counters.commits, 1);
    assert.ok(harness.commitFakes.counters.proves >= 1);
    const proveInput = harness.commitFakes.control.lastProveInput();
    assert.ok(proveInput);
    assert.equal(proveInput.sourceRepositoryKey, REPO_KEY);
    assert.equal(proveInput.targetRef, "refs/heads/main");
    assert.equal(proveInput.expectedCommitRevision, committed);

    // Restore original Worker authority + coherence; only then T002 may start.
    harness.commitFakes.control.setProveWorkerAuthority({
      repositoryKey: REPO_KEY,
      targetRef: "refs/heads/main",
    });
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
      assert.equal(result.completed[1]!.taskKey, "t002");
    }
    assert.equal(harness.commitFakes.counters.commits, 2);
  });
});

describe("TA025 campaign — legacy CommittedResult missing checkoutSynchronization", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-legacy-miss-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "legacy_committed_without_checkout_sync",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("F/G — ABSENT checkoutSynchronization is UNPROVEN: PAUSE; incoherent resume stays; repair then T002", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 legacy-missing-sync plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    const paused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required",
    );
    assert.equal(paused.completedCount, 1);
    assert.equal(paused.autonomousCompletedCount, 1);
    assert.equal(paused.activeTaskKey, null);
    assert.equal(paused.commitWorkflowId, null);
    const committed = harness.commitFakes.control.lastCommitRevision();
    assert.ok(committed);
    assert.equal(paused.executionBaseRevision, committed);
    assert.equal(harness.commitFakes.counters.commits, 1);

    // G — resume while still incoherent → remain PAUSED; no T002 / no 2nd commit.
    await resumeDevelopmentRun(harness.env.client, started.workflowId);
    const stillPaused = await pollStatus(
      harness.env.client,
      started.workflowId,
      (s) =>
        s.campaignStatus === "paused" &&
        s.pauseReason === "checkout_synchronization_required" &&
        s.completedCount === 1,
    );
    assert.equal(stillPaused.completedCount, 1);
    assert.equal(stillPaused.executionBaseRevision, committed);
    assert.equal(stillPaused.activeTaskKey, null);
    assert.equal(harness.commitFakes.counters.commits, 1);
    assert.ok(harness.commitFakes.counters.proves >= 1);
    const proveInput = harness.commitFakes.control.lastProveInput();
    assert.ok(proveInput);
    assert.equal(proveInput.sourceRepositoryKey, REPO_KEY);
    assert.equal(proveInput.targetRef, "refs/heads/main");
    assert.equal(proveInput.expectedCommitRevision, committed);

    // Operator repair → resume → only then T002.
    harness.commitFakes.control.setCheckoutCoherent(true);
    await resumeDevelopmentRun(harness.env.client, started.workflowId);

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
      assert.equal(result.completed[0]!.taskKey, "t001");
      assert.equal(result.completed[1]!.taskKey, "t002");
    }
    assert.equal(harness.commitFakes.counters.commits, 2);
  });
});

describe("TA025 campaign — explicit not_required advances (not conflated with ABSENT)", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-explicit-nr-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "checkout_sync_not_required",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("H — explicit checkoutSynchronization not_required does not pause; campaign completes", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 explicit-not-required plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome === "completed") {
      assert.equal(result.completed.length, 2);
    }
    assert.equal(harness.commitFakes.counters.commits, 2);
    assert.equal(harness.commitFakes.counters.proves, 0);
  });
});

describe("TA025 campaign — cancel during settlement vs checkout pause", () => {
  let harness: Ta025Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta025-cancel-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa025Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "checkout_sync_failed",
      commitPauseOnce: true,
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("I — cancel during commit settlement: cancelled-after-commit; no TA025 pause; no T002", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T001 First task (depends: none)",
        "- [ ] T002 Second task (depends: T001)",
        "",
      ].join("\n"),
      "ta025 cancel-during-settlement plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    await harness.commitFakes.control.waitUntilPaused();
    const handle = harness.env.client.workflow.getHandle(started.workflowId);
    await handle.cancel();
    harness.commitFakes.control.releasePause();

    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "cancelled");
    if (
      result.outcome === "cancelled" &&
      "kind" in result &&
      result.kind === "after_commit"
    ) {
      assert.equal(result.completed.length, 1);
      assert.equal(result.completed[0]!.taskKey, "t001");
      assert.equal(
        result.executionBaseRevision,
        result.completed[0]!.committedRevision,
      );
    } else {
      assert.fail(
        `expected cancelled kind=after_commit, got ${JSON.stringify(result)}`,
      );
    }
    // Intentional TA017 ordering: cancel-after-commit wins over TA025 PAUSED.
    // No next RunTask, no resume prove, no automatic ref rollback.
    assert.equal(harness.commitFakes.counters.commits, 1);
    assert.equal(harness.commitFakes.counters.proves, 0);
  });
});
