import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { Worker } from "@temporalio/worker";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { startRunTaskWorkflow } from "../../src/client/start.js";
import {
  getArtifactRefs,
  getAttemptSummary,
  getCurrentStage,
  getRunStatus,
  requestCancellation,
} from "../../src/workflows/definitions.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import { assertOrchestrationWorkerIsWorkflowOnly } from "../../src/workers/orchestration-worker-options.js";
import { buildOrchestrationWorkerOptions } from "../../src/workers/orchestration-worker-options.js";
import { buildStartRequest } from "../helpers/run-task-test-input.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import { orchestrationWorkflowsPath } from "../helpers/package-paths.js";
import {
  createTa011FakeActivities,
  type PipelineScenario,
} from "../helpers/ta011-fake-pipeline.js";

async function runScenario(input: {
  env: TestWorkflowEnvironment;
  scenario: PipelineScenario;
  cancelAfterMs?: number;
  onStarted?: (
    handle: Awaited<
      ReturnType<TestWorkflowEnvironment["client"]["workflow"]["getHandle"]>
    >,
    fakes: ReturnType<typeof createTa011FakeActivities>,
  ) => Promise<void>;
}) {
  const fakes = createTa011FakeActivities(input.scenario);
  const namespace = input.env.namespace ?? TEST_NAMESPACE;

  const orchOptions = buildOrchestrationWorkerOptions({
    connection: input.env.nativeConnection,
    namespace,
    workflowsPath: orchestrationWorkflowsPath(),
  });
  assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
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
        taskKey: `task-${input.scenario.replace(/_/g, "-")}`.slice(0, 64),
        requestCorrelationId: cryptoRandomUuid(input.scenario),
      }),
    );

    const handle = input.env.client.workflow.getHandle(started.workflowId);

    if (input.cancelAfterMs !== undefined) {
      setTimeout(() => {
        void handle.signal(requestCancellation);
      }, input.cancelAfterMs);
    }

    if (input.onStarted !== undefined) {
      await input.onStarted(handle, fakes);
    }

    const result = await handle.result();
    const status = await handle.query(getRunStatus);
    const stage = await handle.query(getCurrentStage);
    const attempts = await handle.query(getAttemptSummary);
    const artifacts = await handle.query(getArtifactRefs);
    return {
      result,
      counters: fakes.counters,
      stage,
      attempts,
      status,
      artifacts,
      fakes,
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

const SCENARIO_CORRELATION: Record<PipelineScenario, string> = {
  happy: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
  one_changes_required: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2",
  failed_domain_then_accept: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3",
  three_corrections_then_limit: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa4",
  executor_invalid_then_valid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa5",
  executor_invalid_twice: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa6",
  reviewer_invalid_then_valid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa7",
  reviewer_invalid_twice: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa8",
  blocked_impl_impossible_accepted: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa9",
  cancel_during_executor: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0a",
  cancel_during_validation: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0b",
  executor_external_block: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0c",
  validation_external_block: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0d",
  infra_retry_then_success: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0e",
  live_queries_during_validation: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa0f",
  cleanup_fails_after_ready: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa10",
  cleanup_fails_after_cancel: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa11",
  cancellation_auth_cleanup_fails: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa12",
  pause_during_executor: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa13",
  impl_report_rejected: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaa14",
};

function cryptoRandomUuid(scenario: PipelineScenario): string {
  return SCENARIO_CORRELATION[scenario];
}

describe("TA011 RunTaskWorkflow full pipeline integration", () => {
  let env: TestWorkflowEnvironment;

  before(async () => {
    env = await createOrchestrationTestEnv();
  });

  after(async () => {
    await env.teardown();
  });

  it("happy path → ReadyForCommit", async () => {
    const { result, counters, status, stage, attempts } = await runScenario({
      env,
      scenario: "happy",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.executorSpawns, 1);
    assert.equal(counters.correctionSpawns, 0);
    assert.equal(counters.cleanupCalls, 1);
    assert.equal(counters.cancellationAuthCleanupCalls, 0);
    assert.equal(counters.snapshotPrepares, 1);
    assert.equal(status.outcome, "ready_for_commit");
    assert.equal(status.open, false);
    assert.equal(stage, "READY_FOR_COMMIT");
    assert.equal(attempts.correctionAttempts, 0);
  });

  it("one changes_required → correction → accepted", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "one_changes_required",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.correctionSpawns, 1);
    assert.equal(counters.snapshotPrepares, 2);
    if (result.outcome === "ready_for_commit") {
      assert.equal(result.attempts, 1);
      assert.equal(result.review.logicalReviewAttempt, 1);
    }
  });

  it("failed_domain skips implementation assemble for failed iteration", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "failed_domain_then_accept",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.correctionSpawns, 1);
    assert.equal(counters.assembleCalls, 1);
  });

  it("fourth correction trigger → CorrectionLimitBlocked, no fourth spawn", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "three_corrections_then_limit",
    });
    assert.equal(result.outcome, "blocked");
    if (result.outcome === "blocked") {
      assert.equal(result.kind, "correction_limit");
      assert.equal(result.attempts, 3);
      assert.equal(result.workflowBlockCode, "correction_limit_exceeded");
    }
    assert.equal(counters.correctionSpawns, 3);
  });

  it("executor invalid render then valid does not increment correction", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "executor_invalid_then_valid",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.executorSpawns, 2);
    assert.equal(counters.correctionSpawns, 0);
    if (result.outcome === "ready_for_commit") {
      assert.equal(result.attempts, 0);
    }
  });

  it("executor invalid twice → execution_draft_invalid", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "executor_invalid_twice",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.workflowFailureCode, "execution_draft_invalid");
    }
    assert.equal(counters.executorSpawns, 2);
    assert.equal(counters.correctionSpawns, 0);
  });

  it("reviewer invalid then valid keeps same snapshot", async () => {
    const { result, counters, fakes } = await runScenario({
      env,
      scenario: "reviewer_invalid_then_valid",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.snapshotPrepares, 1);
    assert.ok(fakes.getLastSnapshot());
    if (result.outcome === "ready_for_commit") {
      assert.equal(result.review.renderAttempt, 1);
      assert.equal(result.review.logicalReviewAttempt, 0);
      assert.equal(
        result.review.reviewedSnapshotId,
        fakes.getLastSnapshot()!.authorization.snapshotId,
      );
    }
  });

  it("reviewer invalid twice → review_result_invalid", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "reviewer_invalid_twice",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.workflowFailureCode, "review_result_invalid");
    }
    assert.equal(counters.snapshotPrepares, 1);
    assert.equal(counters.correctionSpawns, 0);
  });

  it("blocked implementation + impossible accepted review never ReadyForCommit", async () => {
    const { result } = await runScenario({
      env,
      scenario: "blocked_impl_impossible_accepted",
    });
    assert.notEqual(result.outcome, "ready_for_commit");
    assert.equal(result.outcome, "failed");
  });

  it("cancellation during executor cleans up and is not ready", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "cancel_during_executor",
      cancelAfterMs: 200,
    });
    assert.equal(result.outcome, "cancelled");
    assert.equal(counters.cleanupCalls, 1);
    assert.equal(counters.cancellationAuthCleanupCalls, 1);
  });

  it("cancellation during validation → CancelledResult + cleanup", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "cancel_during_validation",
      cancelAfterMs: 300,
    });
    assert.equal(result.outcome, "cancelled");
    assert.equal(counters.cleanupCalls, 1);
    assert.equal(counters.cancellationAuthCleanupCalls, 1);
    assert.equal(counters.validationCalls, 1);
  });

  it("executor external block measures revision before blocked assemble → ExternalBlocked", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "executor_external_block",
    });
    assert.equal(result.outcome, "blocked");
    if (result.outcome === "blocked") {
      assert.equal(result.kind, "external");
      assert.deepEqual(result.externalBlockCodes, ["external_prerequisite"]);
      assert.equal(result.implementation.source.kind, "executor_blocked");
    }
    // Trusted workspace revision measurement occurs before blocked assembly.
    assert.equal(counters.measureCalls, 1);
    assert.equal(counters.assembleCalls, 1);
    assert.equal(counters.snapshotPrepares, 1);
    assert.equal(counters.validationCalls, 0);
  });

  it("validation external block → full blocked provenance → ExternalBlocked", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "validation_external_block",
    });
    assert.equal(result.outcome, "blocked");
    if (result.outcome === "blocked") {
      assert.equal(result.kind, "external");
      assert.equal(result.implementation.status, "blocked");
      assert.equal(result.review.verdict, "blocked");
      assert.equal(result.implementation.source.kind, "validation");
      if (result.implementation.source.kind === "validation") {
        assert.equal(result.implementation.source.validationKind, "blocked_external");
      }
    }
    assert.equal(counters.validationCalls, 1);
    assert.equal(counters.assembleCalls, 1);
    assert.equal(counters.snapshotPrepares, 1);
    assert.equal(counters.measureCalls, 0);
  });

  it("retryable Activity failure then success does not move logical/correction/render counters", async () => {
    const { result, counters, attempts } = await runScenario({
      env,
      scenario: "infra_retry_then_success",
    });
    assert.equal(result.outcome, "ready_for_commit");
    // First attempt throws retryable; Temporal retries → second physical call.
    assert.equal(counters.validationCalls, 2);
    assert.equal(counters.correctionSpawns, 0);
    assert.equal(attempts.correctionAttempts, 0);
    assert.equal(attempts.logicalImplementationAttempt, 0);
    assert.equal(attempts.renderAttempt, 0);
    if (result.outcome === "ready_for_commit") {
      assert.equal(result.attempts, 0);
    }
  });

  it("live queries while Workflow open assert stage/counters/artifact refs", async () => {
    let liveStatus: Awaited<ReturnType<typeof runScenario>>["status"] | undefined;
    let liveStage: Awaited<ReturnType<typeof runScenario>>["stage"] | undefined;
    let liveAttempts: Awaited<ReturnType<typeof runScenario>>["attempts"] | undefined;
    let liveArtifacts: Awaited<ReturnType<typeof runScenario>>["artifacts"] | undefined;

    const { result, status, stage, attempts, artifacts } = await runScenario({
      env,
      scenario: "live_queries_during_validation",
      onStarted: async (handle, fakes) => {
        await fakes.control.waitUntilPaused();
        liveStatus = await handle.query(getRunStatus);
        liveStage = await handle.query(getCurrentStage);
        liveAttempts = await handle.query(getAttemptSummary);
        liveArtifacts = await handle.query(getArtifactRefs);
        fakes.control.releasePause();
      },
    });

    assert.ok(liveStatus);
    assert.equal(liveStatus.open, true);
    assert.equal(liveStatus.outcome, null);
    assert.equal(liveStage, "VALIDATION_RUNNING");
    assert.equal(liveAttempts!.correctionAttempts, 0);
    assert.equal(liveAttempts!.logicalImplementationAttempt, 0);
    assert.ok(Array.isArray(liveArtifacts));
    assert.ok(liveArtifacts!.length >= 1);

    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(status.outcome, "ready_for_commit");
    assert.equal(status.open, false);
    assert.equal(stage, "READY_FOR_COMMIT");
    assert.equal(attempts.correctionAttempts, 0);
    assert.ok(artifacts.length >= 1);
  });

  it("happy pipeline + cleanup failure still returns exact ReadyForCommit", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "cleanup_fails_after_ready",
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(counters.cleanupCalls, 1);
    if (result.outcome === "ready_for_commit") {
      assert.equal(result.attempts, 0);
      assert.equal(result.review.verdict, "accepted");
    }
  });

  it("cancellation + cleanup failure still returns exact CancelledResult", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "cleanup_fails_after_cancel",
      cancelAfterMs: 200,
    });
    assert.equal(result.outcome, "cancelled");
    if (result.outcome === "cancelled") {
      assert.deepEqual(result, {
        outcome: "cancelled",
        executionScopeKey: result.executionScopeKey,
        taskKey: "task-cleanup-fails-after-cancel",
        requestCorrelationId: SCENARIO_CORRELATION.cleanup_fails_after_cancel,
        attempts: 0,
      });
    }
    assert.equal(counters.cleanupCalls, 1);
    // Workspace cleanup failure must not skip cancellation-auth cleanup.
    assert.equal(counters.cancellationAuthCleanupCalls, 1);
  });

  it("cancellation auth cleanup failure still returns exact CancelledResult", async () => {
    const { result, counters } = await runScenario({
      env,
      scenario: "cancellation_auth_cleanup_fails",
      cancelAfterMs: 200,
    });
    assert.equal(result.outcome, "cancelled");
    if (result.outcome === "cancelled") {
      assert.deepEqual(result, {
        outcome: "cancelled",
        executionScopeKey: result.executionScopeKey,
        taskKey: "task-cancellation-auth-cleanup-fails",
        requestCorrelationId:
          SCENARIO_CORRELATION.cancellation_auth_cleanup_fails,
        attempts: 0,
      });
    }
    assert.equal(counters.cleanupCalls, 1);
    assert.equal(counters.cancellationAuthCleanupCalls, 1);
  });

  it("orchestration worker remains Workflow-only", () => {
    const options = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: TEST_NAMESPACE,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    assert.equal(options.activities, undefined);
  });
});
