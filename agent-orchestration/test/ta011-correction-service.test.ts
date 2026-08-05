import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { digestRunCorrectionInput } from "../src/canonical/activity-input.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import { runAgentProcess } from "../src/executor/process.js";
import { ExecutorService } from "../src/executor/service.js";
import { correctionActivityKey } from "../src/pure/activity-keys.js";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";
import { decodeAgentReportTaskId } from "../src/pure/keys.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { WorkspaceService } from "../src/workspace/service.js";
import { MapTaskContextProvider } from "../src/workspace/task-context-provider.js";
import {
  FakeNodeAgentExecutor,
  makeExecutorService,
  prepareOwnedWorkspace,
  TA008_TASK_KEY,
} from "./helpers/ta008-fixtures.js";
import { makeGitRepo } from "./helpers/ta007-fixtures.js";
import { binding } from "./helpers/ta011-fixtures.js";

describe("TA011 runCorrection service", () => {
  it("verifies trigger bindings before model invocation; digest mismatch blocks spawn", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    let spawns = 0;
    const executor = new ExecutorService({
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });

    const store = new FilesystemArtifactStore(ctx.config.storageRoot);
    const validationResult = store.publish({
      executionScopeKey: prepared.scope,
      logicalIdentity: "validation-result",
      bytes: new TextEncoder().encode('{"kind":"failed_domain"}'),
    });
    const priorDraft = store.publish({
      executionScopeKey: prepared.scope,
      logicalIdentity: "prior-draft",
      bytes: new TextEncoder().encode("# draft"),
    });

    await assert.rejects(
      () =>
        executor.runCorrection({
          workspaceRef: prepared.workspaceRef,
          executionScopeKey: prepared.scope,
          taskKey: TA008_TASK_KEY,
          requestCorrelationId: prepared.correlation,
          logicalImplementationAttempt: 1,
          renderAttempt: 0,
          agentPolicyVersion: "1.0.0",
          trigger: {
            kind: "validation_failed",
            validationResult: {
              ref: validationResult.ref,
              digest: binding("x", "ff").digest,
            },
            priorDraft,
          },
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "artifact_digest_mismatch",
    );
    assert.equal(spawns, 0);
  });

  it("same correction key + same digest reuses; different digest fails closed", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    let spawns = 0;
    const executor = new ExecutorService({
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    const store = new FilesystemArtifactStore(ctx.config.storageRoot);
    const validationResult = store.publish({
      executionScopeKey: prepared.scope,
      logicalIdentity: "validation-result",
      bytes: new TextEncoder().encode('{"kind":"failed_domain"}'),
    });
    const priorDraft = store.publish({
      executionScopeKey: prepared.scope,
      logicalIdentity: "prior-draft",
      bytes: new TextEncoder().encode("# draft"),
    });
    const input = {
      workspaceRef: prepared.workspaceRef,
      executionScopeKey: prepared.scope,
      taskKey: TA008_TASK_KEY,
      requestCorrelationId: prepared.correlation,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      agentPolicyVersion: "1.0.0" as const,
      trigger: {
        kind: "validation_failed" as const,
        validationResult,
        priorDraft,
      },
    };
    const first = await executor.runCorrection(input);
    assert.equal(first.kind, "draft_ready");
    assert.equal(spawns, 1);
    const second = await executor.runCorrection(input);
    assert.deepEqual(second, first);
    assert.equal(spawns, 1);

    const key = correctionActivityKey({
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
    });
    assert.match(key, /:correction:1:render:0$/);

    const mutated = {
      ...input,
      trigger: {
        ...input.trigger,
        priorDraft: store.publish({
          executionScopeKey: prepared.scope,
          logicalIdentity: "prior-draft-2",
          bytes: new TextEncoder().encode("# other"),
        }),
      },
    };
    assert.notEqual(
      digestRunCorrectionInput(input),
      digestRunCorrectionInput(mutated),
    );
    await assert.rejects(
      () => executor.runCorrection(mutated),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });
});

describe("TA011 loadTaskContext provider", () => {
  it("resolves trusted metadata from injectable provider and fails closed when unknown", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta011-ctx-");
    const provider = new MapTaskContextProvider([
      {
        repositoryKey: "demo-repo",
        taskKey: "demo-task",
        reportTaskId: decodeAgentReportTaskId("T011"),
        taskNamedCommands: ["test:unit"],
        agentPolicyVersion: "1.0.0",
      },
    ]);
    const service = new WorkspaceService({
      storageRoot,
      repositoryRegistry: new ConfigRepositoryRegistry({
        storageRoot,
        repositoryKey: "demo-repo",
        repositoryRoot: repoRoot,
      }),
      taskContextProvider: provider,
    });

    const scope = brandExecutionScopeKey(
      "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
    );
    const loaded = service.loadTaskContext({
      repositoryKey: "demo-repo",
      taskKey: "demo-task",
      executionScopeKey: scope,
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      agentPolicyVersion: "1.0.0",
    });
    assert.equal(loaded.reportTaskId, "T011");
    assert.deepEqual(loaded.taskNamedCommands, ["test:unit"]);

    assert.throws(
      () =>
        provider.resolve({
          repositoryKey: "demo-repo",
          taskKey: "unknown-task",
          agentPolicyVersion: "1.0.0",
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        /unknown task context/.test(err.message),
    );
  });

  it("malformed provider command metadata fails on first load (before cache)", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta011-ctx-bad-");
    const provider = {
      resolve() {
        return {
          reportTaskId: decodeAgentReportTaskId("T011"),
          taskNamedCommands: ["/abs/smuggled"],
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          agentPolicyVersion: "1.0.0" as const,
        };
      },
    };
    const service = new WorkspaceService({
      storageRoot,
      repositoryRegistry: new ConfigRepositoryRegistry({
        storageRoot,
        repositoryKey: "demo-repo",
        repositoryRoot: repoRoot,
      }),
      taskContextProvider: provider,
    });
    const scope = brandExecutionScopeKey(
      "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
    );
    assert.throws(
      () =>
        service.loadTaskContext({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          executionScopeKey: scope,
          requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          agentPolicyVersion: "1.0.0",
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });
});

describe("TA011 workspace vs cancellation snapshot-auth cleanup", () => {
  it("ReadyForCommit-style workspace cleanup retains accepted snapshot authorization; cancellation cleanup removes it; SnapshotObject untouched", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta011-cleanup-");
    const service = new WorkspaceService({
      storageRoot,
      repositoryRegistry: new ConfigRepositoryRegistry({
        storageRoot,
        repositoryKey: "demo-repo",
        repositoryRoot: repoRoot,
      }),
    });
    const correlation = "01234567-89ab-4cde-8901-23456789abcd";
    const scope = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: correlation,
    });

    const ws = service.prepareWorkspace({
      repositoryKey: "demo-repo",
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: "demo-task",
      requestCorrelationId: correlation,
    });
    const measurement = service.measureWorkspaceRevision({
      workspaceRef: ws,
      executionScopeKey: scope,
      taskKey: "demo-task",
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    const impl = binding("impl-ready", "a1");
    const snap = service.prepareReviewSnapshot({
      workspaceRef: ws,
      treeRevision: measurement.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: "demo-task",
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    const objectId = snap.authorization.objectRef.objectId;

    // Generic workspace cleanup must NOT revoke accepted snapshot authorization.
    service.cleanupWorkspace({
      workspaceRef: ws,
      executionScopeKey: scope,
      requestCorrelationId: correlation,
    });
    const retained = service.authorizationStore.openAndVerify({
      executionScopeKey: scope,
      snapshotId: snap.authorization.snapshotId,
      expectedDigest: snap.authorizationDigest,
    });
    assert.equal(retained.authorization.snapshotId, snap.authorization.snapshotId);
    // Global SnapshotObject remains.
    service.snapshotObjectStore.verify(snap.authorization.objectRef);
    assert.equal(snap.authorization.objectRef.objectId, objectId);

    // Cancellation-owned cleanup removes run-local authorization only.
    service.cleanupCancellationSnapshotAuthorizations({
      executionScopeKey: scope,
      requestCorrelationId: correlation,
    });
    assert.throws(
      () =>
        service.authorizationStore.openAndVerify({
          executionScopeKey: scope,
          snapshotId: snap.authorization.snapshotId,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    // SnapshotObject still present.
    service.snapshotObjectStore.verify(snap.authorization.objectRef);
  });
});
