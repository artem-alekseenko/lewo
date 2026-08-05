import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { Worker } from "@temporalio/worker";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import {
  startRunTaskWorkflow,
  type StartWorkflowResponse,
} from "../../src/client/start.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { createTa011FakeActivities } from "../helpers/ta011-fake-pipeline.js";

/**
 * Start-identity integration for RunTaskWorkflow.
 * TA011 pipeline/cancellation coverage lives in ta011-pipeline.integration.test.ts.
 */
describe("RunTaskWorkflow integration (start identity)", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let activityWorkers: Worker[];
  let runs: Promise<void>[];

  before(async () => {
    env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const fakes = createTa011FakeActivities("happy");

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

  async function startRun(input: {
    repositoryKey: string;
    taskKey: string;
    requestCorrelationId: string;
  }): Promise<StartWorkflowResponse> {
    return startRunTaskWorkflow(
      env.client,
      {
        address: env.address,
        namespace: env.namespace ?? TEST_NAMESPACE,
      },
      buildStartRequest(input),
    );
  }

  it("starts on agent-orchestration with trusted workflowId and ExecutionScopeKey", async () => {
    const request = {
      repositoryKey: "integ-repo-a",
      taskKey: "integ-task-a",
      requestCorrelationId: "11111111-1111-4111-8111-111111111111",
    };
    const started = await startRun(request);
    const expectedWorkflowId = buildWorkflowId(
      request.repositoryKey,
      request.taskKey,
    );
    const expectedScope = deriveExecutionScopeKey({
      namespace: env.namespace ?? TEST_NAMESPACE,
      workflowId: expectedWorkflowId,
      requestCorrelationId: request.requestCorrelationId,
    });

    assert.equal(started.workflowId, expectedWorkflowId);
    assert.equal(started.workflowId, "lewo:v1:integ-repo-a:integ-task-a");
    assert.equal(started.taskQueue, TASK_QUEUES.orchestration);
    assert.equal(started.executionScopeKey, expectedScope);

    const handle = env.client.workflow.getHandle(started.workflowId);
    const result = await handle.result();
    assert.equal(result.outcome, "ready_for_commit");
  });

  it("orchestration Worker remains Workflow-only", () => {
    const options = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: TEST_NAMESPACE,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    assert.equal(options.activities, undefined);
  });
});
