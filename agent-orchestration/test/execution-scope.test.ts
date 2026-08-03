import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";
import { EXECUTION_SCOPE_KEY_BASE32_LENGTH } from "../src/pure/base32.js";

const KNOWN = {
  namespace: "lewo-agent-dev",
  workflowId: "lewo:v1:demo-repo:demo-task",
  requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
  expected: "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
} as const;

describe("ExecutionScopeKey derivation", () => {
  it("matches deterministic known vector (RFC4648 Base32 uppercase unpadded)", () => {
    const key = deriveExecutionScopeKey({
      namespace: KNOWN.namespace,
      workflowId: KNOWN.workflowId,
      requestCorrelationId: KNOWN.requestCorrelationId,
    });
    assert.equal(key, KNOWN.expected);
    assert.equal(key.length, EXECUTION_SCOPE_KEY_BASE32_LENGTH);
    assert.match(key, /^[A-Z2-7]{52}$/);
  });

  it("is stable for the same triple", () => {
    const a = deriveExecutionScopeKey(KNOWN);
    const b = deriveExecutionScopeKey(KNOWN);
    assert.equal(a, b);
  });

  it("changes when namespace changes", () => {
    const a = deriveExecutionScopeKey(KNOWN);
    const b = deriveExecutionScopeKey({
      ...KNOWN,
      namespace: "other-namespace",
    });
    assert.notEqual(a, b);
  });

  it("changes when workflowId changes", () => {
    const a = deriveExecutionScopeKey(KNOWN);
    const b = deriveExecutionScopeKey({
      ...KNOWN,
      workflowId: "lewo:v1:demo-repo:other-task",
    });
    assert.notEqual(a, b);
  });

  it("changes when requestCorrelationId changes", () => {
    const a = deriveExecutionScopeKey(KNOWN);
    const b = deriveExecutionScopeKey({
      ...KNOWN,
      requestCorrelationId: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    });
    assert.notEqual(a, b);
  });
});
