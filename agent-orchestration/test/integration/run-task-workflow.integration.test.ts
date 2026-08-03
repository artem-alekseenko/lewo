import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import type { Worker } from "@temporalio/worker";
import { requestRunTaskCancellation } from "../../src/client/cancel.js";
import { queryRunTaskWorkflow } from "../../src/client/query.js";
import {
  startRunTaskWorkflow,
  type StartWorkflowResponse,
} from "../../src/client/start.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import {
  createOrchestrationTestEnv,
  createOrchestrationTestWorker,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";

describe("RunTaskWorkflow integration (TA004 stub boundary)", () => {
  let env: TestWorkflowEnvironment;
  let worker: Worker;
  let workerRun: Promise<void>;

  before(async () => {
    env = await createOrchestrationTestEnv();
    worker = await createOrchestrationTestWorker(env);
    workerRun = worker.run();
  });

  after(async () => {
    worker.shutdown();
    await workerRun;
    await env.teardown();
  });

  async function startStub(input: {
    repositoryKey: string;
    taskKey: string;
    requestCorrelationId: string;
  }): Promise<StartWorkflowResponse> {
    return startRunTaskWorkflow(env.client, {
      address: env.address,
      namespace: env.namespace ?? TEST_NAMESPACE,
    }, buildStartRequest(input));
  }

  it("starts on agent-orchestration with trusted workflowId and ExecutionScopeKey", async () => {
    const request = {
      repositoryKey: "integ-repo-a",
      taskKey: "integ-task-a",
      requestCorrelationId: "11111111-1111-4111-8111-111111111111",
    };
    const started = await startStub(request);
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

    const status = await queryRunTaskWorkflow(
      env.client,
      started.workflowId,
      "getRunStatus",
    );
    const stage = await queryRunTaskWorkflow(
      env.client,
      started.workflowId,
      "getCurrentStage",
    );
    const artifacts = await queryRunTaskWorkflow(
      env.client,
      started.workflowId,
      "getArtifactRefs",
    );
    const attempts = await queryRunTaskWorkflow(
      env.client,
      started.workflowId,
      "getAttemptSummary",
    );

    assert.deepEqual(status, {
      open: true,
      stage: "STARTED",
      outcome: null,
    });
    assert.equal(stage, "STARTED");
    assert.deepEqual(artifacts, []);
    assert.deepEqual(attempts, {
      logicalImplementationAttempt: 0,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      correctionAttempts: 0,
    });

    const cancelled = await requestRunTaskCancellation(
      env.client,
      started.workflowId,
    );
    assert.equal(cancelled.outcome, "cancelled");
    assert.equal(cancelled.taskKey, request.taskKey);
    assert.equal(
      cancelled.requestCorrelationId,
      request.requestCorrelationId,
    );
    assert.equal(cancelled.executionScopeKey, expectedScope);
    assert.equal(cancelled.attempts, 0);
  });

  it("derives ExecutionScopeKey from Temporal context, not caller input", async () => {
    const request = {
      repositoryKey: "integ-repo-scope",
      taskKey: "integ-task-scope",
      requestCorrelationId: "22222222-2222-4222-8222-222222222222",
    };
    const started = await startStub(request);
    const fromClient = deriveExecutionScopeKey({
      namespace: env.namespace ?? TEST_NAMESPACE,
      workflowId: started.workflowId,
      requestCorrelationId: request.requestCorrelationId,
    });
    assert.equal(started.executionScopeKey, fromClient);

    const cancelled = await requestRunTaskCancellation(
      env.client,
      started.workflowId,
    );
    assert.equal(cancelled.executionScopeKey, fromClient);
    assert.notEqual(
      cancelled.executionScopeKey,
      request.requestCorrelationId,
    );
  });

  it("requestCancellation yields typed CancelledResult with zero attempts", async () => {
    const request = {
      repositoryKey: "integ-repo-cancel",
      taskKey: "integ-task-cancel",
      requestCorrelationId: "33333333-3333-4333-8333-333333333333",
    };
    const started = await startStub(request);
    const result = await requestRunTaskCancellation(
      env.client,
      started.workflowId,
    );
    assert.deepEqual(result, {
      outcome: "cancelled",
      executionScopeKey: started.executionScopeKey,
      taskKey: request.taskKey,
      requestCorrelationId: request.requestCorrelationId,
      attempts: 0,
    });
  });

  it("native Temporal cancellation resolves through typed CancelledResult", async () => {
    const request = {
      repositoryKey: "integ-repo-native-cancel",
      taskKey: "integ-task-native-cancel",
      requestCorrelationId: "44444444-4444-4444-8444-444444444444",
    };
    const started = await startStub(request);
    const handle = env.client.workflow.getHandle(started.workflowId);
    await handle.cancel();
    const result = await handle.result();
    assert.equal(result.outcome, "cancelled");
    assert.equal(result.taskKey, request.taskKey);
    assert.equal(result.requestCorrelationId, request.requestCorrelationId);
    assert.equal(result.executionScopeKey, started.executionScopeKey);
    assert.equal(result.attempts, 0);
  });
});
