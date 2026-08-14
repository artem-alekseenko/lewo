import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  ACTIVITY_WORKER_ROLES,
  TASK_QUEUES,
  taskQueueForActivityRole,
} from "../src/runtime/task-queues.js";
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
