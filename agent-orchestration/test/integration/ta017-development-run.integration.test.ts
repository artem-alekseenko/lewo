/**
 * TA017 Temporal integration coverage: Autonomous Commit + TrustedTaskCompletion
 * + Continue-As-New.
 *
 * Proves the full production loop — DevelopmentRunWorkflow supervising
 * RunTaskWorkflow and CommitTaskWorkflow children — end to end against a real
 * local Temporal server (TestWorkflowEnvironment), never mocking Workflow code.
 * Only leaf Activities are faked (executor pipeline via TA011 fakes, commit via
 * TA017 fakes); orchestration/RunTask/CommitTask Workflow code always runs for
 * real.
 */

import assert from "node:assert/strict";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY } from "../../src/plan/verification-authority.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { defaultPayloadConverter, fromPayloadsAtIndex } from "@temporalio/common";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import {
  DEVELOPMENT_RUN_WORKFLOW_NAME,
  startDevelopmentRunWorkflow,
} from "../../src/client/start-development-run.js";
import { installTestRuntimeIdentityEnv, proveTestRuntimeFreshness } from "../helpers/ta026-runtime-freshness.js";
import type { StartDevelopmentRunResponse } from "../../src/client/start-development-run.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "../../src/client/development-run-query.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import { startRunTaskWorkflow } from "../../src/client/start.js";
import { createPlanActivities } from "../../src/plan/activities.js";
import { bindTrustedPlan } from "../../src/plan/bind.js";
import type { DevelopmentRunResult } from "../../src/contracts/development-run.js";
import { decodeCommitAcceptedRevisionInput } from "../../src/decode/commit.js";
import { buildCommitWorkflowId } from "../../src/pure/commit-workflow-id.js";
import { buildDevelopmentRunWorkflowId } from "../../src/pure/development-run-workflow-id.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { buildDevelopmentRunTaskWorkflowId } from "../../src/pure/development-run-task-workflow-id.js";
import { UUID_V4_PATTERN } from "../../src/pure/keys.js";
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

const REPO_KEY = "ta017-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const FROZEN_SENTINEL = "TA017_FROZEN_DEF_SENTINEL_5e2b7a";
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
  runGit(repoRoot, ["config", "user.email", "ta017@example.com"]);
  runGit(repoRoot, ["config", "user.name", "TA017"]);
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

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// ————————————————————————————————————————————————————————————————
// Event-history helpers — walk the Continue-As-New chain and decode
// child-start payloads without trusting any in-Workflow claim.
// ————————————————————————————————————————————————————————————————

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

type Ta017HistoryEvent = Awaited<ReturnType<typeof fetchRunEvents>>[number];

interface ChainWalkResult {
  readonly runIds: readonly string[];
  readonly eventsByRun: ReadonlyMap<string, readonly Ta017HistoryEvent[]>;
  readonly runTaskChildren: number;
  readonly commitChildren: number;
  readonly historyJson: string;
}

/**
 * Walk a DevelopmentRunWorkflow's full Continue-As-New chain starting at
 * `firstRunId`, aggregating RunTaskWorkflow / CommitTaskWorkflow child-start
 * counts and retaining raw events per Run ID for structural assertions.
 */
async function walkDevelopmentRunChain(
  env: TestWorkflowEnvironment,
  workflowId: string,
  firstRunId: string,
): Promise<ChainWalkResult> {
  let runId: string | undefined = firstRunId;
  const runIds: string[] = [];
  const eventsByRun = new Map<string, readonly Ta017HistoryEvent[]>();
  const jsonParts: string[] = [];
  let runTaskChildren = 0;
  let commitChildren = 0;

  while (runId !== undefined) {
    const events = await fetchRunEvents(env, workflowId, runId);
    runIds.push(runId);
    eventsByRun.set(runId, events);
    jsonParts.push(JSON.stringify(events));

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

  return {
    runIds,
    eventsByRun,
    runTaskChildren,
    commitChildren,
    historyJson: jsonParts.join("\n"),
  };
}

/** Decode the raw Temporal input payload of a child-start history event. */
function decodeChildStartInput(event: Ta017HistoryEvent): unknown {
  const payloads =
    event.startChildWorkflowExecutionInitiatedEventAttributes?.input?.payloads;
  if (!Array.isArray(payloads) || payloads.length === 0) {
    return undefined;
  }
  return fromPayloadsAtIndex<unknown>(defaultPayloadConverter, 0, payloads);
}

function findChildStart(
  events: readonly Ta017HistoryEvent[],
  workflowType: "RunTaskWorkflow" | "CommitTaskWorkflow",
): Ta017HistoryEvent | undefined {
  return events.find(
    (event) =>
      event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowType
        ?.name === workflowType,
  );
}

// ————————————————————————————————————————————————————————————————
// Harness — real DevelopmentRunWorkflow + RunTaskWorkflow + CommitTaskWorkflow
// against a local Temporal server, with controllable TA011/TA017 fakes.
// ————————————————————————————————————————————————————————————————

interface Ta017Harness {
  readonly env: TestWorkflowEnvironment;
  readonly namespace: string;
  readonly fakes: ReturnType<typeof createTa011FakeActivities>;
  readonly commitFakes: ReturnType<typeof createTa017FakeCommitActivities>;
  config: () => { address: string; namespace: string };
  startCampaign: (
    repoRoot: string,
    planRev: string,
  ) => Promise<StartDevelopmentRunResponse>;
  restartOrchestrationWorker: () => Promise<void>;
  shutdown: () => Promise<void>;
}

async function createTa017Harness(input: {
  registry: ConfigRepositoryRegistry;
  pipelineScenario: PipelineScenario;
  commitScenario?: Ta017CommitScenario;
  /** Pause commit Activity once (orthogonal to commitScenario). */
  commitPauseOnce?: boolean;
  initialBaseRevision: string;
}): Promise<Ta017Harness> {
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
    ...(input.commitPauseOnce === true ? { pauseOnce: true } : {}),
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
          loadAuthorizedRerunBaseAuthority({
            LEWO_REPOSITORY_KEY: REPO_KEY,
            LEWO_REPOSITORY_ROOT: repoRoot,
            LEWO_COMMIT_TARGET_REF: "refs/heads/main",
          }),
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
    restartOrchestrationWorker,
    shutdown,
  };
}

// ————————————————————————————————————————————————————————————————
// B, C/R/S/Y/Z/AA/AB, D, AD, AH — shared happy-path harness
// ————————————————————————————————————————————————————————————————

describe("TA017 DevelopmentRunWorkflow integration — autonomous commit path", () => {
  let harness: Ta017Harness;
  let repoRoot: string;

  before(async () => {
    repoRoot = initGitRepo("lewo-ta017-main-");
    const registry = makeRegistry(repoRoot);
    harness = await createTa017Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
  });

  after(async () => {
    await harness.shutdown();
  });

  it("B — single-task happy: RunTask -> Ready -> Commit -> TrustedTaskCompletion; exactly 1 RunTask + 1 Commit child; completions.length===1", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] T001 Single task ${FROZEN_SENTINEL} (depends: none)\n`,
      "B single task plan",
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
    assert.equal(result.completed.length, 1);
    assert.equal(result.completed[0]!.taskKey, "t001");
    assert.equal(
      result.completed[0]!.sourceRunTaskWorkflowId,
      buildDevelopmentRunTaskWorkflowId({
        repositoryKey: REPO_KEY,
        planDigest: result.completed[0]!.planDigest,
        taskKey: "t001",
      }),
    );
    assert.equal(
      result.completed[0]!.commitWorkflowId,
      buildCommitWorkflowId(result.completed[0]!.sourceRunTaskFirstExecutionRunId),
    );

    const chain = await walkDevelopmentRunChain(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(chain.runTaskChildren, 1);
    assert.equal(chain.commitChildren, 1);
    assert.equal(chain.runIds.length, 1, "single-task campaign never Continue-As-New's");

    const commitHistory = await harness.env.client.workflow
      .getHandle(result.completed[0]!.commitWorkflowId)
      .fetchHistory();
    const commitScheduled = commitHistory.events?.find((event) =>
      event.activityTaskScheduledEventAttributes?.activityType?.name === "commitAcceptedRevision",
    )?.activityTaskScheduledEventAttributes;
    assert.ok(commitScheduled);
    const commitInput = decodeCommitAcceptedRevisionInput(
      fromPayloadsAtIndex(defaultPayloadConverter, 0, commitScheduled.input?.payloads),
    );
    assert.equal(commitInput.commitMessageFormat, "conventional/1");
    assert.equal(commitInput.taskDefinitionAuthority?.sourcePlanLocator, PLAN_LOCATOR);
    assert.equal(commitInput.taskDefinitionAuthority?.planSourceRevision, planRev);
    assert.equal(commitInput.taskDefinitionAuthority?.taskKey, "t001");

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "COMPLETED");
  });

  it("C/R/S/Y/Z/AA/AB — two independent tasks Continue-As-New: causal base revision, frozen plan revision, uuid v4 correlation, no sentinel leak, exact 2+2 children, typed completed result", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        `- [ ] T010 First independent ${FROZEN_SENTINEL} (depends: none)`,
        "- [ ] T011 Second independent (depends: none)",
        "",
      ].join("\n"),
      "C two independent tasks plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );

    // AB — typed completed result; exactly the plan's tasks, no extras.
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") {
      return;
    }
    assert.equal(result.completed.length, 2);
    assert.equal(result.completed[0]!.taskKey, "t010");
    assert.equal(result.completed[1]!.taskKey, "t011");

    // S — planSourceRevision frozen across every commit in the chain.
    assert.equal(result.planSourceRevision, planRev);

    // R — next task's base is the prior committedRevision, never acceptedRevision.
    assert.notEqual(
      result.completed[0]!.acceptedRevision,
      result.completed[0]!.committedRevision,
    );
    assert.equal(
      result.executionBaseRevision,
      result.completed[1]!.committedRevision,
    );

    const chain = await walkDevelopmentRunChain(
      harness.env,
      started.workflowId,
      started.runId,
    );

    // C/AB — exactly 2 RunTask + 2 Commit children across the whole chain.
    assert.equal(chain.runTaskChildren, 2);
    assert.equal(chain.commitChildren, 2);
    assert.equal(
      chain.runIds.length,
      2,
      "exactly one Continue-As-New boundary for a two-task campaign",
    );

    // Z — no FROZEN sentinel / full task body anywhere in DevelopmentRun history.
    assert.equal(
      chain.historyJson.includes(FROZEN_SENTINEL),
      false,
      "full task definition sentinel must not appear in DevelopmentRun Event History",
    );

    // Y — Continue-As-New only after BOTH the RunTask and CommitTask children
    // are terminal in the first Run's own history — never before.
    const firstRunEvents = chain.eventsByRun.get(started.runId) ?? [];
    const canIndex = firstRunEvents.findIndex(
      (event) => event.workflowExecutionContinuedAsNewEventAttributes != null,
    );
    assert.notEqual(canIndex, -1, "expected ContinuedAsNew event in first Run");
    const runTaskCompletedIndex = firstRunEvents.findIndex(
      (event) =>
        event.childWorkflowExecutionCompletedEventAttributes?.workflowType
          ?.name === "RunTaskWorkflow",
    );
    const commitCompletedIndex = firstRunEvents.findIndex(
      (event) =>
        event.childWorkflowExecutionCompletedEventAttributes?.workflowType
          ?.name === "CommitTaskWorkflow",
    );
    assert.notEqual(runTaskCompletedIndex, -1, "expected RunTask completion event");
    assert.notEqual(commitCompletedIndex, -1, "expected CommitTask completion event");
    assert.ok(runTaskCompletedIndex < canIndex);
    assert.ok(commitCompletedIndex < canIndex);

    // C/AA — second RunTask's input, decoded straight from the continued Run's
    // own child-start history event (never trusting an in-Workflow claim),
    // proves baseRevision causally chains from the first committedRevision and
    // the continued task's requestCorrelationId is a fresh canonical UUID v4.
    const secondRunId = chain.runIds[1]!;
    const secondRunEvents = chain.eventsByRun.get(secondRunId) ?? [];
    const secondRunTaskStart = findChildStart(secondRunEvents, "RunTaskWorkflow");
    assert.ok(secondRunTaskStart, "expected second Run's RunTaskWorkflow start event");
    const secondInput = decodeChildStartInput(secondRunTaskStart!);
    assert.ok(
      secondInput !== null && typeof secondInput === "object",
      "expected decodable second RunTask input",
    );
    const secondInputRecord = secondInput as Record<string, unknown>;
    assert.equal(
      secondInputRecord.baseRevision,
      result.completed[0]!.committedRevision,
      "second task's RunTask baseRevision must equal first task's committedRevision",
    );
    assert.equal(typeof secondInputRecord.requestCorrelationId, "string");
    assert.ok(
      UUID_V4_PATTERN.test(secondInputRecord.requestCorrelationId as string),
      "continued task correlation id must be canonical UUID v4",
    );
  });

  it("D — dependency: t002 (depends t001) starts only after t001 commits", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T020 Dependency root (depends: none)",
        "- [ ] T021 Dependency child (depends: T020)",
        "",
      ].join("\n"),
      "D dependency plan",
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
    assert.equal(result.completed[0]!.taskKey, "t020");
    assert.equal(result.completed[1]!.taskKey, "t021");

    const chain = await walkDevelopmentRunChain(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(chain.runIds.length, 2);

    const childWorkflowId = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: REPO_KEY,
      planDigest: result.completed[1]!.planDigest,
      taskKey: "t021",
    });
    const firstRunEvents = chain.eventsByRun.get(started.runId) ?? [];
    const t021InFirstRun = firstRunEvents.some(
      (event) =>
        event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowId ===
        childWorkflowId,
    );
    assert.equal(
      t021InFirstRun,
      false,
      "dependent task must not start before its dependency commits",
    );

    const secondRunId = chain.runIds[1]!;
    const secondRunEvents = chain.eventsByRun.get(secondRunId) ?? [];
    const t021InSecondRun = secondRunEvents.some(
      (event) =>
        event.startChildWorkflowExecutionInitiatedEventAttributes?.workflowId ===
        childWorkflowId,
    );
    assert.equal(t021InSecondRun, true);
  });

  it("AD — campaign-scoped RunTask child ID conflict fail closed; legacy standalone occupation does not block", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      "# Tasks\n\n- [ ] T900 AD conflict task (depends: none)\n",
      "AD conflict plan",
    );
    const tip = runGit(repoRoot, ["rev-parse", "HEAD"]);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: planRev,
        sourcePlanLocator: PLAN_LOCATOR,
        // Same authority the campaign client binds; it is part of planDigest.
        verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
      },
      {
        resolveRepositoryRoot: () => repoRoot,
      },
    );
    const campaignChildId = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: REPO_KEY,
      planDigest: plan.planDigest,
      taskKey: "t900",
    });

    // Legacy standalone occupation must not block TA020 campaign child start.
    const legacyOccupied = await startRunTaskWorkflow(
      harness.env.client,
      harness.config(),
      {
        repositoryKey: REPO_KEY,
        taskKey: "t900",
        baseRevision: tip,
        requestCorrelationId: "11111111-1111-4111-8111-111111111111",
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
    );
    await harness.env.client.workflow.getHandle(legacyOccupied.workflowId).result();
    assert.equal(legacyOccupied.workflowId, buildWorkflowId(REPO_KEY, "t900"));

    // Pre-occupy the exact campaign-scoped child ID.
    await assert.rejects(() =>
      harness.env.client.workflow.execute("RunTaskWorkflow", {
        workflowId: campaignChildId,
        taskQueue: TASK_QUEUES.orchestration,
        args: [
          {
            repositoryKey: REPO_KEY,
            taskKey: "t900",
            baseRevision: tip,
            requestCorrelationId: "22222222-2222-4222-8222-222222222222",
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: "1.0.0",
          },
        ],
        workflowIdConflictPolicy: "FAIL",
        workflowIdReusePolicy: "REJECT_DUPLICATE",
      }),
    );

    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed" && result.kind === "supervisor") {
      assert.equal(result.supervisorFailureKind, "child_start_failed");
      assert.equal(result.taskKey, "t900");
    }
  });

  it("AH — development:result follows the Continue-As-New chain via the original workflowId (three independent tasks, two boundaries)", async () => {
    const planRev = writeCommitPlan(
      repoRoot,
      [
        "# Tasks",
        "",
        "- [ ] T030 AH first (depends: none)",
        "- [ ] T031 AH second (depends: none)",
        "- [ ] T032 AH third (depends: none)",
        "",
      ].join("\n"),
      "AH three independent tasks plan",
    );
    const started = await harness.startCampaign(repoRoot, planRev);

    // Only the original workflowId is ever used here — never a runId — proving
    // getDevelopmentRunResult follows the full Continue-As-New chain to the
    // final closed execution.
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    assert.equal(result.outcome, "completed");
    if (result.outcome !== "completed") {
      return;
    }
    assert.equal(result.completed.length, 3);
    assert.deepEqual(
      result.completed.map((c) => c.taskKey),
      ["t030", "t031", "t032"],
    );

    const chain = await walkDevelopmentRunChain(
      harness.env,
      started.workflowId,
      started.runId,
    );
    assert.equal(chain.runIds.length, 3, "two Continue-As-New boundaries expected");
    assert.equal(chain.runTaskChildren, 3);
    assert.equal(chain.commitChildren, 3);

    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    assert.equal(desc.status.name, "COMPLETED");
    assert.notEqual(desc.runId, started.runId);
  });
});

// ————————————————————————————————————————————————————————————————
// G, H, I–O — commit outcome / identity-mismatch scenarios.
// Each scenario requires its own Worker binding (fake scenario is fixed at
// Worker-creation time), so each spins an isolated harness + repo.
// ————————————————————————————————————————————————————————————————

interface SingleTaskScenarioResult {
  readonly result: DevelopmentRunResult;
  readonly commitCounters: { commits: number; failures: number };
  readonly startedRunId: string;
  readonly finalRunId: string;
}

async function runSingleTaskCommitScenario(input: {
  commitScenario: Ta017CommitScenario;
  taskId: string;
  prefix: string;
}): Promise<SingleTaskScenarioResult> {
  const repoRoot = initGitRepo(input.prefix);
  const registry = makeRegistry(repoRoot);
  const harness = await createTa017Harness({
    registry,
    pipelineScenario: "happy",
    commitScenario: input.commitScenario,
    initialBaseRevision: ZERO_REVISION,
  });
  try {
    const planRev = writeCommitPlan(
      repoRoot,
      `# Tasks\n\n- [ ] ${input.taskId} Scenario probe (depends: none)\n`,
      `${input.taskId} scenario plan`,
    );
    const started = await harness.startCampaign(repoRoot, planRev);
    const result = await getDevelopmentRunResult(
      harness.env.client,
      started.workflowId,
    );
    const desc = await harness.env.client.workflow
      .getHandle(started.workflowId)
      .describe();
    return {
      result,
      commitCounters: harness.commitFakes.counters,
      startedRunId: started.runId,
      finalRunId: desc.runId,
    };
  } finally {
    await harness.shutdown();
  }
}

describe("TA017 commit outcome scenarios", () => {
  it("G — commit failed scenario -> outcome failed kind commit; no completed; no Continue-As-New", async () => {
    const { result, commitCounters, startedRunId, finalRunId } =
      await runSingleTaskCommitScenario({
        commitScenario: "failed",
        taskId: "T940",
        prefix: "lewo-ta017-g-",
      });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed" && result.kind === "commit") {
      assert.equal(result.commitResult.outcome, "failed");
      assert.equal(result.commitResult.commitFailureCode, "commit_failed_technical");
      assert.equal(result.taskKey, "t940");
    } else {
      assert.fail(`expected kind=commit, got ${JSON.stringify(result)}`);
    }
    assert.equal(commitCounters.commits, 0, "no TrustedTaskCompletion on commit failure");
    assert.equal(commitCounters.failures, 1);
    assert.equal(finalRunId, startedRunId, "single-task failure never Continue-As-New's");
  });

  it("H — malformed CommitTask result -> supervisor commit_result_invalid", async () => {
    const { result } = await runSingleTaskCommitScenario({
      commitScenario: "malformed",
      taskId: "T941",
      prefix: "lewo-ta017-h-",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed" && result.kind === "supervisor") {
      assert.equal(result.supervisorFailureKind, "commit_result_invalid");
      assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
      assert.equal(result.taskKey, "t941");
    } else {
      assert.fail(`expected kind=supervisor, got ${JSON.stringify(result)}`);
    }
  });

  const MISMATCH_SCENARIOS: ReadonlyArray<{
    readonly letter: string;
    readonly scenario: Ta017CommitScenario;
    readonly taskId: string;
  }> = [
    { letter: "I", scenario: "source_workflow_mismatch", taskId: "T942" },
    { letter: "J", scenario: "source_run_mismatch", taskId: "T943" },
    { letter: "K", scenario: "task_key_mismatch", taskId: "T944" },
    { letter: "L", scenario: "correlation_mismatch", taskId: "T945" },
    { letter: "M", scenario: "scope_mismatch", taskId: "T946" },
    { letter: "N", scenario: "accepted_revision_mismatch", taskId: "T947" },
    { letter: "O", scenario: "base_revision_mismatch", taskId: "T948" },
  ];

  for (const { letter, scenario, taskId } of MISMATCH_SCENARIOS) {
    it(`${letter} — commit ${scenario} -> commit_identity_mismatch`, async () => {
      const { result } = await runSingleTaskCommitScenario({
        commitScenario: scenario,
        taskId,
        prefix: `lewo-ta017-${letter.toLowerCase()}-`,
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "supervisor") {
        assert.equal(result.supervisorFailureKind, "commit_identity_mismatch");
        assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
      } else {
        assert.fail(`expected kind=supervisor, got ${JSON.stringify(result)}`);
      }
    });
  }
});

describe("TA017 failed CommitTask provenance matrix", () => {
  const FAILED_MISMATCH: ReadonlyArray<{
    readonly letter: string;
    readonly scenario: Ta017CommitScenario;
    readonly taskId: string;
  }> = [
    { letter: "AL", scenario: "failed_source_workflow_mismatch", taskId: "T960" },
    { letter: "AM", scenario: "failed_source_run_mismatch", taskId: "T961" },
    { letter: "AN", scenario: "failed_task_key_mismatch", taskId: "T962" },
    { letter: "AO", scenario: "failed_correlation_mismatch", taskId: "T963" },
    { letter: "AP", scenario: "failed_scope_mismatch", taskId: "T964" },
  ];

  for (const { letter, scenario, taskId } of FAILED_MISMATCH) {
    it(`${letter} — failed CommitTask ${scenario} -> commit_identity_mismatch (not kind=commit)`, async () => {
      const { result, commitCounters, startedRunId, finalRunId } =
        await runSingleTaskCommitScenario({
          commitScenario: scenario,
          taskId,
          prefix: `lewo-ta017-${letter.toLowerCase()}-`,
        });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "supervisor") {
        assert.equal(result.supervisorFailureKind, "commit_identity_mismatch");
      } else {
        assert.fail(
          `expected supervisor commit_identity_mismatch, got ${JSON.stringify(result)}`,
        );
      }
      assert.equal(commitCounters.commits, 0);
      assert.equal(finalRunId, startedRunId, "no Continue-As-New on mismatch");
    });
  }

  it("AQ — valid failed CommitTask with only required source IDs -> kind=commit", async () => {
    const { result, startedRunId, finalRunId } = await runSingleTaskCommitScenario({
      commitScenario: "failed_required_only",
      taskId: "T965",
      prefix: "lewo-ta017-aq-",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed" && result.kind === "commit") {
      assert.equal(result.commitResult.outcome, "failed");
      assert.equal(result.commitResult.taskKey, undefined);
      assert.equal(result.commitResult.requestCorrelationId, undefined);
      assert.equal(result.commitResult.executionScopeKey, undefined);
    } else {
      assert.fail(`expected kind=commit, got ${JSON.stringify(result)}`);
    }
    assert.equal(finalRunId, startedRunId);
  });

  it("AR — valid failed CommitTask with all matching optional fields -> kind=commit", async () => {
    const { result } = await runSingleTaskCommitScenario({
      commitScenario: "failed_all_optional",
      taskId: "T966",
      prefix: "lewo-ta017-ar-",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed" && result.kind === "commit") {
      assert.equal(result.commitResult.outcome, "failed");
      assert.equal(result.commitResult.taskKey, "t966");
      assert.ok(result.commitResult.requestCorrelationId);
      assert.ok(result.commitResult.executionScopeKey);
    } else {
      assert.fail(`expected kind=commit, got ${JSON.stringify(result)}`);
    }
  });
});

// ————————————————————————————————————————————————————————————————
// AS / AT — irreversible commit settlement cancellation safety
// ————————————————————————————————————————————————————————————————

describe("TA017 commit settlement cancellation", () => {
  it("AS — cancel during COMMIT_RUNNING: parent stays open until CommitTask terminal; cancelled-after-commit", async () => {
    const repoRoot = initGitRepo("lewo-ta017-as-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "happy",
      commitPauseOnce: true,
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        "# Tasks\n\n- [ ] T970 AS cancel-after-commit (depends: none)\n- [ ] T971 AS must-not-run (depends: none)\n",
        "AS cancel plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null = null;
      for (let i = 0; i < 200; i += 1) {
        try {
          const s = await queryDevelopmentRunStatus(
            harness.env.client,
            started.workflowId,
          );
          if (s.stage === "COMMIT_RUNNING" && s.commitWorkflowId) {
            status = s;
            break;
          }
        } catch {
          // not queryable yet
        }
        await delay(50);
      }
      assert.ok(status, "expected COMMIT_RUNNING");
      assert.equal(status!.stage, "COMMIT_RUNNING");

      await harness.commitFakes.control.waitUntilPaused();

      const handle = harness.env.client.workflow.getHandle(started.workflowId);
      await handle.cancel();

      // Parent MUST remain open while CommitTask is still paused.
      for (let i = 0; i < 20; i += 1) {
        const desc = await handle.describe();
        assert.equal(
          desc.status.name,
          "RUNNING",
          "DevelopmentRun must not close while CommitTask settlement is in progress",
        );
        await delay(25);
      }

      harness.commitFakes.control.releasePause();

      const result = await getDevelopmentRunResult(
        harness.env.client,
        started.workflowId,
      );
      assert.equal(result.outcome, "cancelled");
      if (result.outcome === "cancelled" && "kind" in result && result.kind === "after_commit") {
        assert.equal(result.completed.length, 1);
        assert.equal(result.completed[0]!.taskKey, "t970");
        assert.equal(
          result.executionBaseRevision,
          result.completed[0]!.committedRevision,
        );
      } else {
        assert.fail(
          `expected cancelled kind=after_commit, got ${JSON.stringify(result)}`,
        );
      }

      assert.equal(harness.commitFakes.counters.commits, 1);
      assert.equal(harness.commitFakes.counters.failures, 0);

      const desc = await handle.describe();
      assert.equal(desc.runId, started.runId, "no Continue-As-New after cancel");
      assert.equal(desc.status.name, "COMPLETED");

      const chain = await walkDevelopmentRunChain(
        harness.env,
        started.workflowId,
        started.runId,
      );
      assert.equal(chain.runIds.length, 1, "no Continue-As-New run");
      assert.equal(chain.runTaskChildren, 1, "no next RunTask child");
      assert.equal(chain.commitChildren, 1);

      const events = chain.eventsByRun.get(started.runId) ?? [];
      const commitCompletedIdx = events.findIndex(
        (e) =>
          e.childWorkflowExecutionCompletedEventAttributes?.workflowType
            ?.name === "CommitTaskWorkflow",
      );
      const parentCompletedIdx = events.findIndex(
        (e) => e.workflowExecutionCompletedEventAttributes != null,
      );
      assert.ok(commitCompletedIdx >= 0, "CommitTask terminal event present");
      assert.ok(parentCompletedIdx >= 0, "parent terminal event present");
      assert.ok(
        commitCompletedIdx < parentCompletedIdx,
        "CommitTask terminal must precede parent terminal",
      );
    } finally {
      harness.commitFakes.control.releasePause();
      await harness.shutdown();
    }
  });

  it("AT — cancel during COMMIT_RUNNING with typed commit failure: no completion, no CAN, no next task", async () => {
    const repoRoot = initGitRepo("lewo-ta017-at-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "failed_all_optional",
      commitPauseOnce: true,
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        "# Tasks\n\n- [ ] T972 AT cancel+fail (depends: none)\n- [ ] T973 AT must-not-run (depends: none)\n",
        "AT cancel fail plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      for (let i = 0; i < 200; i += 1) {
        try {
          const s = await queryDevelopmentRunStatus(
            harness.env.client,
            started.workflowId,
          );
          if (s.stage === "COMMIT_RUNNING") break;
        } catch {
          // not queryable yet
        }
        await delay(50);
      }

      await harness.commitFakes.control.waitUntilPaused();
      const handle = harness.env.client.workflow.getHandle(started.workflowId);
      await handle.cancel();

      for (let i = 0; i < 20; i += 1) {
        const desc = await handle.describe();
        assert.equal(desc.status.name, "RUNNING");
        await delay(25);
      }

      harness.commitFakes.control.releasePause();

      const result = await getDevelopmentRunResult(
        harness.env.client,
        started.workflowId,
      );
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "commit") {
        assert.equal(result.commitResult.outcome, "failed");
      } else {
        assert.fail(`expected kind=commit failure, got ${JSON.stringify(result)}`);
      }

      assert.equal(harness.commitFakes.counters.commits, 0);
      assert.equal(harness.commitFakes.counters.failures, 1);

      const desc = await handle.describe();
      assert.equal(desc.runId, started.runId, "no Continue-As-New");

      const chain = await walkDevelopmentRunChain(
        harness.env,
        started.workflowId,
        started.runId,
      );
      assert.equal(chain.runIds.length, 1);
      assert.equal(chain.runTaskChildren, 1);
      assert.equal(chain.commitChildren, 1);
    } finally {
      harness.commitFakes.control.releasePause();
      await harness.shutdown();
    }
  });
});

// ————————————————————————————————————————————————————————————————
// AE — CommitTask child ID conflict fail closed.
// ————————————————————————————————————————————————————————————————

describe("TA017 CommitTask child conflict", () => {
  it("AE — CommitTask child ID conflict -> commit_child_start_failed; no adoption, no real commit", async () => {
    const repoRoot = initGitRepo("lewo-ta017-ae-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "pause_during_executor",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        "# Tasks\n\n- [ ] T910 AE conflict task (depends: none)\n",
        "AE conflict plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      let sourceRunTaskFirstExecutionRunId: string | null = null;
      let sourceRunTaskWorkflowId: string | null = null;
      for (let i = 0; i < 200; i += 1) {
        try {
          const status = await queryDevelopmentRunStatus(
            harness.env.client,
            started.workflowId,
          );
          if (status.stage === "TASK_RUNNING" && status.sourceRunTaskFirstExecutionRunId) {
            sourceRunTaskFirstExecutionRunId = status.sourceRunTaskFirstExecutionRunId;
            sourceRunTaskWorkflowId = status.sourceRunTaskWorkflowId;
            break;
          }
        } catch {
          // not queryable yet
        }
        await delay(50);
      }
      assert.ok(
        sourceRunTaskFirstExecutionRunId,
        "expected TASK_RUNNING with sourceRunTaskFirstExecutionRunId",
      );

      await harness.fakes.control.waitUntilPaused();

      const commitWorkflowId = buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId!);

      // Pre-occupy the deterministic CommitTaskWorkflow ID. Production
      // CommitTaskWorkflow decodes its input at the Workflow boundary and
      // fails closed before scheduling any Activity, so a garbage payload is
      // enough to durably occupy the ID under REJECT_DUPLICATE — no commit
      // Activity Worker involvement required.
      await assert.rejects(() =>
        harness.env.client.workflow.execute("CommitTaskWorkflow", {
          workflowId: commitWorkflowId,
          taskQueue: TASK_QUEUES.orchestration,
          args: [{}],
          workflowIdConflictPolicy: "FAIL",
          workflowIdReusePolicy: "REJECT_DUPLICATE",
        }),
      );

      harness.fakes.control.releasePause();

      const result = await getDevelopmentRunResult(
        harness.env.client,
        started.workflowId,
      );
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed" && result.kind === "supervisor") {
        assert.equal(result.supervisorFailureKind, "commit_child_start_failed");
        assert.equal(result.taskKey, "t910");
        assert.equal(result.sourceRunTaskWorkflowId, sourceRunTaskWorkflowId);
        assert.equal(result.commitWorkflowId, commitWorkflowId);
      } else {
        assert.fail(`expected kind=supervisor, got ${JSON.stringify(result)}`);
      }
      assert.equal(
        harness.commitFakes.counters.commits,
        0,
        "no adoption: the real commit Activity must never run for the conflicting ID",
      );
    } finally {
      await harness.shutdown();
    }
  });
});

// ————————————————————————————————————————————————————————————————
// AF, AG — Worker restart resiliency mid-TASK_RUNNING / mid-COMMIT_RUNNING.
// ————————————————————————————————————————————————————————————————

describe("TA017 Worker restart resiliency", () => {
  it("AF — Worker restart during TASK_RUNNING resumes the same durable execution; completed once", async () => {
    const repoRoot = initGitRepo("lewo-ta017-af-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "pause_during_executor",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        "# Tasks\n\n- [ ] T920 AF restart task (depends: none)\n",
        "AF restart plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null = null;
      for (let i = 0; i < 200; i += 1) {
        try {
          const s = await queryDevelopmentRunStatus(harness.env.client, started.workflowId);
          if (
            s.stage === "TASK_RUNNING" &&
            s.sourceRunTaskWorkflowId &&
            s.sourceRunTaskFirstExecutionRunId
          ) {
            status = s;
            break;
          }
        } catch {
          // not queryable yet
        }
        await delay(50);
      }
      assert.ok(status);
      const childWorkflowIdBefore = status!.sourceRunTaskWorkflowId!;
      const childRunIdBefore = status!.sourceRunTaskFirstExecutionRunId!;
      const campaignRunIdBefore = started.runId;

      await harness.fakes.control.waitUntilPaused();
      await harness.restartOrchestrationWorker();
      harness.fakes.control.releasePause();

      const result = await getDevelopmentRunResult(harness.env.client, started.workflowId);
      assert.equal(result.outcome, "completed");
      if (result.outcome === "completed") {
        assert.equal(result.completed.length, 1);
        assert.equal(result.completed[0]!.sourceRunTaskWorkflowId, childWorkflowIdBefore);
        assert.equal(
          result.completed[0]!.sourceRunTaskFirstExecutionRunId,
          childRunIdBefore,
        );
      }

      const desc = await harness.env.client.workflow.getHandle(started.workflowId).describe();
      assert.equal(desc.runId, campaignRunIdBefore, "single-task campaign never Continue-As-New's");
    } finally {
      await harness.shutdown();
    }
  });

  it("AG — Worker restart during COMMIT_RUNNING resumes the same commit child; exactly one completion", async () => {
    const repoRoot = initGitRepo("lewo-ta017-ag-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "happy",
      commitScenario: "pause_once",
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        "# Tasks\n\n- [ ] T921 AG restart task (depends: none)\n",
        "AG restart plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null = null;
      for (let i = 0; i < 200; i += 1) {
        try {
          const s = await queryDevelopmentRunStatus(harness.env.client, started.workflowId);
          if (s.stage === "COMMIT_RUNNING" && s.commitWorkflowId) {
            status = s;
            break;
          }
        } catch {
          // not queryable yet
        }
        await delay(50);
      }
      assert.ok(status);
      const commitWorkflowIdBefore = status!.commitWorkflowId!;

      await harness.commitFakes.control.waitUntilPaused();
      await harness.restartOrchestrationWorker();
      harness.commitFakes.control.releasePause();

      const result = await getDevelopmentRunResult(harness.env.client, started.workflowId);
      assert.equal(result.outcome, "completed");
      if (result.outcome === "completed") {
        assert.equal(result.completed.length, 1);
        assert.equal(result.completed[0]!.commitWorkflowId, commitWorkflowIdBefore);
      }
      assert.equal(
        harness.commitFakes.counters.commits,
        1,
        "exactly one successful commit despite the mid-flight Worker restart",
      );
    } finally {
      await harness.shutdown();
    }
  });
});

// ————————————————————————————————————————————————————————————————
// AI — development:query without a Run ID targets the current continued
// execution.
// ————————————————————————————————————————————————————————————————

describe("TA017 continuation query semantics", () => {
  it("AI — development:query without Run ID targets the current continued execution", async () => {
    const repoRoot = initGitRepo("lewo-ta017-ai-");
    const registry = makeRegistry(repoRoot);
    const harness = await createTa017Harness({
      registry,
      pipelineScenario: "pause_during_executor",
      commitScenario: "happy",
      initialBaseRevision: ZERO_REVISION,
    });
    try {
      const planRev = writeCommitPlan(
        repoRoot,
        [
          "# Tasks",
          "",
          "- [ ] T930 AI first (depends: none)",
          "- [ ] T931 AI second (depends: none)",
          "",
        ].join("\n"),
        "AI plan",
      );
      const started = await harness.startCampaign(repoRoot, planRev);

      // First RunTask (t930) pauses in executor — release after observing pause #1.
      await harness.fakes.control.waitUntilPauseCount(1);
      harness.fakes.control.releasePause();

      // Poll status via workflowId ONLY (no runId) until the continued Run reports
      // the SECOND task running. Do not release-poll: wait for pause occurrence #2.
      let status: Awaited<ReturnType<typeof queryDevelopmentRunStatus>> | null = null;
      for (let i = 0; i < 400; i += 1) {
        try {
          const s = await queryDevelopmentRunStatus(harness.env.client, started.workflowId);
          if (s.stage === "TASK_RUNNING" && s.activeTaskKey === "t931") {
            status = s;
            break;
          }
        } catch {
          // not queryable yet, or first task still resolving / Continue-As-New
        }
        await delay(25);
      }
      assert.ok(status, "expected continued-Run status for t931 via workflowId-only query");
      assert.equal(
        status!.sourceRunTaskWorkflowId,
        buildDevelopmentRunTaskWorkflowId({
          repositoryKey: REPO_KEY,
          planDigest: started.planDigest,
          taskKey: "t931",
        }),
      );

      // A workflowId-only handle's describe() must also target the continued
      // Run, never the original (now-closed) first Run.
      const desc = await harness.env.client.workflow.getHandle(started.workflowId).describe();
      assert.notEqual(desc.runId, started.runId);

      await harness.fakes.control.waitUntilPauseCount(2);
      harness.fakes.control.releasePause();

      const result = await getDevelopmentRunResult(harness.env.client, started.workflowId);
      assert.equal(result.outcome, "completed");
      if (result.outcome === "completed") {
        assert.equal(result.completed.length, 2);
      }
    } finally {
      await harness.shutdown();
    }
  });
});

// ————————————————————————————————————————————————————————————————
// T — brand-new external start with a forged checkpoint/completed payload.
// ————————————————————————————————————————————————————————————————

describe("TA017 forged external start payload rejection", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let run: Promise<void>;

  before(async () => {
    env = await createOrchestrationTestEnv();
  installTestRuntimeIdentityEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const options = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    orchWorker = await Worker.create(options);
    run = orchWorker.run();
  });

  after(async () => {
    orchWorker.shutdown();
    await Promise.allSettled([run]);
    await env.teardown();
  });

  it("T — forged Continue-As-New checkpoint payload on a brand-new start is rejected", async () => {
    const workflowId = buildDevelopmentRunWorkflowId(REPO_KEY, `sha256:${"1".repeat(64)}`);
    await assert.rejects(
      () =>
        env.client.workflow.execute(DEVELOPMENT_RUN_WORKFLOW_NAME, {
          workflowId,
          taskQueue: TASK_QUEUES.orchestration,
          args: [
            {
              schemaVersion: "development-run-checkpoint/1",
              plan: {},
              completed: [],
              executionBaseRevision: ZERO_REVISION,
              orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
              policyVersion: "1.0.0",
              status: "running",
            },
          ],
          workflowIdConflictPolicy: "FAIL",
          workflowIdReusePolicy: "REJECT_DUPLICATE",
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
          joined.includes("initial start rejected")
        );
      },
    );
  });

  it("T — forged completed-array payload on a brand-new start is rejected", async () => {
    const workflowId = buildDevelopmentRunWorkflowId(REPO_KEY, `sha256:${"2".repeat(64)}`);
    await assert.rejects(
      () =>
        env.client.workflow.execute(DEVELOPMENT_RUN_WORKFLOW_NAME, {
          workflowId,
          taskQueue: TASK_QUEUES.orchestration,
          args: [
            {
              completed: [],
              runTaskRequestCorrelationId: "33333333-3333-4333-8333-333333333333",
              orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
              policyVersion: "1.0.0",
            },
          ],
          workflowIdConflictPolicy: "FAIL",
          workflowIdReusePolicy: "REJECT_DUPLICATE",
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
          joined.includes("initial start rejected")
        );
      },
    );
  });
});
