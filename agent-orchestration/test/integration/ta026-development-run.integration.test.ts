/**
 * TA026 Temporal integration: frozen runtime identity across Continue-As-New.
 *
 * Proves DevelopmentRunWorkflow preserves frozen identity A through CAN and
 * re-asserts before each Run's task work; incompatible live identity B on the
 * continuation Run fails assertDevelopmentRuntimeIdentity before any second
 * RunTask child starts.
 */

import assert from "node:assert/strict";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { defaultPayloadConverter, fromPayloadsAtIndex } from "@temporalio/common";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import {
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import { getDevelopmentRunResult } from "../../src/client/development-run-query.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import {
  brandDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../../src/contracts/development-runtime-identity.js";
import { createPlanActivities } from "../../src/plan/activities.js";
import { checkpointRequiredRuntimeIdentity } from "../../src/pure/development-run-checkpoint.js";
import { DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3 } from "../../src/contracts/development-run.js";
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
import { createTa017FakeCommitActivities } from "../helpers/ta017-fake-commit.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  installTestRuntimeIdentityEnv,
  captureTestRuntimeIdentityEnv,
  restoreTestRuntimeIdentityEnv,
  proveTestRuntimeFreshness,
  TEST_DEVELOPMENT_RUNTIME_IDENTITY,
} from "../helpers/ta026-runtime-freshness.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { ensureTestPhaseHeading } from "../helpers/speckit-phase-fixture.js";

const REPO_KEY = "ta026-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const ZERO_REVISION = "0".repeat(40);
const IDENTITY_A = TEST_DEVELOPMENT_RUNTIME_IDENTITY;
const IDENTITY_B = brandDevelopmentRuntimeIdentityDigest(
  `development-runtime-identity/1:sha256:${"b".repeat(64)}`,
);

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
  runGit(repoRoot, ["config", "user.email", "ta026@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA026"]);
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

async function fetchRunEvents(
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

type Ta026HistoryEvent = Awaited<ReturnType<typeof fetchRunEvents>>[number];

interface ChainWalkResult {
  readonly runIds: readonly string[];
  readonly eventsByRun: ReadonlyMap<string, readonly Ta026HistoryEvent[]>;
  readonly runTaskChildren: number;
  readonly commitChildren: number;
}

async function walkDevelopmentRunChain(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
): Promise<ChainWalkResult> {
  let runId: string | undefined = firstRunId;
  const runIds: string[] = [];
  const eventsByRun = new Map<string, readonly Ta026HistoryEvent[]>();
  let runTaskChildren = 0;
  let commitChildren = 0;

  while (runId !== undefined) {
    const events = await fetchRunEvents(env, workflowId, runId);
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

function decodeRunStartedInput(
  events: readonly Ta026HistoryEvent[],
): unknown {
  const started = events.find(
    (event) => event.workflowExecutionStartedEventAttributes != null,
  );
  const payloads =
    started?.workflowExecutionStartedEventAttributes?.input?.payloads;
  if (!Array.isArray(payloads) || payloads.length === 0) {
    return undefined;
  }
  return fromPayloadsAtIndex<unknown>(defaultPayloadConverter, 0, payloads);
}

function findChildStart(
  events: readonly Ta026HistoryEvent[],
  workflowType: "RunTaskWorkflow" | "CommitTaskWorkflow",
): Ta026HistoryEvent | undefined {
  return events.find(
    (event) =>
      event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
        ?.name === workflowType,
  );
}

function assertScheduledIndex(
  events: readonly Ta026HistoryEvent[],
  activityName: string,
): number {
  return events.findIndex(
    (event) =>
      event.activityTaskScheduledEventAttributes?.activityType?.name ===
      activityName,
  );
}

interface AssertCallRecord {
  readonly expectedRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly ok: boolean;
}

interface Ta026Harness {
  readonly env: TestWorkflowEnvironment;
  readonly commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  readonly assertCalls: AssertCallRecord[];
  startCampaign: (
    repoRoot: string,
    planRev: string,
  ) => Promise<StartDevelopmentRunResponse>;
  shutdown: () => Promise<void>;
}

async function createTa026Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario?: PipelineScenario;
  /** Flip live Worker identity to B immediately before the second assert call. */
  flipLiveIdentityBeforeSecondAssert?: boolean;
}): Promise<Ta026Harness> {
  const previousRuntimeIdentity = captureTestRuntimeIdentityEnv(process.env);
  const env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv(process.env, IDENTITY_A);

  const namespace = env.namespace ?? TEST_NAMESPACE;
  const fakes = createTa011FakeActivities(input.pipelineScenario ?? "happy");
  const planActs = createPlanActivities(input.registry);
  const commitFakes = createTa017FakeCommitActivities({
    initialBaseRevision: ZERO_REVISION,
  });

  const assertCalls: AssertCallRecord[] = [];

  async function wrappedAssertDevelopmentRuntimeIdentity(
    raw: unknown,
  ): Promise<void> {
    const expected = (raw as { expectedRuntimeIdentity: DevelopmentRuntimeIdentityDigest })
      .expectedRuntimeIdentity;

    if (
      input.flipLiveIdentityBeforeSecondAssert === true &&
      assertCalls.length === 1
    ) {
      installTestRuntimeIdentityEnv(process.env, IDENTITY_B);
    }

    try {
      await planActs.assertDevelopmentRuntimeIdentity(raw);
      assertCalls.push({ expectedRuntimeIdentity: expected, ok: true });
    } catch (error) {
      assertCalls.push({ expectedRuntimeIdentity: expected, ok: false });
      throw error;
    }
  }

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
        assertDevelopmentRuntimeIdentity: wrappedAssertDevelopmentRuntimeIdentity,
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
    assertCalls,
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
            loadAuthorizedRerunBaseAuthority({
              LEWO_REPOSITORY_KEY: REPO_KEY,
              LEWO_REPOSITORY_ROOT: repoRoot,
              LEWO_COMMIT_TARGET_REF: "refs/heads/main",
            }),
          proveRuntimeFreshness: proveTestRuntimeFreshness,
        },
      );
    },
    shutdown: async () => {
      try {
        orchWorker.shutdown();
        for (const w of activityWorkers) {
          w.shutdown();
        }
        await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
        await env.teardown();
      } finally {
        restoreTestRuntimeIdentityEnv(previousRuntimeIdentity, process.env);
      }
    },
  };
}

function twoTaskPlanContent(): string {
  return [
    "# Tasks",
    "",
    "- [ ] T026 First independent (depends: none)",
    "- [ ] T027 Second independent (depends: none)",
    "",
  ].join("\n");
}

describe("TA026 DevelopmentRunWorkflow integration — runtime identity across Continue-As-New", () => {
  it("happy path — frozen identity A preserved across Continue-As-New; assert before each RunTask", async () => {
    const repoRoot = initGitRepo("lewo-ta026-happy-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa026Harness({ registry });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        twoTaskPlanContent(),
        "TA026 happy two-task plan",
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
      assert.equal(result.completed.length, 2);
      assert.deepEqual(
        result.completed.map((c) => c.taskKey),
        ["t026", "t027"],
      );

      assert.equal(harness.assertCalls.length, 2);
      assert.equal(harness.assertCalls[0]!.expectedRuntimeIdentity, IDENTITY_A);
      assert.equal(harness.assertCalls[0]!.ok, true);
      assert.equal(harness.assertCalls[1]!.expectedRuntimeIdentity, IDENTITY_A);
      assert.equal(harness.assertCalls[1]!.ok, true);

      const chain = await walkDevelopmentRunChain(
        harness.env,
        started.workflowId,
        started.runId,
      );
      assert.equal(chain.runIds.length, 2);
      assert.equal(chain.runTaskChildren, 2);
      assert.equal(chain.commitChildren, 2);

      const firstRunEvents = chain.eventsByRun.get(started.runId) ?? [];
      const firstAssertIdx = assertScheduledIndex(
        firstRunEvents,
        "assertDevelopmentRuntimeIdentity",
      );
      const firstRunTaskStart = findChildStart(firstRunEvents, "RunTaskWorkflow");
      assert.notEqual(firstAssertIdx, -1);
      assert.ok(firstRunTaskStart);
      assert.ok(
        firstAssertIdx <
          firstRunEvents.indexOf(firstRunTaskStart!),
        "first Run must assert identity before starting RunTask",
      );

      const secondRunId = chain.runIds[1]!;
      const secondRunEvents = chain.eventsByRun.get(secondRunId) ?? [];
      const continuationInput = decodeRunStartedInput(secondRunEvents);
      assert.ok(
        continuationInput !== null && typeof continuationInput === "object",
      );
      assert.equal(
        (continuationInput as { schemaVersion?: string }).schemaVersion,
        DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
      );
      assert.equal(
        checkpointRequiredRuntimeIdentity(
          continuationInput as Parameters<typeof checkpointRequiredRuntimeIdentity>[0],
        ),
        IDENTITY_A,
      );

      const secondAssertIdx = assertScheduledIndex(
        secondRunEvents,
        "assertDevelopmentRuntimeIdentity",
      );
      const secondRunTaskStart = findChildStart(secondRunEvents, "RunTaskWorkflow");
      assert.notEqual(secondAssertIdx, -1);
      assert.ok(secondRunTaskStart);
      assert.ok(
        secondAssertIdx <
          secondRunEvents.indexOf(secondRunTaskStart!),
        "continued Run must assert frozen A before second RunTask",
      );
    } finally {
      await harness.shutdown();
    }
  });

  it("incompatible live identity B on continuation — assert fails; zero second RunTask children; no task-2 commit", async () => {
    const repoRoot = initGitRepo("lewo-ta026-mismatch-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa026Harness({
      registry,
      flipLiveIdentityBeforeSecondAssert: true,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        twoTaskPlanContent(),
        "TA026 mismatch two-task plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);
      const result = await getDevelopmentRunResult(
        harness.env.client,
        started.workflowId,
      );

      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "supervisor") {
        assert.equal(result.supervisorFailureKind, "campaign_invariant_failed");
      } else {
        assert.fail(`expected supervisor campaign_invariant_failed, got ${JSON.stringify(result)}`);
      }

      assert.equal(harness.assertCalls.length, 2);
      assert.equal(harness.assertCalls[0]!.expectedRuntimeIdentity, IDENTITY_A);
      assert.equal(harness.assertCalls[0]!.ok, true);
      assert.equal(harness.assertCalls[1]!.expectedRuntimeIdentity, IDENTITY_A);
      assert.equal(harness.assertCalls[1]!.ok, false);

      assert.equal(harness.commitFakes.counters.commits, 1);

      const chain = await walkDevelopmentRunChain(
        harness.env,
        started.workflowId,
        started.runId,
      );
      assert.equal(chain.runIds.length, 2);
      assert.equal(chain.runTaskChildren, 1);
      assert.equal(chain.commitChildren, 1);

      const secondRunId = chain.runIds[1]!;
      const secondRunEvents = chain.eventsByRun.get(secondRunId) ?? [];
      const secondRunTaskStarts = secondRunEvents.filter(
        (event) =>
          event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
            ?.name === "RunTaskWorkflow",
      );
      assert.equal(
        secondRunTaskStarts.length,
        0,
        "continuation Run must not start RunTask after identity assert failure",
      );
      assert.equal(
        findChildStart(secondRunEvents, "CommitTaskWorkflow"),
        undefined,
      );
    } finally {
      await harness.shutdown();
    }
  });
});
