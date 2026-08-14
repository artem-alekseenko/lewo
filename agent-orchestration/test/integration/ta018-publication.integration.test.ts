/**
 * TA018 RemotePublicationWorkflow integration coverage.
 *
 * Uses local bare Git remotes + deterministic fake GitHub HTTP — no Internet.
 * Client gate tests seed real Temporal executions via a test-only harness.
 *
 * Provenance fixtures:
 * - `DevelopmentRunWorkflow` stub (harness) — Temporal Workflow Type matches
 *   production; used for positive Client gate + result-semantics matrix.
 *   Not production DevelopmentRun behavioral evidence.
 * - `Ta018SeedDevelopmentRunResultWorkflow` — wrong Workflow Type under a
 *   DevelopmentRun-shaped ID; mandatory security regression.
 */

import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { Worker } from "@temporalio/worker";
import type { TestWorkflowEnvironment } from "@temporalio/testing";
import { ORDINARY_WORKFLOW_START_ID_POLICIES } from "../../src/client/start.js";
import { DEVELOPMENT_RUN_WORKFLOW_NAME } from "../../src/client/start-development-run.js";
import {
  REMOTE_PUBLICATION_WORKFLOW_NAME,
  startRemotePublicationWorkflow,
} from "../../src/client/start-publication.js";
import { createPublicationActivities } from "../../src/publication/activities.js";
import { decodeRemotePublicationResult } from "../../src/decode/publication.js";
import { buildRemotePublicationWorkflowId } from "../../src/pure/publication-workflow-id.js";
import { TASK_QUEUES } from "../../src/runtime/task-queues.js";
import {
  assertPublisherWorkerIsActivityOnly,
  buildPublisherWorkerOptions,
} from "../../src/workers/publisher-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../../src/workers/orchestration-worker-options.js";
import {
  createOrchestrationTestEnv,
  TEST_NAMESPACE,
} from "../helpers/temporal-integration.js";
import {
  orchestrationWorkflowsPath,
  ta018HarnessWorkflowsPath,
} from "../helpers/package-paths.js";
import {
  buildCompletedDevelopmentRunResult,
  buildDevelopmentRunIdentityFields,
  makePublicationService,
  preparePublicationRepos,
  readRemoteRef,
  startFakeGithubServer,
  TA018_GITHUB_TOKEN_SENTINEL,
  TA018_PLAN_DIGEST,
  TA018_REMOTE_REF,
  TA018_REPO_KEY,
  TA018_SOURCE_WORKFLOW_ID,
  TA018_SSH_KEY_SENTINEL,
} from "../helpers/ta018-fixtures.js";
import { prepareReadyForCommitFixture } from "../helpers/ta012-fixtures.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import {
  buildCancelledResult,
  buildCorrectionLimitBlockedResult,
} from "../../src/pure/terminal-results.js";
import {
  buildDevelopmentRunBlockedResult,
  buildDevelopmentRunCancelledAfterCommitResult,
  buildDevelopmentRunCancelledResult,
  buildDevelopmentRunSupervisorFailedResult,
  buildReadyForExplicitCommitResult,
} from "../../src/pure/development-run-terminal.js";
import type { DevelopmentRunAuthorityIdentity } from "../../src/contracts/development-run.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../../src/contracts/digests.js";
import { buildDevelopmentRunWorkflowId } from "../../src/pure/development-run-workflow-id.js";

/** Untrusted queue for wrong-type / wrong-queue provenance probes. */
const TA018_SEED_QUEUE = "ta018-source-seed";

function canonicalSourceIdForDigest(planDigestHex: string): {
  planDigest: TaskPlanDigest;
  workflowId: string;
} {
  const planDigest =
    `sha256:${planDigestHex}` as TaskPlanDigest;
  return {
    planDigest,
    workflowId: buildDevelopmentRunWorkflowId(TA018_REPO_KEY, planDigest),
  };
}

describe("TA018 remote publication integration", () => {
  let env: TestWorkflowEnvironment;
  let priorPublicationMode: string | undefined;

  before(async () => {
    env = await createOrchestrationTestEnv();
    priorPublicationMode = process.env.LEWO_PUBLICATION_MODE;
    process.env.LEWO_PUBLICATION_MODE = "push";
  });

  after(async () => {
    if (priorPublicationMode === undefined) {
      delete process.env.LEWO_PUBLICATION_MODE;
    } else {
      process.env.LEWO_PUBLICATION_MODE = priorPublicationMode;
    }
    await env?.teardown();
  });

  async function withPublicationWorkers<T>(
    service: ReturnType<typeof makePublicationService>,
    fn: () => Promise<T>,
  ): Promise<T> {
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const orchOptions = buildOrchestrationWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      workflowsPath: orchestrationWorkflowsPath(),
    });
    assertOrchestrationWorkerIsWorkflowOnly(orchOptions);
    const orchWorker = await Worker.create(orchOptions);

    const pubOptions = buildPublisherWorkerOptions({
      connection: env.nativeConnection,
      namespace,
      activities: createPublicationActivities(service),
    });
    assertPublisherWorkerIsActivityOnly(pubOptions);
    const pubWorker = await Worker.create(pubOptions);

    const runs = [orchWorker.run(), pubWorker.run()];
    try {
      return await fn();
    } finally {
      orchWorker.shutdown();
      pubWorker.shutdown();
      await Promise.allSettled(runs.map((r) => r.catch(() => undefined)));
    }
  }

  async function withSeedWorker<T>(
    taskQueue: string,
    fn: () => Promise<T>,
  ): Promise<T> {
    const namespace = env.namespace ?? TEST_NAMESPACE;
    const seedWorker = await Worker.create({
      connection: env.nativeConnection,
      namespace,
      taskQueue,
      workflowsPath: ta018HarnessWorkflowsPath(),
    });
    const run = seedWorker.run();
    try {
      return await fn();
    } finally {
      seedWorker.shutdown();
      await run.catch(() => undefined);
    }
  }

  /** Wrong Temporal Workflow Type — security regression fixture. */
  async function seedWrongTypeSource(
    workflowId: string,
    result: unknown,
    taskQueue: string = TA018_SEED_QUEUE,
  ): Promise<{ runId: string }> {
    const handle = await env.client.workflow.start(
      "Ta018SeedDevelopmentRunResultWorkflow",
      {
        taskQueue,
        workflowId,
        args: [result],
        ...ORDINARY_WORKFLOW_START_ID_POLICIES,
      },
    );
    await handle.result();
    return { runId: handle.firstExecutionRunId };
  }

  /**
   * Provenance-correct seed: Temporal Workflow Type is DevelopmentRunWorkflow.
   * Test-only stub — not production campaign behavioral evidence.
   */
  async function seedProvenanceSource(
    workflowId: string,
    result: unknown,
    taskQueue: string = TASK_QUEUES.orchestration,
  ): Promise<{ runId: string }> {
    const handle = await env.client.workflow.start(
      DEVELOPMENT_RUN_WORKFLOW_NAME,
      {
        taskQueue,
        workflowId,
        args: [result],
        ...ORDINARY_WORKFLOW_START_ID_POLICIES,
      },
    );
    await handle.result();
    return { runId: handle.firstExecutionRunId };
  }

  async function countPublicationWorkflows(): Promise<number> {
    let count = 0;
    const pager = env.client.workflow.list({
      query: `WorkflowId STARTS_WITH "lewo:publication:"`,
    });
    for await (const _ of pager) {
      count += 1;
    }
    return count;
  }

  it("push mode publishes exact revision; history excludes secret sentinels", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });

    await withPublicationWorkers(service, async () => {
      const workflowId = buildRemotePublicationWorkflowId({
        sourceRepositoryKey: TA018_REPO_KEY,
        planDigest: TA018_PLAN_DIGEST,
        publicationRevision: fixture.publicationRevision,
        publicationMode: "push",
      });
      const handle = await env.client.workflow.start(
        REMOTE_PUBLICATION_WORKFLOW_NAME,
        {
          taskQueue: TASK_QUEUES.orchestration,
          workflowId,
          args: [
            {
              sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
              developmentRunResult: completed,
              publicationMode: "push",
            },
          ],
          ...ORDINARY_WORKFLOW_START_ID_POLICIES,
        },
      );
      const raw = await handle.result();
      const result = decodeRemotePublicationResult(raw);
      assert.equal(result.outcome, "published");
      if (result.outcome === "published") {
        assert.equal(result.publicationRevision, fixture.publicationRevision);
        assert.equal(result.pushDisposition, "created");
      }
      assert.equal(
        readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
        fixture.publicationRevision,
      );

      const history = await handle.fetchHistory();
      const encoded = JSON.stringify(history);
      assert.equal(encoded.includes(TA018_SSH_KEY_SENTINEL), false);
      assert.equal(encoded.includes(TA018_GITHUB_TOKEN_SENTINEL), false);
      assert.equal(encoded.includes(fixture.sshPrivateKeyPath), false);
      assert.equal(JSON.stringify(result).includes(TA018_SSH_KEY_SENTINEL), false);
    });
  });

  it("github_pr mode creates PR after push; duplicate start fails closed", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });

      await withPublicationWorkers(service, async () => {
        const workflowId = buildRemotePublicationWorkflowId({
          sourceRepositoryKey: TA018_REPO_KEY,
          planDigest: TA018_PLAN_DIGEST,
          publicationRevision: fixture.publicationRevision,
          publicationMode: "github_pr",
        });
        const handle = await env.client.workflow.start(
          REMOTE_PUBLICATION_WORKFLOW_NAME,
          {
            taskQueue: TASK_QUEUES.orchestration,
            workflowId,
            args: [
              {
                sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
                developmentRunResult: completed,
                publicationMode: "github_pr",
              },
            ],
            ...ORDINARY_WORKFLOW_START_ID_POLICIES,
          },
        );
        const result = decodeRemotePublicationResult(await handle.result());
        assert.equal(result.outcome, "published");
        if (result.outcome === "published") {
          assert.equal(result.pullRequest?.disposition, "created");
          assert.equal(result.pullRequest?.provider, "github");
        }
        assert.equal(github.createCalls, 1);

        await assert.rejects(
          () =>
            env.client.workflow.start(REMOTE_PUBLICATION_WORKFLOW_NAME, {
              taskQueue: TASK_QUEUES.orchestration,
              workflowId,
              args: [
                {
                  sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
                  developmentRunResult: completed,
                  publicationMode: "github_pr",
                },
              ],
              ...ORDINARY_WORKFLOW_START_ID_POLICIES,
            }),
        );
      });
    } finally {
      await github.close();
    }
  });

  describe("trusted Client source gate", () => {
    const temporalConfig = () => ({
      address: env.address ?? "127.0.0.1:0",
      namespace: env.namespace ?? TEST_NAMESPACE,
    });

    function authorityIdentity(
      revision = "a".repeat(40),
    ): DevelopmentRunAuthorityIdentity {
      const fields = buildDevelopmentRunIdentityFields({
        publicationRevision: revision,
      });
      return {
        planDigest: fields.planDigest,
        sourceRepositoryKey: fields.sourceRepositoryKey,
        planSourceRevision: fields.planSourceRevision,
        sourcePlanLocator: fields.sourcePlanLocator,
        executionBaseRevision: fields.executionBaseRevision,
        taskKey: fields.taskKey,
        definitionDigest: fields.definitionDigest,
        sourceRunTaskWorkflowId: fields.sourceRunTaskWorkflowId,
        sourceRunTaskFirstExecutionRunId:
          fields.sourceRunTaskFirstExecutionRunId,
      };
    }

    it("closed completed DevelopmentRunWorkflow on orchestration queue allows publication", async () => {
      const fixture = preparePublicationRepos({ seedRemote: "absent" });
      const service = makePublicationService({ fixture });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });

      let seededRunId: string;
      await withSeedWorker(TASK_QUEUES.orchestration, async () => {
        seededRunId = (await seedProvenanceSource(
          TA018_SOURCE_WORKFLOW_ID,
          completed,
          TASK_QUEUES.orchestration,
        )).runId;
      });

      const desc = await env.client.workflow
        .getHandle(TA018_SOURCE_WORKFLOW_ID)
        .describe();
      assert.equal(desc.type, DEVELOPMENT_RUN_WORKFLOW_NAME);
      assert.equal(desc.taskQueue, TASK_QUEUES.orchestration);
      assert.equal(desc.runId, seededRunId!);

      await withPublicationWorkers(service, async () => {
        const before = await countPublicationWorkflows();
        const response = await startRemotePublicationWorkflow(
          env.client,
          temporalConfig(),
          { sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID },
        );
        assert.equal(response.publicationRevision, fixture.publicationRevision);
        assert.equal(
          response.publicationRevision,
          completed.executionBaseRevision,
        );
        assert.equal(
          completed.executionBaseRevision,
          completed.completed[0]!.committedRevision,
        );
        const raw = await env.client.workflow
          .getHandle(response.workflowId)
          .result();
        const result = decodeRemotePublicationResult(raw);
        assert.equal(result.outcome, "published");
        assert.equal(await countPublicationWorkflows(), before + 1);

        // Exact closed Run binding: publication source remains the described run.
        const afterDesc = await env.client.workflow
          .getHandle(TA018_SOURCE_WORKFLOW_ID, seededRunId!)
          .describe();
        assert.equal(afterDesc.runId, seededRunId!);
        assert.equal(afterDesc.type, DEVELOPMENT_RUN_WORKFLOW_NAME);
      });
    });

    it("security: Ta018Seed under canonical ID + completed payload is rejected", async () => {
      const { planDigest, workflowId } = canonicalSourceIdForDigest(
        "11".repeat(32),
      );
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "d".repeat(40),
        planDigest,
      });
      await withSeedWorker(TASK_QUEUES.orchestration, async () => {
        await seedWrongTypeSource(
          workflowId,
          completed,
          TASK_QUEUES.orchestration,
        );
        const desc = await env.client.workflow
          .getHandle(workflowId)
          .describe();
        assert.equal(desc.type, "Ta018SeedDevelopmentRunResultWorkflow");
        assert.notEqual(desc.type, DEVELOPMENT_RUN_WORKFLOW_NAME);

        const before = await countPublicationWorkflows();
        await assert.rejects(
          () =>
            startRemotePublicationWorkflow(env.client, temporalConfig(), {
              sourceDevelopmentRunWorkflowId: workflowId,
            }),
          (error: unknown) => {
            assert.ok(error instanceof Error);
            assert.match(error.message, /publication_source_not_completed/);
            assert.match(
              error.message,
              /source Workflow Type is not DevelopmentRunWorkflow/,
            );
            return true;
          },
        );
        assert.equal(await countPublicationWorkflows(), before);
      });
    });

    it("correct type on untrusted task queue is rejected", async () => {
      const { planDigest, workflowId } = canonicalSourceIdForDigest(
        "22".repeat(32),
      );
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "e".repeat(40),
        planDigest,
      });
      await withSeedWorker(TA018_SEED_QUEUE, async () => {
        await seedProvenanceSource(workflowId, completed, TA018_SEED_QUEUE);
        const desc = await env.client.workflow
          .getHandle(workflowId)
          .describe();
        assert.equal(desc.type, DEVELOPMENT_RUN_WORKFLOW_NAME);
        assert.equal(desc.taskQueue, TA018_SEED_QUEUE);

        const before = await countPublicationWorkflows();
        await assert.rejects(
          () =>
            startRemotePublicationWorkflow(env.client, temporalConfig(), {
              sourceDevelopmentRunWorkflowId: workflowId,
            }),
          /publication_source_not_completed: source DevelopmentRun is not on the trusted orchestration task queue/,
        );
        assert.equal(await countPublicationWorkflows(), before);
      });
    });

    it("closed source with wrong type is rejected", async () => {
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "f".repeat(40),
      });
      await withSeedWorker(TA018_SEED_QUEUE, async () => {
        await seedWrongTypeSource(
          "ta018-gate-wrong-type-closed",
          completed,
          TA018_SEED_QUEUE,
        );
        const before = await countPublicationWorkflows();
        await assert.rejects(
          () =>
            startRemotePublicationWorkflow(env.client, temporalConfig(), {
              sourceDevelopmentRunWorkflowId: "ta018-gate-wrong-type-closed",
            }),
          /source Workflow Type is not DevelopmentRunWorkflow/,
        );
        assert.equal(await countPublicationWorkflows(), before);
      });
    });

    async function assertClientRejectsOutcome(
      label: string,
      result: unknown,
      workflowId: string,
      messagePattern: RegExp,
    ): Promise<void> {
      // Result-semantics gate: provenance-correct type + orchestration queue,
      // then non-completed / malformed payload rejection.
      await withSeedWorker(TASK_QUEUES.orchestration, async () => {
        await seedProvenanceSource(
          workflowId,
          result,
          TASK_QUEUES.orchestration,
        );
        const before = await countPublicationWorkflows();
        await assert.rejects(
          () =>
            startRemotePublicationWorkflow(env.client, temporalConfig(), {
              sourceDevelopmentRunWorkflowId: workflowId,
            }),
          (error: unknown) => {
            assert.ok(error instanceof Error, label);
            assert.match(error.message, /publication_source_not_completed/);
            assert.match(error.message, messagePattern);
            return true;
          },
        );
        assert.equal(
          await countPublicationWorkflows(),
          before,
          `${label}: must not start RemotePublicationWorkflow`,
        );
      });
    }

    it("closed ready_for_explicit_commit is rejected", async () => {
      const prepared = prepareReadyForCommitFixture();
      const identity = authorityIdentity(prepared.readyForCommit.acceptedRevision);
      const result = buildReadyForExplicitCommitResult({
        identity: {
          ...identity,
          sourceRunTaskWorkflowId: prepared.sourceWorkflowId,
          sourceRunTaskFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
          definitionDigest:
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" as TaskDefinitionDigest,
        },
        readyForCommit: prepared.readyForCommit,
      });
      await assertClientRejectsOutcome(
        "ready",
        result,
        "ta018-gate-ready",
        /source outcome is ready_for_explicit_commit/,
      );
    });

    it("closed blocked is rejected", async () => {
      const identity = authorityIdentity();
      const scope = deriveExecutionScopeKey({
        namespace: env.namespace ?? TEST_NAMESPACE,
        workflowId: "ta018-gate-blocked",
        requestCorrelationId: identity.sourceRunTaskFirstExecutionRunId,
      });
      const result = buildDevelopmentRunBlockedResult({
        identity,
        runTaskResult: buildCorrectionLimitBlockedResult({
          executionScopeKey: scope,
          taskKey: identity.taskKey,
          requestCorrelationId: identity.sourceRunTaskFirstExecutionRunId,
          correctionAttempts: 3,
        }),
      });
      await assertClientRejectsOutcome(
        "blocked",
        result,
        "ta018-gate-blocked",
        /source outcome is blocked/,
      );
    });

    it("closed failed is rejected", async () => {
      const fields = buildDevelopmentRunIdentityFields();
      const result = buildDevelopmentRunSupervisorFailedResult({
        planDigest: fields.planDigest,
        sourceRepositoryKey: fields.sourceRepositoryKey,
        planSourceRevision: fields.planSourceRevision,
        sourcePlanLocator: fields.sourcePlanLocator,
        executionBaseRevision: fields.executionBaseRevision,
        supervisorFailureKind: "campaign_invariant_failed",
      });
      await assertClientRejectsOutcome(
        "failed",
        result,
        "ta018-gate-failed",
        /source outcome is failed/,
      );
    });

    it("closed ordinary cancelled is rejected", async () => {
      const identity = authorityIdentity();
      const scope = deriveExecutionScopeKey({
        namespace: env.namespace ?? TEST_NAMESPACE,
        workflowId: "ta018-gate-cancelled",
        requestCorrelationId: identity.sourceRunTaskFirstExecutionRunId,
      });
      const result = buildDevelopmentRunCancelledResult({
        identity,
        runTaskResult: buildCancelledResult({
          executionScopeKey: scope,
          taskKey: identity.taskKey,
          requestCorrelationId: identity.sourceRunTaskFirstExecutionRunId,
          correctionAttempts: 0,
        }),
      });
      await assertClientRejectsOutcome(
        "cancelled",
        result,
        "ta018-gate-cancelled",
        /source outcome is cancelled/,
      );
    });

    it("closed cancelled-after-commit is rejected", async () => {
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "b".repeat(40),
      });
      const result = buildDevelopmentRunCancelledAfterCommitResult({
        planDigest: completed.planDigest,
        sourceRepositoryKey: completed.sourceRepositoryKey,
        planSourceRevision: completed.planSourceRevision,
        sourcePlanLocator: completed.sourcePlanLocator,
        executionBaseRevision: completed.executionBaseRevision,
        completed: completed.completed,
      });
      await assertClientRejectsOutcome(
        "cancelled-after-commit",
        result,
        "ta018-gate-cancelled-after-commit",
        /source outcome is cancelled kind=after_commit/,
      );
    });

    it("RUNNING source rejects immediately with publication Workflow count 0", async () => {
      await withSeedWorker(TA018_SEED_QUEUE, async () => {
        const handle = await env.client.workflow.start(
          "Ta018HangForeverWorkflow",
          {
            taskQueue: TA018_SEED_QUEUE,
            workflowId: "ta018-gate-running",
            args: [],
            ...ORDINARY_WORKFLOW_START_ID_POLICIES,
          },
        );
        try {
          const before = await countPublicationWorkflows();
          const started = Date.now();
          await assert.rejects(
            () =>
              startRemotePublicationWorkflow(env.client, temporalConfig(), {
                sourceDevelopmentRunWorkflowId: "ta018-gate-running",
              }),
            /publication_source_not_completed: source DevelopmentRun is open/,
          );
          assert.ok(
            Date.now() - started < 5_000,
            "must not wait for campaign completion",
          );
          assert.equal(await countPublicationWorkflows(), before);
        } finally {
          await handle.terminate("ta018-test-cleanup");
        }
      });
    });

    it("malformed source result is rejected", async () => {
      await assertClientRejectsOutcome(
        "malformed",
        {
          schemaVersion: "development-run-result/1",
          outcome: "completed",
          notValid: true,
        },
        "ta018-gate-malformed",
        /source DevelopmentRun result malformed/,
      );
    });

    it("canonical source Workflow ID mismatch is rejected", async () => {
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "c".repeat(40),
      });
      const wrongId =
        "lewo:development:v1:demo-repo:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
      await assertClientRejectsOutcome(
        "canonical-mismatch",
        completed,
        wrongId,
        /does not match canonical DevelopmentRun identity/,
      );
    });

    it("missing source Workflow is rejected without starting publication", async () => {
      const before = await countPublicationWorkflows();
      await assert.rejects(
        () =>
          startRemotePublicationWorkflow(env.client, temporalConfig(), {
            sourceDevelopmentRunWorkflowId: "missing-development-run",
          }),
        /publication_source_not_completed/,
      );
      assert.equal(await countPublicationWorkflows(), before);
    });
  });
});
