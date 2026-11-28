import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { Worker } from "@temporalio/worker";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { startRunTaskWorkflow } from "../../src/client/start.js";
import {
  COMMIT_TASK_WORKFLOW_NAME,
  startCommitTaskWorkflow,
} from "../../src/client/start-commit.js";
import { ORDINARY_WORKFLOW_START_ID_POLICIES } from "../../src/client/start.js";
import { createCommitActivities } from "../../src/commit/activities.js";
import { CommitService } from "../../src/commit/service.js";
import { verifyTrustedCommitActivityScope } from "../../src/commit/activity-context.js";
import { isCommitBoundaryError } from "../../src/commit/errors.js";
import { readCommitMetadata } from "../../src/commit/git-commit.js";
import type { CommitTaskResult } from "../../src/contracts/commit.js";
import type { ReadyForCommitResult } from "../../src/contracts/results.js";
import { buildCommitWorkflowId } from "../../src/pure/commit-workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} from "../../src/workers/commit-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createTa011FakeActivities,
  type PipelineScenario,
} from "../helpers/ta011-fake-pipeline.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import {
  commitTaskInput,
  gitRevParse,
  makeCommitService,
  prepareReadyForCommitFixture,
  TA012_NAMESPACE,
  TA012_REPO_KEY,
  TA012_TARGET_REF,
} from "../helpers/ta012-fixtures.js";

function createDeferred<T = void>(): {
  promise: Promise<T>;
  resolve: (value: T | PromiseLike<T>) => void;
} {
  let resolve!: (value: T | PromiseLike<T>) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

async function runCommitWorkflow(input: {
  env: TestWorkflowEnvironment;
  prepared: ReturnType<typeof prepareReadyForCommitFixture>;
  service?: CommitService;
  rawArgs?: unknown[];
}): Promise<unknown> {
  const namespace = input.env.namespace ?? TEST_NAMESPACE;
  const service =
    input.service ?? makeCommitService(input.prepared.config);
  const activities = createCommitActivities(service);

  const orchOptions = buildOrchestrationWorkerOptions({
    connection: input.env.nativeConnection,
    namespace,
    workflowsPath: orchestrationWorkflowsPath(),
  });
  assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
  const orchWorker = await Worker.create(orchOptions);

  const commitOptions = buildCommitWorkerOptions({
    connection: input.env.nativeConnection,
    namespace,
    activities,
  });
  assertCommitWorkerIsActivityOnly(commitOptions);
  const commitWorker = await Worker.create(commitOptions);

  const runs = [orchWorker.run(), commitWorker.run()];
  try {
    const workflowId = buildCommitWorkflowId(
      input.prepared.sourceFirstExecutionRunId,
    );
    const handle = await input.env.client.workflow.start(
      COMMIT_TASK_WORKFLOW_NAME,
      {
        taskQueue: TASK_QUEUES.orchestration,
        workflowId,
        args:
          input.rawArgs ??
          [commitTaskInput(input.prepared)],
        ...ORDINARY_WORKFLOW_START_ID_POLICIES,
      },
    );
    return await handle.result();
  } finally {
    orchWorker.shutdown();
    commitWorker.shutdown();
    await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
  }
}

async function startFakeRunTask(input: {
  env: TestWorkflowEnvironment;
  scenario: PipelineScenario;
  taskKey: string;
  correlation: string;
}): Promise<{
  workflowId: string;
  firstExecutionRunId: string;
  result: unknown;
}> {
  const fakes = createTa011FakeActivities(input.scenario);
  const namespace = input.env.namespace ?? TEST_NAMESPACE;

  const orchOptions = buildOrchestrationWorkerOptions({
    connection: input.env.nativeConnection,
    namespace,
    workflowsPath: orchestrationWorkflowsPath(),
  });
  const orchWorker = await Worker.create(orchOptions);
  const workspaceWorker = await Worker.create({
    connection: input.env.nativeConnection,
    namespace,
    taskQueue: TASK_QUEUES.workspace,
    activities: fakes.workspaceActivities,
  });
  const executorWorker = await Worker.create({
    connection: input.env.nativeConnection,
    namespace,
    taskQueue: TASK_QUEUES.executor,
    activities: fakes.executorActivities,
  });
  const validationWorker = await Worker.create({
    connection: input.env.nativeConnection,
    namespace,
    taskQueue: TASK_QUEUES.validation,
    activities: fakes.validationActivities,
  });
  const reportWorker = await Worker.create({
    connection: input.env.nativeConnection,
    namespace,
    taskQueue: TASK_QUEUES.reportValidator,
    activities: fakes.reportValidatorActivities,
  });
  const reviewerWorker = await Worker.create({
    connection: input.env.nativeConnection,
    namespace,
    taskQueue: TASK_QUEUES.reviewer,
    activities: fakes.reviewerActivities,
  });

  const runs = [
    orchWorker.run(),
    workspaceWorker.run(),
    executorWorker.run(),
    validationWorker.run(),
    reportWorker.run(),
    reviewerWorker.run(),
  ];

  try {
    const started = await startRunTaskWorkflow(
      input.env.client,
      { address: input.env.address, namespace },
      buildStartRequest({
        repositoryKey: "ta011-repo",
        taskKey: input.taskKey,
        requestCorrelationId: input.correlation,
      }),
    );
    const handle = input.env.client.workflow.getHandle(
      started.workflowId,
      undefined,
      { firstExecutionRunId: started.runId },
    );
    const result = await handle.result();
    return {
      workflowId: started.workflowId,
      firstExecutionRunId: started.runId,
      result,
    };
  } finally {
    orchWorker.shutdown();
    workspaceWorker.shutdown();
    executorWorker.shutdown();
    validationWorker.shutdown();
    reportWorker.shutdown();
    reviewerWorker.shutdown();
    await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
  }
}

describe("TA012 CommitTaskWorkflow integration", () => {
  let env: TestWorkflowEnvironment;

  before(async () => {
    env = await createOrchestrationTestEnv();
  });

  after(async () => {
    await env.teardown();
  });

  it("happy path: commits exact accepted tree (#1)", async () => {
    const prepared = prepareReadyForCommitFixture({
      sourceFirstExecutionRunId: "11111111-1111-4111-8111-111111111111",
    });
    const result = (await runCommitWorkflow({ env, prepared })) as {
      outcome: string;
      acceptedRevision?: string;
      baseRevision?: string;
      commitRevision?: string;
      targetRef?: string;
      disposition?: string;
    };

    assert.equal(result.outcome, "committed");
    assert.equal(result.acceptedRevision, prepared.acceptedRevision);
    assert.equal(result.baseRevision, prepared.baseRevision);
    assert.equal(result.targetRef, TA012_TARGET_REF);
    assert.equal(result.disposition, "created");

    const head = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    assert.equal(head, result.commitRevision);

    const meta = readCommitMetadata(
      prepared.repoRoot,
      result.commitRevision!,
    );
    assert.equal(meta.tree, prepared.acceptedRevision);
    assert.equal(meta.parents.length, 1);
    assert.equal(meta.parents[0], prepared.baseRevision);
    assert.match(meta.message, /^chore\(agent\): apply accepted task changes \(LEWO-RUN-111111111111\)\n/);
  });

  it("Workflow decoder rejects forbidden/malformed input before Activity", async () => {
    const prepared = prepareReadyForCommitFixture({
      sourceFirstExecutionRunId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa01",
    });
    const base = commitTaskInput(prepared);
    const cases: unknown[] = [
      { ...base, targetRef: "refs/heads/evil" },
      { ...base, baseRevision: prepared.baseRevision },
      { ...base, acceptedRevision: prepared.acceptedRevision },
      {
        ...base,
        readyForCommit: { ...base.readyForCommit, outcome: "blocked" },
      },
      {
        ...base,
        sourceFirstExecutionRunId: "NOT-A-UUID",
      },
      {
        ...base,
        unexpectedField: true,
      },
    ];

    for (const [index, raw] of cases.entries()) {
      let activityCalls = 0;
      const namespace = env.namespace ?? TEST_NAMESPACE;
      const orchWorker = await Worker.create(
        buildOrchestrationWorkerOptions({
          connection: env.nativeConnection,
          namespace,
          workflowsPath: orchestrationWorkflowsPath(),
        }),
      );
      const commitWorker = await Worker.create(
        buildCommitWorkerOptions({
          connection: env.nativeConnection,
          namespace,
          activities: {
            async commitAcceptedRevision(): Promise<CommitTaskResult> {
              activityCalls += 1;
              throw new Error("commit Activity must not run");
            },
            async proveCheckedOutTargetCoherent() {
              return { coherent: true, status: "synchronized" as const };
            },
          },
        }),
      );
      const runs = [orchWorker.run(), commitWorker.run()];
      try {
        await assert.rejects(
          async () => {
            const handle = await env.client.workflow.start(
              COMMIT_TASK_WORKFLOW_NAME,
              {
                taskQueue: TASK_QUEUES.orchestration,
                workflowId: buildCommitWorkflowId(
                  `bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbb${String(index).padStart(2, "0")}`,
                ),
                args: [raw],
                ...ORDINARY_WORKFLOW_START_ID_POLICIES,
              },
            );
            await handle.result();
          },
          (err: unknown) => {
            const text = err instanceof Error ? err.message : String(err);
          return (
            text.includes("DecodeError") ||
            text.includes("forbidden field") ||
            text.includes("unknown field") ||
            text.includes("must be") ||
            text.includes("orchestration_invariant_failed") ||
            text.includes("Workflow execution failed")
          );
          },
        );
        assert.equal(activityCalls, 0, `case ${index} scheduled Activity`);
      } finally {
        orchWorker.shutdown();
        commitWorker.shutdown();
        await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
      }
    }
  });

  it("cancellation after Activity entered nonCancellable still returns committed (#38)", async () => {
    const prepared = prepareReadyForCommitFixture({
      sourceFirstExecutionRunId: "22222222-2222-4222-8222-222222222222",
    });
    const entered = createDeferred();
    const release = createDeferred();
    let cancelRequestedAfterEnter = false;

    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities: {
          async commitAcceptedRevision(
            input: unknown,
          ): Promise<CommitTaskResult> {
            entered.resolve();
            await release.promise;
            const decoded = input as {
              sourceWorkflowId: string;
              sourceFirstExecutionRunId: string;
              readyForCommit: ReadyForCommitResult;
            };
            return {
              outcome: "committed",
              sourceWorkflowId: decoded.sourceWorkflowId,
              sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
              executionScopeKey: decoded.readyForCommit.executionScopeKey,
              taskKey: decoded.readyForCommit.taskKey,
              requestCorrelationId:
                decoded.readyForCommit.requestCorrelationId,
              acceptedRevision: decoded.readyForCommit.acceptedRevision,
              baseRevision: prepared.baseRevision,
              commitRevision: "cccccccccccccccccccccccccccccccccccccccc",
              targetRef: TA012_TARGET_REF,
              implementationReport: decoded.readyForCommit.implementation.report,
              review: decoded.readyForCommit.review.review,
              reviewedSnapshotId:
                decoded.readyForCommit.review.reviewedSnapshotId,
              reviewedSnapshotAuthorizationDigest:
                decoded.readyForCommit.review
                  .reviewedSnapshotAuthorizationDigest,
              disposition: "created",
              checkoutSynchronization: { status: "synchronized" },
            };
          },
          async proveCheckedOutTargetCoherent() {
            return { coherent: true, status: "synchronized" as const };
          },
        },
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      const handle = await env.client.workflow.start(COMMIT_TASK_WORKFLOW_NAME, {
        taskQueue: TASK_QUEUES.orchestration,
        workflowId: buildCommitWorkflowId(
          prepared.sourceFirstExecutionRunId,
        ),
        args: [commitTaskInput(prepared)],
        ...ORDINARY_WORKFLOW_START_ID_POLICIES,
      });

      await entered.promise;
      cancelRequestedAfterEnter = true;
      await handle.cancel();
      release.resolve();

      const result = (await handle.result()) as { outcome: string };
      assert.equal(cancelRequestedAfterEnter, true);
      assert.equal(result.outcome, "committed");
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });

  it("wrong firstExecutionRunId rejected at activity scope (#10)", async () => {
    const prepared = prepareReadyForCommitFixture({
      sourceFirstExecutionRunId: "33333333-3333-4333-8333-333333333333",
    });
    assert.throws(
      () =>
        verifyTrustedCommitActivityScope({
          namespace: TA012_NAMESPACE,
          commitWorkflowId: buildCommitWorkflowId(
            "44444444-4444-4444-8444-444444444444",
          ),
          sourceWorkflowId: prepared.sourceWorkflowId,
          sourceFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
          readyForCommit: prepared.readyForCommit,
          configuredRepositoryKey: TA012_REPO_KEY,
        }),
      (err: unknown) =>
        isCommitBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );

    const namespace = env.namespace ?? TEST_NAMESPACE;
    const service = makeCommitService(prepared.config);
    const activities = createCommitActivities(service);
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    const orchWorker = await Worker.create(orchOptions);
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities,
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      const runA = "55555555-5555-4555-8555-555555555555";
      const runB = "66666666-6666-4666-8666-666666666666";
      await assert.rejects(
        async () => {
          const handle = await env.client.workflow.start(
            COMMIT_TASK_WORKFLOW_NAME,
            {
              taskQueue: TASK_QUEUES.orchestration,
              workflowId: buildCommitWorkflowId(runA),
              args: [
                commitTaskInput(prepared, {
                  sourceFirstExecutionRunId: runB,
                }),
              ],
              ...ORDINARY_WORKFLOW_START_ID_POLICIES,
            },
          );
          await handle.result();
        },
        (err: unknown) => {
          const texts: string[] = [];
          let cur: unknown = err;
          for (let i = 0; i < 6 && cur !== undefined && cur !== null; i += 1) {
            if (cur instanceof Error) {
              texts.push(cur.message);
              cur = cur.cause;
              continue;
            }
            texts.push(String(cur));
            break;
          }
          const joined = texts.join("\n");
          return (
            joined.includes("orchestration_invariant_failed") ||
            joined.includes("commit workflowId mismatch") ||
            joined.includes("Activity task failed") ||
            joined.includes("Workflow execution failed")
          );
        },
      );
      assert.equal(
        gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
        prepared.baseRevision,
      );
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });
});

describe("TA012 trusted Client startCommitTaskWorkflow", () => {
  let env: TestWorkflowEnvironment;

  before(async () => {
    env = await createOrchestrationTestEnv();
  });

  after(async () => {
    await env.teardown();
  });

  it("ReadyForCommit → startCommitTaskWorkflow → CommitTaskWorkflow committed", async () => {
    const source = await startFakeRunTask({
      env,
      scenario: "happy",
      taskKey: "task-commit-client-happy",
      correlation: "cccccccc-cccc-4ccc-8ccc-cccccccccc01",
    });
    assert.equal(
      (source.result as { outcome: string }).outcome,
      "ready_for_commit",
    );

    let seenReady: ReadyForCommitResult | undefined;
    let commitStarts = 0;
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities: {
          async commitAcceptedRevision(
            input: unknown,
          ): Promise<CommitTaskResult> {
            commitStarts += 1;
            const decoded = input as {
              sourceWorkflowId: string;
              sourceFirstExecutionRunId: string;
              readyForCommit: ReadyForCommitResult;
              commitTimestampUnixSeconds: number;
            };
            seenReady = decoded.readyForCommit;
            assert.equal(decoded.sourceWorkflowId, source.workflowId);
            assert.equal(
              decoded.sourceFirstExecutionRunId,
              source.firstExecutionRunId,
            );
            assert.equal(decoded.readyForCommit.outcome, "ready_for_commit");
            return {
              outcome: "committed",
              sourceWorkflowId: decoded.sourceWorkflowId,
              sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
              executionScopeKey: decoded.readyForCommit.executionScopeKey,
              taskKey: decoded.readyForCommit.taskKey,
              requestCorrelationId:
                decoded.readyForCommit.requestCorrelationId,
              acceptedRevision: decoded.readyForCommit.acceptedRevision,
              baseRevision: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              commitRevision: "cccccccccccccccccccccccccccccccccccccccc",
              targetRef: "refs/heads/main",
              implementationReport: decoded.readyForCommit.implementation.report,
              review: decoded.readyForCommit.review.review,
              reviewedSnapshotId:
                decoded.readyForCommit.review.reviewedSnapshotId,
              reviewedSnapshotAuthorizationDigest:
                decoded.readyForCommit.review
                  .reviewedSnapshotAuthorizationDigest,
              disposition: "created",
              checkoutSynchronization: { status: "synchronized" },
            };
          },
          async proveCheckedOutTargetCoherent() {
            return { coherent: true, status: "synchronized" as const };
          },
        },
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      const started = await startCommitTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          sourceWorkflowId: source.workflowId,
          sourceFirstExecutionRunId: source.firstExecutionRunId,
        },
      );
      assert.equal(
        started.workflowId,
        buildCommitWorkflowId(source.firstExecutionRunId),
      );
      const handle = env.client.workflow.getHandle(started.workflowId);
      const result = (await handle.result()) as { outcome: string };
      assert.equal(result.outcome, "committed");
      assert.equal(commitStarts, 1);
      assert.ok(seenReady);
      assert.deepEqual(seenReady, source.result);
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });

  it("blocked source → commit_source_not_ready; no CommitTaskWorkflow", async () => {
    const source = await startFakeRunTask({
      env,
      scenario: "executor_external_block",
      taskKey: "task-commit-client-blocked",
      correlation: "cccccccc-cccc-4ccc-8ccc-cccccccccc02",
    });
    assert.equal((source.result as { outcome: string }).outcome, "blocked");

    let commitStarts = 0;
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities: {
          async commitAcceptedRevision(): Promise<CommitTaskResult> {
            commitStarts += 1;
            throw new Error("must not run");
          },
          async proveCheckedOutTargetCoherent() {
            return { coherent: true, status: "synchronized" as const };
          },
        },
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      await assert.rejects(
        () =>
          startCommitTaskWorkflow(
            env.client,
            { address: env.address, namespace },
            {
              sourceWorkflowId: source.workflowId,
              sourceFirstExecutionRunId: source.firstExecutionRunId,
            },
          ),
        /commit_source_not_ready/,
      );
      assert.equal(commitStarts, 0);
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });

  it("failed source → commit_source_not_ready; no CommitTaskWorkflow", async () => {
    const source = await startFakeRunTask({
      env,
      scenario: "reviewer_invalid_to_current_limit",
      taskKey: "task-commit-client-failed",
      correlation: "cccccccc-cccc-4ccc-8ccc-cccccccccc03",
    });
    assert.equal((source.result as { outcome: string }).outcome, "failed");

    await assert.rejects(
      () =>
        startCommitTaskWorkflow(
          env.client,
          {
            address: env.address,
            namespace: env.namespace ?? TEST_NAMESPACE,
          },
          {
            sourceWorkflowId: source.workflowId,
            sourceFirstExecutionRunId: source.firstExecutionRunId,
          },
        ),
      /commit_source_not_ready/,
    );
  });

  it("wrong firstExecutionRunId rejected; no CommitTaskWorkflow", async () => {
    const source = await startFakeRunTask({
      env,
      scenario: "happy",
      taskKey: "task-commit-client-wrong-run",
      correlation: "cccccccc-cccc-4ccc-8ccc-cccccccccc04",
    });
    assert.equal(
      (source.result as { outcome: string }).outcome,
      "ready_for_commit",
    );

    let commitStarts = 0;
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities: {
          async commitAcceptedRevision(): Promise<CommitTaskResult> {
            commitStarts += 1;
            throw new Error("must not run");
          },
          async proveCheckedOutTargetCoherent() {
            return { coherent: true, status: "synchronized" as const };
          },
        },
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      await assert.rejects(
        () =>
          startCommitTaskWorkflow(
            env.client,
            { address: env.address, namespace },
            {
              sourceWorkflowId: source.workflowId,
              sourceFirstExecutionRunId:
                "99999999-9999-4999-8999-999999999999",
            },
          ),
        /commit_source_not_ready/,
      );
      assert.equal(commitStarts, 0);
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });

  it("exact firstExecutionRunId selects the pinned source result", async () => {
    const source = await startFakeRunTask({
      env,
      scenario: "happy",
      taskKey: "task-commit-client-pin",
      correlation: "cccccccc-cccc-4ccc-8ccc-cccccccccc05",
    });
    const ready = source.result as ReadyForCommitResult;
    assert.equal(ready.outcome, "ready_for_commit");

    let seen: ReadyForCommitResult | undefined;
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchWorker = await Worker.create(
      buildOrchestrationWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        workflowsPath: orchestrationWorkflowsPath(),
      }),
    );
    const commitWorker = await Worker.create(
      buildCommitWorkerOptions({
        connection: env.nativeConnection,
        namespace,
        activities: {
          async commitAcceptedRevision(
            input: unknown,
          ): Promise<CommitTaskResult> {
            const decoded = input as {
              readyForCommit: ReadyForCommitResult;
              sourceWorkflowId: string;
              sourceFirstExecutionRunId: string;
            };
            seen = decoded.readyForCommit;
            return {
              outcome: "committed",
              sourceWorkflowId: decoded.sourceWorkflowId,
              sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
              executionScopeKey: decoded.readyForCommit.executionScopeKey,
              taskKey: decoded.readyForCommit.taskKey,
              requestCorrelationId:
                decoded.readyForCommit.requestCorrelationId,
              acceptedRevision: decoded.readyForCommit.acceptedRevision,
              baseRevision: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              commitRevision: "cccccccccccccccccccccccccccccccccccccccc",
              targetRef: "refs/heads/main",
              implementationReport: decoded.readyForCommit.implementation.report,
              review: decoded.readyForCommit.review.review,
              reviewedSnapshotId:
                decoded.readyForCommit.review.reviewedSnapshotId,
              reviewedSnapshotAuthorizationDigest:
                decoded.readyForCommit.review
                  .reviewedSnapshotAuthorizationDigest,
              disposition: "created",
              checkoutSynchronization: { status: "synchronized" },
            };
          },
          async proveCheckedOutTargetCoherent() {
            return { coherent: true, status: "synchronized" as const };
          },
        },
      }),
    );
    const runs = [orchWorker.run(), commitWorker.run()];
    try {
      const started = await startCommitTaskWorkflow(
        env.client,
        { address: env.address, namespace },
        {
          sourceWorkflowId: source.workflowId,
          sourceFirstExecutionRunId: source.firstExecutionRunId,
        },
      );
      await env.client.workflow.getHandle(started.workflowId).result();
      assert.deepEqual(seen, ready);
      assert.equal(seen?.requestCorrelationId, ready.requestCorrelationId);
      assert.equal(seen?.acceptedRevision, ready.acceptedRevision);
    } finally {
      orchWorker.shutdown();
      commitWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  });
});
