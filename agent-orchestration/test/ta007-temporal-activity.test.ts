import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { MockActivityEnvironment } from "@temporalio/testing";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { createPlanActivities } from "../src/plan/activities.js";
import { createWorkspaceActivities } from "../src/workspace/activities.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_NAMESPACE,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./helpers/ta007-fixtures.js";
import {
  assertWorkspaceWorkerIsActivityOnly,
  buildWorkspaceWorkerOptions,
} from "../src/workers/workspace-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../src/workers/orchestration-worker-options.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";

describe("TA007 Temporal Activity context + Worker wiring", () => {
  it("43. real Activity accepts correct scope from Temporal context", async () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const activities = createWorkspaceActivities(service);
    const correlation = newCorrelationId();
    const workflowId = `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`;
    const scope = scopeFor({
      workflowId,
      requestCorrelationId: correlation,
      namespace: TA007_NAMESPACE,
    });
    const env = new MockActivityEnvironment({
      namespace: TA007_NAMESPACE,
      workflowExecution: { workflowId, runId: "run-observational-only" },
    });
    const refUnknown: unknown = await env.run(activities.prepareWorkspace, {
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    assert.ok(
      typeof refUnknown === "object" &&
        refUnknown !== null &&
        "id" in refUnknown &&
        typeof (refUnknown as { id: unknown }).id === "string",
    );
    assert.match((refUnknown as { id: string }).id, /^ws1\.[0-9a-f]{64}$/);
  });

  it("44. forged input.executionScopeKey is rejected", async () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const activities = createWorkspaceActivities(service);
    const correlation = newCorrelationId();
    const workflowId = `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`;
    const forged = scopeFor({
      workflowId,
      requestCorrelationId: newCorrelationId(),
      namespace: TA007_NAMESPACE,
    });
    const env = new MockActivityEnvironment({
      namespace: TA007_NAMESPACE,
      workflowExecution: { workflowId, runId: "run-observational-only" },
    });
    await assert.rejects(
      () =>
        env.run(activities.prepareWorkspace, {
          repositoryKey: TA007_REPO_KEY,
          baseRevision: headCommit,
          executionScopeKey: forged,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: correlation,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("R11. malformed each Activity input rejected before side effects", async () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service, storageRoot } = makeWorkspaceService(repoRoot);
    const activities = createWorkspaceActivities(service);
    const correlation = newCorrelationId();
    const workflowId = `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`;
    const scope = scopeFor({
      workflowId,
      requestCorrelationId: correlation,
      namespace: TA007_NAMESPACE,
    });
    const env = new MockActivityEnvironment({
      namespace: TA007_NAMESPACE,
      workflowExecution: { workflowId, runId: "run-observational-only" },
    });

    const malformedCases: Array<{ name: string; fn: () => Promise<unknown> }> =
      [
        {
          name: "prepareWorkspace",
          fn: () =>
            env.run(activities.prepareWorkspace, {
              repositoryKey: TA007_REPO_KEY,
              baseRevision: headCommit,
              executionScopeKey: scope,
              taskKey: TA007_TASK_KEY,
              requestCorrelationId: correlation,
              extra: "nope",
            } as unknown),
        },
        {
          name: "measureWorkspaceRevision",
          fn: () =>
            env.run(activities.measureWorkspaceRevision, {
              workspaceRef: { id: "not-a-workspace" },
              executionScopeKey: scope,
              taskKey: TA007_TASK_KEY,
              requestCorrelationId: correlation,
              logicalImplementationAttempt: -1,
            } as unknown),
        },
        {
          name: "prepareReviewSnapshot",
          fn: () =>
            env.run(activities.prepareReviewSnapshot, {
              workspaceRef: { __brand: "WorkspaceRef", id: "ws1." + "a".repeat(64) },
              treeRevision: "not-a-tree",
              implementationReport: { ref: "x", digest: "y" },
              executionScopeKey: scope,
              taskKey: TA007_TASK_KEY,
              requestCorrelationId: correlation,
              logicalReviewAttempt: 0,
            } as unknown),
        },
        {
          name: "cleanupWorkspace",
          fn: () =>
            env.run(activities.cleanupWorkspace, {
              workspaceRef: { __brand: "WorkspaceRef", id: "ws1." + "b".repeat(64) },
              executionScopeKey: scope,
              requestCorrelationId: "not-a-uuid",
            } as unknown),
        },
      ];

    for (const c of malformedCases) {
      await assert.rejects(
        c.fn,
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          err.code === "orchestration_invariant_failed",
        c.name,
      );
    }
    // No run namespace created for rejected prepare.
    assert.equal(fs.existsSync(path.join(storageRoot, "runs", scope)), false);
  });

  it("45. workspace Worker runs on exact agent-workspace queue", () => {
    const { repoRoot } = makeGitRepo();
    const { service, registry } = makeWorkspaceService(repoRoot);
    const activities = {
      ...createWorkspaceActivities(service),
      ...createPlanActivities(registry),
    };
    const options = buildWorkspaceWorkerOptions({
      connection: {} as never,
      namespace: TA007_NAMESPACE,
      activities,
    });
    assert.equal(options.taskQueue, "agent-workspace");
    assert.doesNotThrow(() => assertWorkspaceWorkerIsActivityOnly(options));
  });

  it("46. orchestration Worker remains Workflow-only", () => {
    const options = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: TA007_NAMESPACE,
      workflowsPath: "/tmp/workflows/index.js",
    });
    assert.equal(options.activities, undefined);
    assert.doesNotThrow(() => assertOrchestrationWorkerIsWorkflowOnly(options));
  });

  it("47. TA010 role workers are implemented (no fail-fast stub)", () => {
    const entry = path.join(
      agentOrchestrationRoot(),
      "dist-test",
      "src",
      "workers",
      "run-activity-role.js",
    );
    // Without required env they fail closed on config — not the old stub message.
    for (const role of ["report-validator", "reviewer"]) {
      const result = spawnSync(process.execPath, [entry, role], {
        encoding: "utf8",
        env: { PATH: process.env.PATH ?? "" },
      });
      assert.equal(result.status, 1);
      assert.doesNotMatch(result.stderr, /role activities not implemented/);
      assert.match(result.stderr, /LEWO_/);
    }
  });
});
