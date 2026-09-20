import {
  AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES,
  authorizeRerun,
  isAuthorizeRerunRejectionError,
} from "../../src/client/authorize-rerun.js";
import { requestRunTaskCancellation } from "../../src/client/cancel.js";
import { loadAuthorizedRerunBaseAuthority } from "../../src/client/rerun-base-authority.js";
import {
  ORDINARY_WORKFLOW_START_ID_POLICIES,
  startRunTaskWorkflow,
} from "../../src/client/start.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../../src/contracts/enums.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import { createTa011FakeActivities } from "../helpers/ta011-fake-pipeline.js";
import { makeGitRepo } from "../helpers/ta007-fixtures.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { Worker } from "@temporalio/worker";
import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";

describe("TA014 authorizeRerun against Temporal", () => {
  let env: TestWorkflowEnvironment;
  let orchWorker: Worker;
  let activityWorkers: Worker[];
  let runs: Promise<void>[];
  let repoRoot: string;
  let headCommit: string;

  before(async () => {
    const repo = makeGitRepo();
    repoRoot = repo.repoRoot;
    headCommit = repo.headCommit;

    env = await createOrchestrationTestEnv();
    const namespace = env.namespace ?? TEST_NAMESPACE;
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

  function config() {
    return {
      address: env.address,
      namespace: env.namespace ?? TEST_NAMESPACE,
    };
  }

  function baseAuthority() {
    return loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
  }

  it("A: ordinary start still rejects reuse after closed execution (REJECT_DUPLICATE)", async () => {
    assert.deepEqual(ORDINARY_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });
    const request = buildStartRequest({
      repositoryKey: "demo-repo",
      taskKey: "ta014-ordinary-closed",
      requestCorrelationId: "11111111-1111-4111-8111-111111111111",
      baseRevision: headCommit,
    });
    const first = await startRunTaskWorkflow(env.client, config(), request);
    await requestRunTaskCancellation(env.client, first.workflowId);

    await assert.rejects(
      () =>
        startRunTaskWorkflow(
          env.client,
          config(),
          buildStartRequest({
            ...request,
            requestCorrelationId: "22222222-2222-4222-8222-222222222222",
            baseRevision: headCommit,
          }),
        ),
      (error: unknown) => {
        if (!(error instanceof Error)) {
          return false;
        }
        return (
          error.message.includes("ordinary workflow:start rejected") ||
          error instanceof WorkflowExecutionAlreadyStartedError ||
          error.message.includes("already started")
        );
      },
    );
  });

  it("B/E/G/H: authorizeRerun after closed prior → same workflowId, new run/scope/correlation, tip base, audit", async () => {
    assert.deepEqual(AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "ALLOW_DUPLICATE",
    });

    const request = buildStartRequest({
      repositoryKey: "demo-repo",
      taskKey: "ta014-rerun-happy",
      requestCorrelationId: "33333333-3333-4333-8333-333333333333",
      baseRevision: headCommit,
    });
    const first = await startRunTaskWorkflow(env.client, config(), request);
    await requestRunTaskCancellation(env.client, first.workflowId);

    const rerun = await authorizeRerun(
      env.client,
      config(),
      {
        repositoryKey: "demo-repo",
        taskKey: "ta014-rerun-happy",
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
      {
        baseAuthority: baseAuthority(),
        generateRequestCorrelationId: () =>
          "44444444-4444-4444-8444-444444444444",
      },
    );

    assert.equal(rerun.workflowId, first.workflowId);
    assert.notEqual(rerun.runId, first.runId);
    assert.notEqual(
      rerun.requestCorrelationId,
      request.requestCorrelationId,
    );
    assert.notEqual(rerun.executionScopeKey, first.executionScopeKey);
    assert.equal(rerun.baseRevision, headCommit);

    const expectedScope = deriveExecutionScopeKey({
      namespace: config().namespace,
      workflowId: rerun.workflowId,
      requestCorrelationId: rerun.requestCorrelationId,
    });
    assert.equal(rerun.executionScopeKey, expectedScope);

    assert.equal(rerun.audit.action, "authorizeRerun");
    assert.equal(rerun.audit.previousRunId, first.runId);
    assert.equal(rerun.audit.newRunId, rerun.runId);
    assert.equal(rerun.audit.baseRevision, headCommit);
    assert.equal(rerun.audit.configuredTargetRef, "refs/heads/main");
    // Observational Run IDs must not equal ExecutionScopeKey (not domain authority).
    assert.notEqual(rerun.audit.newRunId, rerun.executionScopeKey);
    assert.notEqual(rerun.audit.previousRunId, rerun.executionScopeKey);

    await requestRunTaskCancellation(env.client, rerun.workflowId);
  });

  it("C: authorizeRerun while open rejects without second execution", async () => {
    const request = buildStartRequest({
      repositoryKey: "demo-repo",
      taskKey: "ta014-rerun-open",
      requestCorrelationId: "55555555-5555-4555-8555-555555555555",
      baseRevision: headCommit,
    });
    const first = await startRunTaskWorkflow(env.client, config(), request);

    await assert.rejects(
      () =>
        authorizeRerun(
          env.client,
          config(),
          {
            repositoryKey: "demo-repo",
            taskKey: "ta014-rerun-open",
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: "1.0.0",
          },
          { baseAuthority: baseAuthority() },
        ),
      (error: unknown) =>
        isAuthorizeRerunRejectionError(error) &&
        error.code === "execution_open",
    );

    const desc = await env.client.workflow.getHandle(first.workflowId).describe();
    assert.equal(desc.status.name, "RUNNING");
    assert.equal(desc.runId, first.runId);

    await requestRunTaskCancellation(env.client, first.workflowId);
  });

  it("F: second authorizeRerun while first rerun still open conflicts", async () => {
    const request = buildStartRequest({
      repositoryKey: "demo-repo",
      taskKey: "ta014-double-rerun",
      requestCorrelationId: "66666666-6666-4666-8666-666666666666",
      baseRevision: headCommit,
    });
    const first = await startRunTaskWorkflow(env.client, config(), request);
    await requestRunTaskCancellation(env.client, first.workflowId);

    const rerun = await authorizeRerun(
      env.client,
      config(),
      {
        repositoryKey: "demo-repo",
        taskKey: "ta014-double-rerun",
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: "1.0.0",
      },
      {
        baseAuthority: baseAuthority(),
        generateRequestCorrelationId: () =>
          "77777777-7777-4777-8777-777777777777",
      },
    );

    await assert.rejects(
      () =>
        authorizeRerun(
          env.client,
          config(),
          {
            repositoryKey: "demo-repo",
            taskKey: "ta014-double-rerun",
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: "1.0.0",
          },
          {
            baseAuthority: baseAuthority(),
            generateRequestCorrelationId: () =>
              "88888888-8888-4888-8888-888888888888",
          },
        ),
      (error: unknown) =>
        isAuthorizeRerunRejectionError(error) &&
        error.code === "execution_open",
    );

    await requestRunTaskCancellation(env.client, rerun.workflowId);
  });
});
