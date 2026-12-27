import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { decodeTaskRecoveryContext } from "../src/decode/input.js";
import { decodeRunTaskResult } from "../src/decode/results.js";
import { measureTrustedTreeRevision } from "../src/workspace/git-workspace.js";
import { onlyAllowedGatePathsChanged } from "../src/validation/service.js";
import { ValidationService } from "../src/validation/service.js";
import {
  makeExecutorService,
  newCorrelationId,
  prepareOwnedWorkspace,
} from "./helpers/ta008-fixtures.js";
import {
  baseRunValidationInput,
  makeFakeProcessRunner,
  makeValidationService,
  selectFixedGates,
} from "./helpers/ta009-fixtures.js";
import { EMPTY_DRAFT_REPORT_CONTENT } from "../src/executor/draft-report-content.js";

function executionDraftBytes(text: string): Uint8Array {
  return new TextEncoder().encode(
    JSON.stringify({
      schemaVersion: "executor-execution-draft/2",
      summary: text,
      draftMarkdown: text,
      reportContent: EMPTY_DRAFT_REPORT_CONTENT,
    }),
  );
}

describe("task continuation", () => {
  it("preserves a worktree and imports verified draft without invoking a provider", () => {
    const ctx = makeExecutorService();
    const first = prepareOwnedWorkspace(ctx);
    const firstWorktree = ctx.workspaceService.workspaceRegistry.resolve({
      workspaceRef: first.workspaceRef,
      executionScopeKey: first.scope,
    }).absPath;
    fs.writeFileSync(path.join(firstWorktree, "implementation.txt"), "completed work\n");
    fs.writeFileSync(path.join(firstWorktree, ".lewo-executor-outcome-v1-0-0.json"), "scratch\n");
    const draftBytes = executionDraftBytes("prior work");
    const changeBytes = new TextEncoder().encode('{"schemaVersion":"workspace-change-observation/1"}');
    const executionDraft = ctx.executor.artifactStore.publish({
      executionScopeKey: first.scope, logicalIdentity: "test-prior-draft", bytes: draftBytes,
    });
    const workspaceChange = ctx.executor.artifactStore.publish({
      executionScopeKey: first.scope, logicalIdentity: "test-prior-change", bytes: changeBytes,
    });
    const snapshot = ctx.workspaceService.captureTaskContinuation({
      workspaceRef: first.workspaceRef,
      executionScopeKey: first.scope,
      requestCorrelationId: first.correlation,
      checkpointId: "post-executor",
    });
    assert.equal(fs.existsSync(path.join(firstWorktree, ".lewo-executor-outcome-v1-0-0.json")), false);
    const terminal = decodeRunTaskResult({
      outcome: "failed",
      workflowFailureCode: "review_result_invalid",
      executionScopeKey: first.scope,
      taskKey: "demo-task",
      requestCorrelationId: first.correlation,
      attempts: 0,
      continuationScope: {
        schemaVersion: "task-continuation-scope/1",
        sourceExecutionScopeKey: first.scope,
        sourceBaseRevision: ctx.headCommit,
        taskKey: "demo-task",
        sourceTreeRevision: snapshot.treeRevision,
        sourceDefinitionDigest: `sha256:${"a".repeat(64)}`,
        agentPolicyVersion: "1.0.0",
        snapshot,
        draftSnapshot: snapshot,
        executionDraft,
        workspaceChange,
      },
    });
    assert.equal(terminal.outcome, "failed");
    assert.ok("continuationScope" in terminal && terminal.continuationScope !== undefined);
    const recovery = decodeTaskRecoveryContext({
      schemaVersion: "task-recovery-context/1",
      reason: "retryable_failure",
      previousExecutionScopeKey: first.scope,
      previousRequestCorrelationId: first.correlation,
      previousCorrectionAttempts: 0,
      previousProviderInvocationAttempts: 1,
      continuationScope: terminal.continuationScope,
    });
    assert.equal(recovery.continuationScope?.sourceTreeRevision, snapshot.treeRevision);
    ctx.workspaceService.cleanupWorkspace({
      workspaceRef: first.workspaceRef,
      executionScopeKey: first.scope,
      requestCorrelationId: first.correlation,
    });
    const second = prepareOwnedWorkspace({ ...ctx, requestCorrelationId: newCorrelationId() });
    const restored = ctx.workspaceService.restoreTaskContinuation({
      workspaceRef: second.workspaceRef,
      executionScopeKey: second.scope,
      requestCorrelationId: second.correlation,
      sourceBaseRevision: ctx.headCommit,
      snapshot,
    });
    assert.equal(restored.restoredTreeRevision, snapshot.treeRevision);
    const secondWorktree = ctx.workspaceService.workspaceRegistry.resolve({
      workspaceRef: second.workspaceRef,
      executionScopeKey: second.scope,
    }).absPath;
    assert.equal(fs.readFileSync(path.join(secondWorktree, "implementation.txt"), "utf8"), "completed work\n");
    assert.equal(measureTrustedTreeRevision(secondWorktree), snapshot.treeRevision);
    const imported = ctx.executor.importContinuationDraft({
      workspaceRef: second.workspaceRef,
      executionScopeKey: second.scope,
      requestCorrelationId: second.correlation,
      sourceExecutionScopeKey: first.scope,
      sourceTreeRevision: snapshot.treeRevision,
      executionDraft,
      workspaceChange,
    });
    assert.equal(imported.kind, "draft_ready");
    if (imported.kind !== "draft_ready") return;
    assert.deepEqual(Buffer.from(ctx.executor.artifactStore.verify({
      executionScopeKey: second.scope, binding: imported.executionDraft,
    })), Buffer.from(draftBytes));
    assert.deepEqual(Buffer.from(ctx.executor.artifactStore.verify({
      executionScopeKey: second.scope, binding: imported.workspaceChange,
    })), Buffer.from(changeBytes));
  });

  it("rejects a recovery scope that is not the immediately preceding scope", () => {
    const ctx = makeExecutorService();
    const first = prepareOwnedWorkspace(ctx);
    const snapshot = ctx.workspaceService.captureTaskContinuation({
      workspaceRef: first.workspaceRef,
      executionScopeKey: first.scope,
      requestCorrelationId: first.correlation,
      checkpointId: "terminal",
    });
    assert.throws(() => decodeTaskRecoveryContext({
      schemaVersion: "task-recovery-context/1",
      reason: "retryable_failure",
      previousExecutionScopeKey: "B".repeat(52),
      previousRequestCorrelationId: first.correlation,
      previousCorrectionAttempts: 0,
      previousProviderInvocationAttempts: 0,
      continuationScope: {
        schemaVersion: "task-continuation-scope/1",
        sourceExecutionScopeKey: first.scope,
        sourceBaseRevision: ctx.headCommit,
        taskKey: "demo-task",
        sourceTreeRevision: snapshot.treeRevision,
        sourceDefinitionDigest: `sha256:${"a".repeat(64)}`,
        agentPolicyVersion: "1.0.0",
        snapshot,
      },
    }));
  });

  it("allows validation to change only the declared image-digest output", () => {
    const ctx = makeExecutorService();
    const first = prepareOwnedWorkspace(ctx);
    const worktree = ctx.workspaceService.workspaceRegistry.resolve({
      workspaceRef: first.workspaceRef,
      executionScopeKey: first.scope,
    }).absPath;
    const capture = () => ctx.workspaceService.snapshotObjectStore.verify(
      ctx.workspaceService.captureTaskContinuation({
        workspaceRef: first.workspaceRef,
        executionScopeKey: first.scope,
        requestCorrelationId: first.correlation,
        checkpointId: "terminal",
      }),
    );
    const before = capture();
    fs.mkdirSync(path.join(worktree, "artifacts", "security"), { recursive: true });
    fs.writeFileSync(path.join(worktree, "artifacts", "security", "image-digest.txt"), "sha256:good\n");
    const digestOnly = capture();
    assert.equal(onlyAllowedGatePathsChanged(before, digestOnly, ["artifacts/security/image-digest.txt"]), true);
    fs.writeFileSync(path.join(worktree, "README.md"), "unexpected validation edit\n");
    const withOtherChange = capture();
    assert.equal(onlyAllowedGatePathsChanged(before, withOtherChange, ["artifacts/security/image-digest.txt"]), false);
  });

  it("reuses passed validation only when the current trusted gate set still matches", async () => {
    const calls: { argv: string[]; cwd: string }[] = [];
    const ctx = makeValidationService({
      selectGates: selectFixedGates(),
      runProcess: makeFakeProcessRunner({ calls }),
    });
    const first = prepareOwnedWorkspace(ctx);
    const firstWorktree = ctx.workspaceService.workspaceRegistry.resolve({
      workspaceRef: first.workspaceRef, executionScopeKey: first.scope,
    }).absPath;
    fs.writeFileSync(path.join(firstWorktree, "note.txt"), "implementation\n");
    const draftBytes = executionDraftBytes("done");
    const changeBytes = new TextEncoder().encode('{"schemaVersion":"executor-workspace-change/1","gitStatusShort":"?? note.txt\\n","gitStatusShortTruncated":false,"diffStat":"note.txt | 1 +\\n","diffStatTruncated":false}');
    const draft = ctx.validation.artifactStore.publish({ executionScopeKey: first.scope, logicalIdentity: "draft-original", bytes: draftBytes });
    const change = ctx.validation.artifactStore.publish({ executionScopeKey: first.scope, logicalIdentity: "change-original", bytes: changeBytes });
    const draftSnapshot = ctx.workspaceService.captureTaskContinuation({
      workspaceRef: first.workspaceRef, executionScopeKey: first.scope,
      requestCorrelationId: first.correlation, checkpointId: "post-executor",
    });
    const firstValidation = await ctx.validation.runValidation(baseRunValidationInput({
      prepared: first, draftBinding: draft, changeBinding: change,
    }));
    assert.equal(firstValidation.kind, "passed");
    if (firstValidation.kind !== "passed") return;
    const validatedSnapshot = ctx.workspaceService.captureTaskContinuation({
      workspaceRef: first.workspaceRef, executionScopeKey: first.scope,
      requestCorrelationId: first.correlation, checkpointId: "terminal",
    });
    const decodedRecovery = decodeTaskRecoveryContext({
      schemaVersion: "task-recovery-context/1",
      reason: "retryable_failure",
      previousExecutionScopeKey: first.scope,
      previousRequestCorrelationId: first.correlation,
      previousCorrectionAttempts: 0,
      previousProviderInvocationAttempts: 0,
      continuationScope: {
        schemaVersion: "task-continuation-scope/1",
        sourceExecutionScopeKey: first.scope,
        sourceBaseRevision: ctx.headCommit,
        taskKey: "demo-task",
        sourceTreeRevision: validatedSnapshot.treeRevision,
        sourceDefinitionDigest: `sha256:${"a".repeat(64)}`,
        agentPolicyVersion: "1.0.0",
        snapshot: validatedSnapshot,
        draftSnapshot,
        executionDraft: draft,
        workspaceChange: change,
        validatedSnapshot,
        validationResult: firstValidation.validationResult,
      },
    });
    assert.equal(decodedRecovery.continuationScope?.validationResult?.digest, firstValidation.validationResult.digest);
    assert.equal(calls.length, 1);
    ctx.workspaceService.cleanupWorkspace({
      workspaceRef: first.workspaceRef, executionScopeKey: first.scope,
      requestCorrelationId: first.correlation,
    });
    const second = prepareOwnedWorkspace({ ...ctx, requestCorrelationId: newCorrelationId() });
    ctx.workspaceService.restoreTaskContinuation({
      workspaceRef: second.workspaceRef, executionScopeKey: second.scope,
      requestCorrelationId: second.correlation, sourceBaseRevision: ctx.headCommit,
      snapshot: draftSnapshot,
    });
    const newDraft = ctx.validation.artifactStore.publish({ executionScopeKey: second.scope, logicalIdentity: "draft-imported", bytes: draftBytes });
    const newChange = ctx.validation.artifactStore.publish({ executionScopeKey: second.scope, logicalIdentity: "change-imported", bytes: changeBytes });
    const importInput = {
      workspaceRef: second.workspaceRef,
      executionScopeKey: second.scope,
      requestCorrelationId: second.correlation,
      sourceExecutionScopeKey: first.scope,
      draftTreeRevision: draftSnapshot.treeRevision,
      validatedTreeRevision: validatedSnapshot.treeRevision,
      sourceValidationResult: firstValidation.validationResult,
      executionDraft: newDraft,
      workspaceChange: newChange,
      taskNamedCommands: [],
    };
    const reused = ctx.validation.importContinuationValidation(importInput);
    assert.equal(reused.kind, "passed");
    assert.equal(calls.length, 1);
    const changedAuthority = new ValidationService({
      config: ctx.config,
      selectGates: selectFixedGates([]),
    });
    assert.throws(() => changedAuthority.importContinuationValidation(importInput));
  });

  it("rejects any extra file written by the digest gate", async () => {
    const gate = {
      id: "record-image-digest",
      argv: ["bash", "deploy/scripts/record-image-digest.sh"],
      commandIdentity: "bash deploy/scripts/record-image-digest.sh",
      required: true as const,
      selectionReason: "test",
      allowedMutationPaths: ["artifacts/security/image-digest.txt"],
    };
    for (const unexpected of [false, true]) {
      const fake = makeFakeProcessRunner({});
      const ctx = makeValidationService({
        selectGates: selectFixedGates([gate]),
        runProcess: async (options) => {
          const root = options.invocation.cwd;
          fs.mkdirSync(path.join(root, "artifacts", "security"), { recursive: true });
          fs.writeFileSync(path.join(root, "artifacts", "security", "image-digest.txt"), "sha256:good\n");
          if (unexpected) fs.writeFileSync(path.join(root, "README.md"), "unexpected edit\n");
          return fake(options);
        },
      });
      const prepared = prepareOwnedWorkspace(ctx);
      const draftBinding = ctx.validation.artifactStore.publish({
        executionScopeKey: prepared.scope,
        logicalIdentity: "test-draft",
        bytes: executionDraftBytes("done"),
      });
      const changeBinding = ctx.validation.artifactStore.publish({
        executionScopeKey: prepared.scope,
        logicalIdentity: "test-change",
        bytes: new TextEncoder().encode('{"schemaVersion":"executor-workspace-change/1","gitStatusShort":"","gitStatusShortTruncated":false,"diffStat":"","diffStatTruncated":false}'),
      });
      const result = await ctx.validation.runValidation(baseRunValidationInput({
        prepared, draftBinding, changeBinding,
      }));
      assert.equal(result.kind, unexpected ? "failed_technical" : "passed");
    }
  });
});
