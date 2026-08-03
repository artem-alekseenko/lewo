import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import {
  createStubRunState,
  markCancellationRequested,
  toArtifactRefs,
  toAttemptSummary,
  toCancelledResult,
  toRunStatus,
} from "../src/pure/workflow-state.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { decodeRunTaskInput } from "../src/decode/input.js";

const SCOPE = brandExecutionScopeKey(
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
);

describe("stub workflow pure state", () => {
  it("starts in STARTED with zero attempts and no artifacts", () => {
    const state = createStubRunState({
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
    });
    assert.deepEqual(toRunStatus(state), {
      open: true,
      stage: "STARTED",
      outcome: null,
    });
    assert.deepEqual(toAttemptSummary(state), {
      logicalImplementationAttempt: 0,
      logicalReviewAttempt: 0,
      renderAttempt: 0,
      correctionAttempts: 0,
    });
    assert.deepEqual(toArtifactRefs(state), []);
  });

  it("produces CancelledResult after cancellation request", () => {
    const state = markCancellationRequested(
      createStubRunState({
        executionScopeKey: SCOPE,
        taskKey: "demo-task",
        requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      }),
    );
    assert.deepEqual(toCancelledResult(state), {
      outcome: "cancelled",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      attempts: 0,
    });
  });

  it("builds canonical workflow id and rejects caller executionScopeKey", () => {
    assert.equal(
      buildWorkflowId("demo-repo", "demo-task"),
      "lewo:v1:demo-repo:demo-task",
    );
    assert.throws(() =>
      decodeRunTaskInput({
        repositoryKey: "demo-repo",
        taskKey: "demo-task",
        baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: "1.0.0",
        executionScopeKey: SCOPE,
      }),
    );
  });
});
