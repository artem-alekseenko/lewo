import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import { requestRunTaskCancellation } from "../../src/client/cancel.js";
import {
  ORDINARY_WORKFLOW_START_ID_POLICIES,
  startRunTaskWorkflow,
} from "../../src/client/start.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { createTa011FakeActivities } from "../helpers/ta011-fake-pipeline.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";

describe("ordinary workflow:start identity against Temporal", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let activityWorkers: Worker[];
  let runs: Promise<void>[];

  before(async () => {
    env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    // Hang in executor so ordinary start conflict tests observe an *active* run;
    // cancellation still completes via cancel_during_executor fake + cleanup.
    const fakes = createTa011FakeActivities("cancel_during_executor");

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
        activities: fakes.workspaceActivities,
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

  it("keeps unit-level FAIL / REJECT_DUPLICATE policy constants", () => {
    assert.deepEqual(ORDINARY_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });
  });

  it("rejects a second active start for the same Workflow ID", async () => {
    const request = buildStartRequest({
      repositoryKey: "identity-repo-active",
      taskKey: "identity-task-active",
      requestCorrelationId: "55555555-5555-4555-8555-555555555555",
    });
    const config = {
      address: env.address,
      namespace: env.namespace ?? TEST_NAMESPACE,
    };
    const first = await startRunTaskWorkflow(env.client, config, request);
    assert.ok(first.runId.length > 0);

    await assert.rejects(
      () =>
        startRunTaskWorkflow(
          env.client,
          config,
          buildStartRequest({
            ...request,
            // Different correlation must still fail: Workflow ID is task identity.
            requestCorrelationId: "66666666-6666-4666-8666-666666666666",
          }),
        ),
      (error: unknown) =>
        error instanceof Error &&
        error.message.includes("ordinary workflow:start rejected"),
    );

    await requestRunTaskCancellation(env.client, first.workflowId);
  });

  it("does not allow ordinary start to become authorizeRerun after terminal closure", async () => {
    const request = buildStartRequest({
      repositoryKey: "identity-repo-closed",
      taskKey: "identity-task-closed",
      requestCorrelationId: "77777777-7777-4777-8777-777777777777",
    });
    const config = {
      address: env.address,
      namespace: env.namespace ?? TEST_NAMESPACE,
    };
    const first = await startRunTaskWorkflow(env.client, config, request);
    await requestRunTaskCancellation(env.client, first.workflowId);

    await assert.rejects(
      () =>
        startRunTaskWorkflow(
          env.client,
          config,
          buildStartRequest({
            ...request,
            requestCorrelationId: "88888888-8888-4888-8888-888888888888",
          }),
        ),
      (error: unknown) => {
        if (!(error instanceof Error)) {
          return false;
        }
        // Wrapped by startRunTaskWorkflow or raw SDK conflict for reuse.
        return (
          error.message.includes("ordinary workflow:start rejected") ||
          error instanceof WorkflowExecutionAlreadyStartedError ||
          error.message.includes("already started")
        );
      },
    );
  });
});
