/**
 * TA016 DevelopmentRunWorkflow Temporal integration coverage.
 */

import assert from "node:assert/strict";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY } from "../../src/plan/verification-authority.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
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
import { installTestRuntimeIdentityEnv, proveTestRuntimeFreshness } from "../helpers/ta026-runtime-freshness.js";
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
import { bindTrustedPlan, bindTrustedPlanWithRegistry } from "../../src/plan/bind.js";
import { computePlanDigest } from "../../src/plan/canonicalize.js";
import type { TrustedTaskExecutionAuthority } from "../../src/plan/execution-authority.js";
import { brandTaskDefinitionDigest } from "../../src/decode/digests.js";
import { decodeDevelopmentRunInput } from "../../src/decode/development-run.js";
import { buildDevelopmentRunWorkflowId } from "../../src/pure/development-run-workflow-id.js";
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
import { createTa011FakeActivities } from "../helpers/ta011-fake-pipeline.js";
import { createTa017FakeCommitActivities } from "../helpers/ta017-fake-commit.js";
import {
  orchestrationWorkflowsPath,
  ta016HarnessWorkflowsPath,
} from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";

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
  fs.writeFileSync(abs, ensureTestPhaseHeading(content));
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
  let commitControl: ReturnType<typeof createTa017FakeCommitActivities>["control"];

  before(async () => {
    const repo = makeCampaignRepo();
    repoRoot = repo.repoRoot;
    planSourceRevision = repo.planSourceRevision;
    tipRevision = repo.tipRevision;
    registry = repo.registry;

    env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");
    counters = fakes.counters;
    capturedExecutorAuthorities = [];

    const planActs = createPlanActivities(registry);
    const originalRunExecutor = fakes.executorActivities.runExecutor;
    // Post-TA017 live path commits autonomously; fake commit Activity required.
    const commitFakes = createTa017FakeCommitActivities({
      initialBaseRevision: tipRevision,
    });
    commitControl = commitFakes.control;

    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    orchWorker = await Worker.create(orchOptions);

    const commitOptions = buildCommitWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      activities: commitFakes.activities,
    });
    assertCommitWorkerIsActivityOnly(commitOptions);

    activityWorkers = [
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
    const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
    commitControl.resetBaseRevision(tip);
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
          loadAuthorizedRerunBaseAuthority(baseAuthorityEnv()),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
      },
    );
  }

  it("K/Q/R/G — post-TA017 live path: autonomous commit, campaign completed, no sentinel", async () => {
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
    // Live executions use TA017 patch → full autonomous loop (3 plan tasks).
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") {
      return;
    }
    assert.equal(result.completed.length, 3);
    assert.equal(result.completed[0]!.taskKey, "t001");
    assert.equal(
      result.completed[0]!.sourceRunTaskWorkflowId,
      buildDevelopmentRunTaskWorkflowId({
        repositoryKey: REPO_KEY,
        planDigest: result.completed[0]!.planDigest,
        taskKey: "t001",
      }),
    );
    assert.ok(result.completed[0]!.sourceRunTaskFirstExecutionRunId.length > 0);
    assert.equal(result.planSourceRevision, planSourceRevision);
    // Second task base must be first committed revision (not acceptedRevision).
    assert.equal(
      result.completed[1]!.committedRevision.length,
      40,
    );
    assert.notEqual(
      result.executionBaseRevision,
      result.completed[0]!.acceptedRevision,
    );
    assert.equal(
      result.executionBaseRevision,
      result.completed[2]!.committedRevision,
    );

    const desc = await env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "COMPLETED");

    assert.equal(counters.executorSpawns, beforeExecutor + 3);
    const auth = capturedExecutorAuthorities.find((a) => a?.taskKey === "t001");
    assert.ok(auth, "campaign authority reached executor Activity");
    assert.equal(auth.planSourceRevision, planSourceRevision);
    assert.equal(auth.definitionDigest, result.completed[0]!.definitionDigest);

    // Walk Continue-As-New chain and count children.
    let runId: string | undefined = started.runId;
    let runTaskChildren = 0;
    let commitChildren = 0;
    const histories: string[] = [];
    while (runId) {
      const history: Awaited<
        ReturnType<typeof env.client.workflowService.getWorkflowExecutionHistory>
      > = await env.client.workflowService.getWorkflowExecutionHistory({
        namespace: config().namespace,
        execution: {
          workflowId: started.workflowId,
          runId,
        },
      });
      histories.push(JSON.stringify(history));
      const events = history.history?.events ?? [];
      for (const e of events) {
        const name =
          e.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
            ?.name;
        if (name === "RunTaskWorkflow") runTaskChildren += 1;
        if (name === "CommitTaskWorkflow") commitChildren += 1;
      }
      const can = events.find(
        (e) => e.workflowExecutionContinuedAsNewEventAttributes != null,
      );
      runId =
        can?.workflowExecutionContinuedAsNewEventAttributes?.newExecutionRunId ??
        undefined;
    }
    const historyJson = histories.join("\n");
    assert.equal(
      historyJson.includes(FROZEN_SENTINEL),
      false,
      "full task definition sentinel must not appear in DevelopmentRun Event History",
    );
    assert.equal(historyJson.includes(MUTATED_SENTINEL), false);

    assert.equal(runTaskChildren, 3);
    assert.equal(commitChildren, 3);

    const firstCompletion = result.completed[0]!;
    const childHistory =
      await env.client.workflowService.getWorkflowExecutionHistory({
        namespace: config().namespace,
        execution: {
          workflowId: firstCompletion.sourceRunTaskWorkflowId,
          runId: firstCompletion.sourceRunTaskFirstExecutionRunId,
        },
      });
    const childHistoryJson = JSON.stringify(childHistory);
    assert.equal(
      childHistoryJson.includes(FROZEN_SENTINEL),
      false,
      "full task definition sentinel must not appear in RunTask child Event History",
    );
    assert.equal(childHistoryJson.includes(MUTATED_SENTINEL), false);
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
    // Use a dedicated plan/task so prior autonomous campaigns in this suite
    // cannot occupy the canonical RunTask workflowId.
    const forgedRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-h-"));
    runGit(forgedRepo, ["init"]);
    runGit(forgedRepo, ["config", "user.email", "ta016@example.com"]);
    runGit(forgedRepo, ["config", "user.name", "TA016"]);
    runGit(forgedRepo, ["checkout", "-b", "main"]);
    const forgedPlanRev = writeCommitPlan(
      forgedRepo,
      [
        "# Tasks",
        "",
        `- [ ] T080 Forged authority probe ${FROZEN_SENTINEL} (depends: none)`,
        "",
      ].join("\n"),
      "forged authority plan",
    );
    const forgedRegistry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: forgedRepo,
    });
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: forgedPlanRev,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      forgedRegistry,
    );
    const forged: TrustedTaskExecutionAuthority = {
      schemaVersion: "task-execution-authority/1",
      planDigest: plan.planDigest,
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: forgedPlanRev,
      sourcePlanLocator: PLAN_LOCATOR,
      taskKey: "t080",
      definitionDigest: plan.tasks[0]!.definitionDigest,
    };

    const before = counters.executorSpawns;
    await assert.rejects(
      () =>
        env.client.workflow.execute("RunTaskWorkflow", {
          workflowId: buildWorkflowId(REPO_KEY, "t080"),
          taskQueue: TASK_QUEUES.orchestration,
          args: [
            {
              repositoryKey: REPO_KEY,
              taskKey: "t080",
              baseRevision: forgedPlanRev,
              requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
              orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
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
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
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
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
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
  installTestRuntimeIdentityEnv();
    const namespace = localEnv.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("pause_during_executor");
    const planActs = createPlanActivities(restartRegistry);
    const commitFakes = createTa017FakeCommitActivities({
      initialBaseRevision: restartPlanRev,
    });

    let localOrch = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: localEnv.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const activityWorkersLocal = [
      await Worker.create(
        buildCommitWorkerOptions({
          connection: localEnv.nativeConnection,
          namespace,
          activities: commitFakes.activities,
        }),
      ),
      await Worker.create({
        connection: localEnv.nativeConnection,
        namespace,
        taskQueue: TASK_QUEUES.workspace,
        activities: {
          ...fakes.workspaceActivities,
          proveTrustedTaskDefinition: planActs.proveTrustedTaskDefinition,
        assertDevelopmentRuntimeIdentity: planActs.assertDevelopmentRuntimeIdentity,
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
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: restartRepo,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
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
      assert.equal(result.outcome, "completed");
      if (result.outcome === "completed") {
        assert.equal(result.completed.length, 1);
        assert.equal(result.completed[0]!.taskKey, "t020");
        assert.equal(
          result.completed[0]!.sourceRunTaskWorkflowId,
          childWorkflowIdBefore,
        );
        assert.equal(
          result.completed[0]!.sourceRunTaskFirstExecutionRunId,
          childRunIdBefore,
        );
      }

      const campaignDesc = await localEnv.client.workflow
        .getHandle(started.workflowId)
        .describe();
      assert.equal(campaignDesc.workflowId, started.workflowId);
      // Single-task campaign: no Continue-As-New — same runId.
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
          "COMMIT_RUNNING",
          "TASK_COMPLETED",
        ].includes(status.stage),
      );
      assert.equal(typeof status.planDigest, "string");
      assert.equal(typeof status.completedCount, "number");
      assert.equal(typeof status.executionBaseRevision, "string");
      assert.equal(JSON.stringify(status).includes("instruction"), false);
    } catch {
      // May complete before query lands.
    }

    const result = await getDevelopmentRunResult(env.client, started.workflowId);
    assert.equal(result.outcome, "completed");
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
  installTestRuntimeIdentityEnv();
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
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
      {
        loadBaseAuthority: () =>
          loadAuthorizedRerunBaseAuthority({
            LEWO_REPOSITORY_KEY: REPO_KEY,
            LEWO_REPOSITORY_ROOT: repoRoot,
            LEWO_COMMIT_TARGET_REF: "refs/heads/main",
          }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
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
    if (result.outcome === "cancelled" && !("kind" in result)) {
      assert.equal(result.runTaskResult.outcome, "cancelled");
      assert.equal(result.taskKey, "t040");
    } else {
      assert.fail(`expected RunTask cancelled result, got ${JSON.stringify(result)}`);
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
  installTestRuntimeIdentityEnv();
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
          assertDevelopmentRuntimeIdentity: async () => undefined,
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
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: "1.0.0",
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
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

  it("T/O — occupied campaign-scoped RunTask child ID → child_start_failed; legacy standalone ID does not block", async () => {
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
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        // Same authority the campaign client binds; it is part of planDigest.
        verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
      },
      { resolveRepositoryRoot: (key) => registry.resolve(key) },
    );
    const campaignChildId = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: REPO_KEY,
      planDigest: plan.planDigest,
      taskKey: "t061",
    });

    const env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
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
      // Occupying the legacy standalone ID must NOT block a TA020 campaign.
      const legacyOccupied = await startRunTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          repositoryKey: REPO_KEY,
          taskKey: "t061",
          baseRevision: tip,
          requestCorrelationId: "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: "1.0.0",
        },
      );
      await env.client.workflow.getHandle(legacyOccupied.workflowId).result();
      assert.equal(legacyOccupied.workflowId, buildWorkflowId(REPO_KEY, "t061"));

      // Pre-occupy the exact campaign-scoped child ID (garbage/fail-closed start).
      await assert.rejects(() =>
        env.client.workflow.execute("RunTaskWorkflow", {
          workflowId: campaignChildId,
          taskQueue: TASK_QUEUES.orchestration,
          args: [
            {
              repositoryKey: REPO_KEY,
              taskKey: "t061",
              baseRevision: tip,
              requestCorrelationId: "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee",
              orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
              policyVersion: "1.0.0",
            },
          ],
          workflowIdConflictPolicy: "FAIL",
          workflowIdReusePolicy: "REJECT_DUPLICATE",
        }),
      );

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
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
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

  it("L — executor external block maps to TA019 resumable pause (run_task_blocked)", async () => {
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
  installTestRuntimeIdentityEnv();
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
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      let status = await queryDevelopmentRunStatus(
        env.client,
        started.workflowId,
      );
      for (let i = 0; i < 200 && status.campaignStatus !== "paused"; i += 1) {
        await new Promise((r) => setTimeout(r, 50));
        status = await queryDevelopmentRunStatus(
          env.client,
          started.workflowId,
        );
      }
      assert.equal(status.campaignStatus, "paused");
      assert.equal(status.pauseReason, "run_task_blocked");
      assert.equal(status.resumeAllowed, true);
      assert.equal(status.activeTaskKey, "t062");
      const desc = await env.client.workflow
        .getHandle(started.workflowId)
        .describe();
      assert.equal(desc.status.name, "RUNNING");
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
  installTestRuntimeIdentityEnv();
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
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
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
  installTestRuntimeIdentityEnv();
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
          assertDevelopmentRuntimeIdentity: async () => undefined,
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
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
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
  it("E — RunTask FailedResult → TA019 resumable pause (run_task_failed_retryable)", async () => {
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
  installTestRuntimeIdentityEnv();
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
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      let status = await queryDevelopmentRunStatus(
        env.client,
        started.workflowId,
      );
      for (let i = 0; i < 200 && status.campaignStatus !== "paused"; i += 1) {
        await new Promise((r) => setTimeout(r, 50));
        status = await queryDevelopmentRunStatus(
          env.client,
          started.workflowId,
        );
      }
      assert.equal(status.campaignStatus, "paused");
      assert.equal(status.pauseReason, "run_task_failed_retryable");
      assert.equal(status.resumeAllowed, true);
      assert.equal(status.activeTaskKey, "t092");
      const desc = await env.client.workflow
        .getHandle(started.workflowId)
        .describe();
      assert.equal(desc.status.name, "RUNNING");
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
  async function withHarnessCampaign<T>(
    taskId: string,
    observe: (input: {
      client: TestWorkflowEnvironment["client"];
      workflowId: string;
    }) => Promise<T>,
  ): Promise<T> {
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
  installTestRuntimeIdentityEnv();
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
        assertDevelopmentRuntimeIdentity: planActs.assertDevelopmentRuntimeIdentity,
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
        },
        {
          loadBaseAuthority: () =>
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
        proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
      return await observe({
        client: env.client,
        workflowId: started.workflowId,
      });
    } finally {
      orchWorker.shutdown();
      for (const w of activityWorkers) {
        w.shutdown();
      }
      await Promise.allSettled(runs);
      await env.teardown();
    }
  }

  async function runHarnessCampaign(taskId: string): Promise<{
    outcome: string;
    result: Awaited<ReturnType<typeof getDevelopmentRunResult>>;
  }> {
    return withHarnessCampaign(taskId, async ({ client, workflowId }) => {
      const result = await getDevelopmentRunResult(client, workflowId);
      return { outcome: result.outcome, result };
    });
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

  it("E-harness — FailedResult stub maps to TA019 resumable pause (run_task_failed_retryable)", async () => {
    const observed = await withHarnessCampaign(
      "T070",
      async ({ client, workflowId }) => {
        let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null =
          null;
        for (let i = 0; i < 200; i += 1) {
          try {
            const next = await queryDevelopmentRunStatus(client, workflowId);
            if (next.campaignStatus === "paused") {
              status = next;
              break;
            }
          } catch {
            // not queryable yet
          }
          await new Promise((r) => setTimeout(r, 50));
        }
        const desc = await client.workflow.getHandle(workflowId).describe();
        return { status, workflowStatus: desc.status.name };
      },
    );

    assert.ok(observed.status, "expected paused campaign status");
    assert.equal(observed.status!.pauseReason, "run_task_failed_retryable");
    assert.equal(observed.status!.resumeAllowed, true);
    assert.equal(observed.status!.activeTaskKey, "t070");
    assert.equal(observed.workflowStatus, "RUNNING");
  });
});
