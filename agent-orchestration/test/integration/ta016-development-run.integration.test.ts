/**
 * TA016 DevelopmentRunWorkflow Temporal integration coverage.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import { ApplicationFailure } from "@temporalio/common";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import { requestRunTaskCancellation } from "../../src/client/cancel.js";
import {
  DEVELOPMENT_RUN_START_ID_POLICIES,
  DEVELOPMENT_RUN_WORKFLOW_NAME,
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import {
  ORDINARY_WORKFLOW_START_ID_POLICIES,
  startRunTaskWorkflow,
} from "../../src/client/start.js";
import { createPlanActivities } from "../../src/plan/activities.js";
import { bindTrustedPlanWithRegistry } from "../../src/plan/bind.js";
import { computePlanDigest } from "../../src/plan/canonicalize.js";
import type { TrustedTaskExecutionAuthority } from "../../src/plan/execution-authority.js";
import { brandTaskDefinitionDigest } from "../../src/decode/digests.js";
import { decodeDevelopmentRunInput } from "../../src/decode/development-run.js";
import { buildDevelopmentRunWorkflowId } from "../../src/pure/development-run-workflow-id.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { ConfigRepositoryRegistry } from "../../src/workspace/repository-registry.js";
import { createTa011FakeActivities } from "../helpers/ta011-fake-pipeline.js";
import {
  orchestrationWorkflowsPath,
  ta016HarnessWorkflowsPath,
} from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";

const REPO_KEY = "ta016-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const FROZEN_SENTINEL = "TA016_FROZEN_DEF_SENTINEL_9f3a2c";
const MUTATED_SENTINEL = "TA016_MUTATED_DEF_SENTINEL_7b1e4d";

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function writeCommitPlan(
  repoRoot: string,
  content: string,
  message: string,
): string {
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content);
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makeCampaignRepo(): {
  repoRoot: string;
  planSourceRevision: string;
  tipRevision: string;
  registry: ConfigRepositoryRegistry;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-int-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA016"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);

  const planSourceRevision = writeCommitPlan(
    repoRoot,
    [
      "# Tasks",
      "",
      `- [ ] T001 First root ${FROZEN_SENTINEL} (depends: none)`,
      "- [ ] T002 Second root (depends: none)",
      "- [ ] T003 Depends (depends: T001)",
      "",
    ].join("\n"),
    "plan A frozen",
  );

  const tipRevision = writeCommitPlan(
    repoRoot,
    [
      "# Tasks",
      "",
      `- [ ] T001 First root ${MUTATED_SENTINEL} (depends: none)`,
      "- [ ] T002 Second root (depends: none)",
      "- [ ] T003 Depends (depends: T001)",
      "",
    ].join("\n"),
    "plan B mutated tip",
  );

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  return { repoRoot, planSourceRevision, tipRevision, registry };
}

describe("TA016 DevelopmentRunWorkflow integration", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let activityWorkers: Worker[];
  let runs: Promise<void>[];
  let repoRoot: string;
  let planSourceRevision: string;
  let tipRevision: string;
  let registry: ConfigRepositoryRegistry;
  let counters: ReturnType<typeof createTa011FakeActivities>["counters"];
  let capturedExecutorAuthorities: Array<
    TrustedTaskExecutionAuthority | undefined
  >;

  before(async () => {
    const repo = makeCampaignRepo();
    repoRoot = repo.repoRoot;
    planSourceRevision = repo.planSourceRevision;
    tipRevision = repo.tipRevision;
    registry = repo.registry;

    env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    counters = fakes.counters;
    capturedExecutorAuthorities = [];

    const planActs = createPlanActivities(registry);
    const originalRunExecutor = fakes.executorActivities.runExecutor;

    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    orchWorker = await Worker.create(orchOptions);

    activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
        },
      }),
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.executor,
        activities: {
          ...fakes.executorActivities,
          runExecutor: async (input: {
            taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
            [key: string]: unknown;
          }) => {
            capturedExecutorAuthorities.push(input.taskDefinitionAuthority);
            return originalRunExecutor(input as never);
          },
        },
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

    runs = [orchWorker.run(), ...activityWorkers.map((w) => w.run())];
  });

  after(async () => {
    orchWorker.shutdown();
    for (const w of activityWorkers) {
      w.shutdown();
    }
    await Promise.allSettled(runs);
    await env.teardown();
  });

  function config() {
    return {
      address: env.address,
      namespace: env.namespace ?? TEST_NAMESPACE,
    };
  }

  function baseAuthorityEnv() {
    return {
      LEWO_REPOSITORY_KEY: REPO_KEY,
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    };
  }

  async function startCampaign(planRev: string) {
    return startDevelopmentRunWorkflow(
      env.client,
      config(),
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
      },
      {
        loadBaseAuthority: () =>
          loadAuthorizedRerunBaseAuthority(baseAuthorityEnv()),
      },
    );
  }

  it("K/Q/R/G — ReadyForExplicitCommit: one child, zero commit, no sentinel in history", async () => {
    assert.deepEqual(DEVELOPMENT_RUN_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });

    const beforeExecutor = counters.executorSpawns;
    const started = await startCampaign(planSourceRevision);

    assert.notEqual(started.planSourceRevision, started.executionBaseRevision);
    assert.equal(started.planSourceRevision, planSourceRevision);
    assert.equal(started.executionBaseRevision, tipRevision);

    const result = await getDevelopmentRunResult(env.client, started.workflowId);
    assert.equal(result.outcome, "ready_for_explicit_commit");
    if (result.outcome !== "ready_for_explicit_commit") {
      return;
    }
    assert.equal(result.taskKey, "t001");
    assert.equal(
      result.sourceRunTaskWorkflowId,
      buildWorkflowId(REPO_KEY, "t001"),
    );
    assert.ok(result.sourceRunTaskFirstExecutionRunId.length > 0);
    assert.equal(result.readyForCommit.outcome, "ready_for_commit");

    const desc = await env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "COMPLETED");

    assert.equal(counters.executorSpawns, beforeExecutor + 1);
    const auth = capturedExecutorAuthorities.find((a) => a?.taskKey === "t001");
    assert.ok(auth, "campaign authority reached executor Activity");
    assert.equal(auth.planSourceRevision, planSourceRevision);
    assert.equal(auth.definitionDigest, result.definitionDigest);

    const history = await env.client.workflowService.getWorkflowExecutionHistory(
      {
        namespace: config().namespace,
        execution: {
          workflowId: started.workflowId,
          runId: started.runId,
        },
      },
    );
    const historyJson = JSON.stringify(history);
    assert.equal(
      historyJson.includes(FROZEN_SENTINEL),
      false,
      "full task definition sentinel must not appear in DevelopmentRun Event History",
    );
    assert.equal(historyJson.includes(MUTATED_SENTINEL), false);

    const childHistory =
      await env.client.workflowService.getWorkflowExecutionHistory({
        namespace: config().namespace,
        execution: {
          workflowId: result.sourceRunTaskWorkflowId,
          runId: result.sourceRunTaskFirstExecutionRunId,
        },
      });
    const childHistoryJson = JSON.stringify(childHistory);
    assert.equal(
      childHistoryJson.includes(FROZEN_SENTINEL),
      false,
      "full task definition sentinel must not appear in RunTask child Event History",
    );
    assert.equal(childHistoryJson.includes(MUTATED_SENTINEL), false);

    const childStarts = (history.history?.events ?? []).filter((e) => {
      const type = String(e.eventType ?? "");
      return (
        type.includes("START_CHILD_WORKFLOW_EXECUTION_INITIATED") ||
        e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
          ?.name !== undefined
      );
    });
    assert.equal(
      childStarts.length,
      1,
      `expected exactly one child start, got ${childStarts.length}`,
    );
    const childType =
      childStarts[0]?.startChildWorkflowExecutionInitiatedEventAttributes
        ?.workflowType?.name;
    assert.equal(childType, "RunTaskWorkflow");
    assert.equal(
      childStarts.filter(
        (e) =>
          e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
            ?.name === "CommitTaskWorkflow",
      ).length,
      0,
    );
  });

  it("E — bound plan selects t001 as lowest ordinal root", () => {
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    assert.equal(plan.tasks[0]?.taskKey, "t001");
    assert.equal(plan.tasks[0]?.ordinal, 0);
  });

  it("H — direct RunTask with forged campaign authority fails before Activities", async () => {
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const forged: TrustedTaskExecutionAuthority = {
      schemaVersion: "task-execution-authority/1",
      planDigest: plan.planDigest,
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision,
      sourcePlanLocator: PLAN_LOCATOR,
      taskKey: "t002",
      definitionDigest: plan.tasks.find((t) => t.taskKey === "t002")!
        .definitionDigest,
    };

    const before = counters.executorSpawns;
    await assert.rejects(
      () =>
        env.client.workflow.execute("RunTaskWorkflow", {
          workflowId: buildWorkflowId(REPO_KEY, "t002"),
          taskQueue: TASK_QUEUES.orchestration,
          args: [
            {
              repositoryKey: REPO_KEY,
              taskKey: "t002",
              baseRevision: tipRevision,
              requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
              orchestrationPolicyVersion: "1.0.0",
              policyVersion: "1.0.0",
              taskDefinitionAuthority: forged,
            },
          ],
          ...ORDINARY_WORKFLOW_START_ID_POLICIES,
        }),
      (error: unknown) => {
        const parts: string[] = [];
        let cur: unknown = error;
        for (let i = 0; i < 5 && cur instanceof Error; i += 1) {
          parts.push(cur.message);
          cur = cur.cause;
        }
        const joined = parts.join(" | ");
        return (
          joined.includes("orchestration_invariant_failed") ||
          joined.includes("campaign taskDefinitionAuthority") ||
          joined.includes("Temporal parent")
        );
      },
    );
    assert.equal(counters.executorSpawns, before);
  });

  it("S — duplicate / closed campaign reuse rejected", async () => {
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const workflowId = buildDevelopmentRunWorkflowId(REPO_KEY, plan.planDigest);

    await assert.rejects(
      () => startCampaign(planSourceRevision),
      (error: unknown) => {
        if (error instanceof WorkflowExecutionAlreadyStartedError) {
          return true;
        }
        if (!(error instanceof Error)) {
          return false;
        }
        return (
          error.message.includes("development:start rejected") ||
          error.message.includes(workflowId)
        );
      },
    );
  });

  it("T — conflicting closed RunTask ID is not reusable (REJECT_DUPLICATE)", async () => {
    const occupied = await startRunTaskWorkflow(env.client, config(), {
      repositoryKey: REPO_KEY,
      taskKey: "t050",
      baseRevision: tipRevision,
      requestCorrelationId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: "1.0.0",
    });
    await requestRunTaskCancellation(env.client, occupied.workflowId);
    await env.client.workflow
      .getHandle(occupied.workflowId)
      .result()
      .catch(() => undefined);

    await assert.rejects(
      () =>
        startRunTaskWorkflow(env.client, config(), {
          repositoryKey: REPO_KEY,
          taskKey: "t050",
          baseRevision: tipRevision,
          requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        }),
      (error: unknown) =>
        error instanceof Error &&
        (error.message.includes("ordinary workflow:start rejected") ||
          error instanceof WorkflowExecutionAlreadyStartedError ||
          error.message.includes("already started")),
    );
  });

  it("U — Worker restart after confirmed TASK_RUNNING resumes same durable execution", async () => {
    const restartRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-u-"));
    runGit(restartRepo, ["init"]);
    runGit(restartRepo, ["config", "user.email", "ta016@example.com"]);
    runGit(restartRepo, ["config", "user.name", "TA016"]);
    runGit(restartRepo, ["checkout", "-b", "main"]);
    const restartPlanRev = writeCommitPlan(
      restartRepo,
      [
        `# Tasks`,
        ``,
        `- [ ] T020 Restart path ${FROZEN_SENTINEL}_RESTART (depends: none)`,
        ``,
      ].join("\n"),
      "restart campaign plan",
    );
    const restartRegistry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: restartRepo,
    });

    const localEnv = await createOrchestrationTestEnv();
    const namespace = localEnv.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("pause_during_executor");
    const planActs = createPlanActivities(restartRegistry);

    let localOrch = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: localEnv.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const activityWorkersLocal = [
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
        },
      }),
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.executor,
        activities: fakes.executorActivities,
      }),
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.validation,
        activities: fakes.validationActivities,
      }),
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.reportValidator,
        activities: fakes.reportValidatorActivities,
      }),
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.reviewer,
        activities: fakes.reviewerActivities,
      }),
    ];
    let orchRun = localOrch.run();
    const activityRuns = activityWorkersLocal.map((w) => w.run());

    try {
      const started = await startDevelopmentRunWorkflow(
        localEnv.client,
        { address: localEnv.address, namespace },
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: restartPlanRev,
          sourcePlanLocator: PLAN_LOCATOR,
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: restartRepo,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );

      let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null =
        null;
      for (let i = 0; i < 200; i += 1) {
        try {
          status = await queryDevelopmentRunStatus(
            localEnv.client,
            started.workflowId,
          );
          if (
            status.stage === "TASK_RUNNING" &&
            status.sourceRunTaskWorkflowId &&
            status.sourceRunTaskFirstExecutionRunId
          ) {
            break;
          }
        } catch {
          // not queryable yet
        }
        await new Promise((r) => setTimeout(r, 50));
      }
      assert.ok(status);
      assert.equal(status!.stage, "TASK_RUNNING");
      assert.ok(status!.sourceRunTaskWorkflowId);
      assert.ok(status!.sourceRunTaskFirstExecutionRunId);

      const childBefore = await localEnv.client.workflow
        .getHandle(status!.sourceRunTaskWorkflowId!)
        .describe();
      assert.equal(childBefore.status.name, "RUNNING");

      const campaignRunIdBefore = started.runId;
      const childWorkflowIdBefore = status!.sourceRunTaskWorkflowId!;
      const childRunIdBefore = status!.sourceRunTaskFirstExecutionRunId!;

      await fakes.control.waitUntilPaused();

      localOrch.shutdown();
      await Promise.race([orchRun, new Promise((r) => setTimeout(r, 5000))]);

      localOrch = await Worker.create(
        buildOrchestrationWorkerOptions({
          connection: localEnv.nativeConnection,
          namespace,
          workflowsPath: orchestrationWorkflowsPath(),
        }),
      );
      orchRun = localOrch.run();

      fakes.control.releasePause();

      const result = await getDevelopmentRunResult(
        localEnv.client,
        started.workflowId,
      );
      assert.equal(result.outcome, "ready_for_explicit_commit");
      if (result.outcome === "ready_for_explicit_commit") {
        assert.equal(result.taskKey, "t020");
        assert.equal(result.sourceRunTaskWorkflowId, childWorkflowIdBefore);
        assert.equal(
          result.sourceRunTaskFirstExecutionRunId,
          childRunIdBefore,
        );
      }

      const campaignDesc = await localEnv.client.workflow
        .getHandle(started.workflowId)
        .describe();
      assert.equal(campaignDesc.workflowId, started.workflowId);
      assert.equal(campaignDesc.runId, campaignRunIdBefore);
    } finally {
      localOrch.shutdown();
      for (const w of activityWorkersLocal) {
        w.shutdown();
      }
      await Promise.allSettled([orchRun, ...activityRuns]);
      await localEnv.teardown();
    }
  });

  it("status query compact fields; campaign result typed", async () => {
    const queryRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T030 Query path task (depends: none)\n`,
      "query campaign",
    );

    const started = await startCampaign(queryRev);

    try {
      const status = await queryDevelopmentRunStatus(
        env.client,
        started.workflowId,
      );
      assert.ok(
        [
          "STARTED",
          "PLAN_VERIFIED",
          "TASK_SELECTED",
          "DEFINITION_PROVING",
          "TASK_RUNNING",
        ].includes(status.stage),
      );
      assert.equal(typeof status.planDigest, "string");
      assert.equal(JSON.stringify(status).includes("instruction"), false);
    } catch {
      // May complete before query lands.
    }

    const result = await getDevelopmentRunResult(env.client, started.workflowId);
    assert.equal(result.outcome, "ready_for_explicit_commit");
  });
});

describe("TA016 cancelled child → campaign cancelled", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let activityWorkers: Worker[];
  let runs: Promise<void>[];
  let repoRoot: string;
  let registry: ConfigRepositoryRegistry;

  before(async () => {
    repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-cancel-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T040 Cancel campaign task (depends: none)\n`,
      "cancel plan",
    );
    registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("cancel_during_executor");
    const planActs = createPlanActivities(registry);

    orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );

    activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
    runs = [orchWorker.run(), ...activityWorkers.map((w) => w.run())];
  });

  after(async () => {
    orchWorker.shutdown();
    for (const w of activityWorkers) {
      w.shutdown();
    }
    await Promise.allSettled(runs);
    await env.teardown();
  });

  it("N — CancelledResult child maps to DevelopmentRun cancelled", async () => {
    const planRev = runGit(repoRoot, ["rev-parse", "HEAD"]);
    const started = await startDevelopmentRunWorkflow(
      env.client,
      {
        address: env.address,
        namespace: env.namespace ?? TEST_NAMESPACE,
      },
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
      },
      {
        loadBaseAuthority: () =>
          loadAuthorizedRerunBaseAuthority({
            LEWO_REPOSITORY_KEY: REPO_KEY,
            LEWO_REPOSITORY_ROOT: repoRoot,
            LEWO_COMMIT_TARGET_REF: "refs/heads/main",
          }),
      },
    );

    let childId: string | null = null;
    for (let i = 0; i < 100; i += 1) {
      try {
        const status = await queryDevelopmentRunStatus(
          env.client,
          started.workflowId,
        );
        if (status.sourceRunTaskWorkflowId) {
          childId = status.sourceRunTaskWorkflowId;
          break;
        }
      } catch {
        // ignore
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.ok(childId, "expected child workflow id from status query");
    await requestRunTaskCancellation(env.client, childId);

    const result = await getDevelopmentRunResult(env.client, started.workflowId);
    assert.equal(result.outcome, "cancelled");
    if (result.outcome === "cancelled") {
      assert.equal(result.runTaskResult.outcome, "cancelled");
      assert.equal(result.taskKey, "t040");
    }
  });
});

describe("TA016 supervisor failures + blocked mapping", () => {
  it("O — definition_proof_failed when prove Activity fails closed", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-proof-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T060 Proof fail task (depends: none)\n`,
      "proof fail plan",
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const before = fakes.counters.executorSpawns;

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
          proveTrustedTaskDefinition: async () => {
            throw ApplicationFailure.nonRetryable(
              "injected definition proof failure",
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
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.kind, "supervisor");
        assert.equal(result.supervisorFailureKind, "definition_proof_failed");
        assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
        assert.equal(result.taskKey, "t060");
      }
      assert.equal(fakes.counters.executorSpawns, before);
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs);
      await env.teardown();
    }
  });

  it("T/O — occupied RunTask child ID → child_start_failed; no attach/replace", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-child-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T061 Child conflict task (depends: none)\n`,
      "child conflict plan",
    );
    const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const planActs = createPlanActivities(registry);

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
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
      const occupied = await startRunTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: REPO_KEY,
          taskKey: "t061",
          baseRevision: tip,
          requestCorrelationId: "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
      );
      await env.client.workflow.getHandle(occupied.workflowId).result();

      const started = await startDevelopmentRunWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: planRev,
          sourcePlanLocator: PLAN_LOCATOR,
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.kind, "supervisor");
        assert.equal(result.supervisorFailureKind, "child_start_failed");
        assert.equal(result.taskKey, "t061");
      }
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs);
      await env.teardown();
    }
  });

  it("L — executor external block maps to campaign blocked", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-block-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T062 External block task (depends: none)\n`,
      "blocked plan",
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("executor_external_block");
    const planActs = createPlanActivities(registry);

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
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      assert.equal(result.outcome, "blocked");
      if (result.outcome === "blocked") {
        assert.equal(result.runTaskResult.outcome, "blocked");
        assert.equal(result.runTaskResult.kind, "external");
        assert.equal(result.taskKey, "t062");
      }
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

describe("TA016 correction — parent-close REQUEST_CANCEL containment", () => {
  it("A — terminate parent at TASK_RUNNING cancels child; cleanup runs; child not left RUNNING", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-pc-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T090 Parent close task (depends: none)\n`,
      "parent close plan",
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("cancel_during_executor");
    const planActs = createPlanActivities(registry);
    const cleanupBefore = fakes.counters.cleanupCalls;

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
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );

      let childId: string | null = null;
      for (let i = 0; i < 200; i += 1) {
        try {
          const status = await queryDevelopmentRunStatus(
            env.client,
            started.workflowId,
          );
          if (
            status.stage === "TASK_RUNNING" &&
            status.sourceRunTaskWorkflowId
          ) {
            childId = status.sourceRunTaskWorkflowId;
            break;
          }
        } catch {
          // ignore
        }
        await new Promise((r) => setTimeout(r, 50));
      }
      assert.ok(childId, "expected TASK_RUNNING with child id");

      // Ensure executor Activity is waiting on cancellation before parent terminate.
      await fakes.control.waitUntilPaused();

      const childDescBefore = await env.client.workflow
        .getHandle(childId)
        .describe();
      assert.equal(childDescBefore.status.name, "RUNNING");

      await env.client.workflow.getHandle(started.workflowId).terminate(
        "ta016 parent-close containment probe",
      );

      // Child must leave open state via REQUEST_CANCEL → cancellation path.
      let childStatus = "RUNNING";
      for (let i = 0; i < 200; i += 1) {
        const desc = await env.client.workflow.getHandle(childId).describe();
        childStatus = desc.status.name;
        if (childStatus !== "RUNNING") {
          break;
        }
        await new Promise((r) => setTimeout(r, 50));
      }
      assert.notEqual(
        childStatus,
        "RUNNING",
        "child must not remain RUNNING after parent terminate + REQUEST_CANCEL",
      );

      // Cancellation-safe cleanup must execute (workspace and/or auth cleanup).
      assert.ok(
        fakes.counters.cleanupCalls > cleanupBefore ||
          fakes.counters.cancellationAuthCleanupCalls > 0,
        "expected cancellation cleanup evidence on child path",
      );
      // Fake executor has no lingering process; spawn was interrupted by cancel.
      assert.equal(fakes.counters.executorSpawns, 1);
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

describe("TA016 correction — plan failure non-retryable + attempts==1", () => {
  it("B — definition digest mismatch: prove attempts === 1; campaign definition_proof_failed", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-retry-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T091 Retry probe task (depends: none)\n`,
      "retry probe plan",
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const corruptedTasks = plan.tasks.map((t) =>
      t.taskKey === "t091"
        ? {
            ...t,
            definitionDigest: brandTaskDefinitionDigest(
              `sha256:${"9".repeat(64)}`,
            ),
          }
        : t,
    );
    const corruptedPlan = {
      ...plan,
      tasks: corruptedTasks,
      planDigest: computePlanDigest({
        sourceRepositoryKey: plan.sourceRepositoryKey,
        planSourceRevision: plan.planSourceRevision,
        sourcePlanLocator: plan.sourcePlanLocator,
        tasks: corruptedTasks,
      }),
    };

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    const planActs = createPlanActivities(registry);
    let proveAttempts = 0;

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
          proveTrustedTaskDefinition: async (input: unknown) => {
            proveAttempts += 1;
            return planActs.proveTrustedTaskDefinition(input);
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
      const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
      const input = decodeDevelopmentRunInput({
        plan: corruptedPlan,
        executionBaseRevision: tip,
        runTaskRequestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa91",
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
      });
      const workflowId = buildDevelopmentRunWorkflowId(
        corruptedPlan.sourceRepositoryKey,
        corruptedPlan.planDigest,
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
      const result = await getDevelopmentRunResult(env.client, handle.workflowId);
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.kind, "supervisor");
        assert.equal(result.supervisorFailureKind, "definition_proof_failed");
        assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
      }
      assert.equal(
        proveAttempts,
        1,
        "deterministic plan failure must not retry Activity",
      );
      assert.equal(fakes.counters.executorSpawns, 0);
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

describe("TA016 correction — FailedResult child mapping", () => {
  it("E — RunTask FailedResult → campaign failed/run_task", async () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-fail-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T092 Failed child task (depends: none)\n`,
      "failed child plan",
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("impl_report_rejected");
    const planActs = createPlanActivities(registry);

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
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.kind, "run_task");
        assert.equal(result.taskKey, "t092");
        assert.equal(result.runTaskResult.outcome, "failed");
      }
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

describe("TA016 correction — harness terminal probes (invalid + identity)", () => {
  async function runHarnessCampaign(taskId: string): Promise<{
    outcome: string;
    result: Awaited<ReturnType<typeof getDevelopmentRunResult>>;
  }> {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-har-"));
    runGit(repoRoot, ["init"]);
    runGit(repoRoot, ["config", "user.email", "ta016@example.com"]);
    runGit(repoRoot, ["config", "user.name", "TA016"]);
    runGit(repoRoot, ["checkout", "-b", "main"]);
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] ${taskId} Harness probe (depends: none)\n`,
      `harness ${taskId}`,
    );
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });

    const env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const planActs = createPlanActivities(registry);
    // Stub child needs no activity workers beyond prove.
    const fakes = createTa011FakeActivities("happy");

    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: ta016HarnessWorkflowsPath(),
      }),
    );
    const activityWorkers = [
      await Worker.create({
        connection: env.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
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
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        },
      );
      const result = await getDevelopmentRunResult(env.client, started.workflowId);
      return { outcome: result.outcome, result };
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs);
      await env.teardown();
    }
  }

  it("F — malformed child result → child_result_invalid", async () => {
    const { result } = await runHarnessCampaign("T071");
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.kind, "supervisor");
      assert.equal(result.supervisorFailureKind, "child_result_invalid");
      assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
    }
  });

  it("G — taskKey mismatch → child_identity_mismatch", async () => {
    const { result } = await runHarnessCampaign("T072");
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.kind, "supervisor");
      assert.equal(result.supervisorFailureKind, "child_identity_mismatch");
    }
  });

  it("H — requestCorrelationId mismatch → child_identity_mismatch", async () => {
    const { result } = await runHarnessCampaign("T073");
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.kind, "supervisor");
      assert.equal(result.supervisorFailureKind, "child_identity_mismatch");
    }
  });

  it("I — executionScopeKey mismatch → child_identity_mismatch", async () => {
    const { result } = await runHarnessCampaign("T074");
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.kind, "supervisor");
      assert.equal(result.supervisorFailureKind, "child_identity_mismatch");
    }
  });

  it("E-harness — FailedResult stub also maps failed/run_task", async () => {
    const { result } = await runHarnessCampaign("T070");
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.kind, "run_task");
    }
  });
});
