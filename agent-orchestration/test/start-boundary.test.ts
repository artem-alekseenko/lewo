import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  ORDINARY_WORKFLOW_START_ID_POLICIES,
  startRunTaskWorkflow,
} from "../src/client/start.js";
import { StartRejectionError } from "../src/contracts/start-rejection.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";
import { decodeRunTaskInput } from "../src/decode/input.js";
import type { TemporalRuntimeConfig } from "../src/runtime/config.js";

const BASE_INPUT = {
  repositoryKey: "demo-repo",
  taskKey: "demo-task",
  baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: "1.0.0",
} as const;

describe("ordinary workflow:start ID policies", () => {
  it("rejects closed-Workflow reuse via REJECT_DUPLICATE (SDK 1.21.1 spelling)", () => {
    assert.deepEqual(ORDINARY_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });
  });

  it("keeps FAIL conflict policy so a second active execution cannot start", () => {
    assert.equal(
      ORDINARY_WORKFLOW_START_ID_POLICIES.workflowIdConflictPolicy,
      "FAIL",
    );
  });
});

describe("AgentPolicyVersion pre-start rejection", () => {
  it("rejects unknown AgentPolicyVersion with typed StartRejectionCode", () => {
    assert.throws(
      () =>
        decodeRunTaskInput({
          ...BASE_INPUT,
          policyVersion: "9.9.9",
        }),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_agent_policy_version",
    );
  });

  it("preserves separate OrchestrationPolicyVersion rejection", () => {
    assert.throws(
      () =>
        decodeRunTaskInput({
          ...BASE_INPUT,
          orchestrationPolicyVersion: "9.9.9",
        }),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
  });

  it("does not attempt Temporal start RPC for unknown AgentPolicyVersion", async () => {
    let startCalled = false;
    const client = {
      workflow: {
        start: async () => {
          startCalled = true;
          throw new Error("Temporal start must not be called");
        },
      },
    };

    await assert.rejects(
      () =>
        startRunTaskWorkflow(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" } satisfies TemporalRuntimeConfig,
          {
            ...BASE_INPUT,
            policyVersion: "0.0.0-unknown",
          },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_agent_policy_version",
    );
    assert.equal(startCalled, false);
  });

  it("accepts the current orchestration policy and AgentPolicyVersion 1.0.0", () => {
    const input = decodeRunTaskInput(BASE_INPUT);
    assert.equal(input.policyVersion, "1.0.0");
    assert.equal(input.orchestrationPolicyVersion, SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  });

  it("rejects legacy orchestrationPolicyVersion 1.0.0 before Temporal start", async () => {
    let startCalled = false;
    const client = {
      workflow: {
        start: async () => {
          startCalled = true;
          throw new Error("Temporal start must not be called");
        },
      },
    };
    await assert.rejects(
      () =>
        startRunTaskWorkflow(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          { ...BASE_INPUT, orchestrationPolicyVersion: "1.0.0" },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version" &&
        startCalled === false,
    );
    assert.equal(startCalled, false);
  });
});
