import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  ACTIVITY_WORKER_ROLES,
  DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES,
  OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES,
  TASK_QUEUES,
  taskQueueForActivityRole,
} from "../src/runtime/task-queues.js";
import {
  assertCampaignRuntimeManifestConsistent,
  DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES,
  OPTIONAL_PUBLICATION_RUNTIME_ROLES,
  resolveDevelopmentRuntimeRoles,
} from "../src/runtime/development-runtime-roles.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../src/workers/orchestration-worker-options.js";

describe("task queue isolation", () => {
  it("keeps role queue names distinct and exact", () => {
    assert.deepEqual(TASK_QUEUES, {
      orchestration: "agent-orchestration",
      workspace: "agent-workspace",
      executor: "agent-executor",
      validation: "agent-validation",
      reportValidator: "agent-report-validator",
      reviewer: "agent-reviewer",
      commit: "agent-commit",
      publisher: "agent-publisher",
    });

    const values = Object.values(TASK_QUEUES);
    assert.equal(new Set(values).size, values.length);
  });

  it("maps every activity role to its dedicated queue", () => {
    assert.deepEqual(
      ACTIVITY_WORKER_ROLES.map((role) => [
        role,
        taskQueueForActivityRole(role),
      ]),
      [
        ["workspace", "agent-workspace"],
        ["executor", "agent-executor"],
        ["validation", "agent-validation"],
        ["report-validator", "agent-report-validator"],
        ["reviewer", "agent-reviewer"],
        ["commit", "agent-commit"],
        ["publisher", "agent-publisher"],
      ],
    );
  });

  it("defines explicit core campaign roles without publisher", () => {
    assert.deepEqual(DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES, [
      "workspace",
      "executor",
      "validation",
      "report-validator",
      "reviewer",
      "commit",
    ]);
    assert.deepEqual(OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES, ["publisher"]);
    assert.ok(
      !DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.includes(
        "publisher" as never,
      ),
    );
  });

  it("keeps runtime role manifest aligned with core campaign roles", () => {
    assert.doesNotThrow(() => assertCampaignRuntimeManifestConsistent());
    assert.equal(
      DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.length,
      1 + DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.length,
    );
    assert.deepEqual(
      resolveDevelopmentRuntimeRoles({ withPublisher: false }).map((d) => d.role),
      [
        "orchestration",
        "workspace",
        "executor",
        "validation",
        "report-validator",
        "reviewer",
        "commit",
      ],
    );
    assert.ok(
      !resolveDevelopmentRuntimeRoles({ withPublisher: false }).some(
        (d) => d.role === "publisher",
      ),
    );
    assert.ok(
      resolveDevelopmentRuntimeRoles({ withPublisher: true }).some(
        (d) => d.role === "publisher",
      ),
    );
    assert.equal(OPTIONAL_PUBLICATION_RUNTIME_ROLES.length, 1);
  });

  it("builds Workflow-only orchestration Worker options without Activities", () => {
    const options = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: "lewo-agent-dev",
      workflowsPath: "/tmp/workflows/index.js",
    });

    assert.equal(options.taskQueue, "agent-orchestration");
    assert.equal(options.workflowsPath, "/tmp/workflows/index.js");
    assert.equal(options.activities, undefined);
    assert.doesNotThrow(() => assertOrchestrationWorkerIsWorkflowOnly(options));
  });

  it("rejects orchestration options that register Activities", () => {
    assert.throws(
      () =>
        assertOrchestrationWorkerIsWorkflowOnly({
          connection: {} as never,
          namespace: "lewo-agent-dev",
          taskQueue: "agent-orchestration",
          workflowsPath: "/tmp/workflows/index.js",
          activities: { fake: async () => undefined },
        }),
      /must not register Activities/,
    );
  });
});
