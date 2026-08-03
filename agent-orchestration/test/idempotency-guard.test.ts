import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decodeActivityInputDigest } from "../src/decode/digests.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";
import { evaluateLocalIdempotencyCacheHit } from "../src/pure/idempotency-guard.js";

const SCOPE = brandExecutionScopeKey(
  "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
);
const DIGEST_A = decodeActivityInputDigest(
  "sha256:1111111111111111111111111111111111111111111111111111111111111111",
);
const DIGEST_B = decodeActivityInputDigest(
  "sha256:2222222222222222222222222222222222222222222222222222222222222222",
);

describe("LocalIdempotencyRecord guard", () => {
  it("allows reuse when canonical input digest matches", () => {
    const result = evaluateLocalIdempotencyCacheHit({
      record: {
        keyVersion: "1",
        activityName: "prepareWorkspace",
        executionScopeKey: SCOPE,
        canonicalInputDigest: DIGEST_A,
        output: { ok: true },
      },
      currentCanonicalInputDigest: DIGEST_A,
    });
    assert.equal(result.kind, "reuse");
    if (result.kind === "reuse") {
      assert.deepEqual(result.output, { ok: true });
    }
  });

  it("returns exact orchestration_invariant_failed when digest changes", () => {
    const result = evaluateLocalIdempotencyCacheHit({
      record: {
        keyVersion: "1",
        activityName: "prepareWorkspace",
        executionScopeKey: SCOPE,
        canonicalInputDigest: DIGEST_A,
        output: { ok: true },
      },
      currentCanonicalInputDigest: DIGEST_B,
    });
    assert.equal(result.kind, "orchestration_invariant_failed");
    assert.notEqual(result.kind, "artifact_digest_mismatch");
  });

  it("never classifies same-key digest mismatch as artifact_digest_mismatch", () => {
    const result = evaluateLocalIdempotencyCacheHit({
      record: {
        keyVersion: "1",
        activityName: "prepareWorkspace",
        executionScopeKey: SCOPE,
        canonicalInputDigest: DIGEST_A,
        output: { reused: false },
      },
      currentCanonicalInputDigest: DIGEST_B,
    });
    assert.equal(result.kind, "orchestration_invariant_failed");
    assert.equal(
      "artifact_digest_mismatch" in result ? true : false,
      false,
    );
  });

  it("treats distinct ExecutionScopeKeys from distinct correlations as different scopes", () => {
    const scopeA = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
    });
    const scopeB = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    });
    assert.notEqual(scopeA, scopeB);

    const recordA = {
      keyVersion: "1" as const,
      activityName: "prepareWorkspace",
      executionScopeKey: scopeA,
      canonicalInputDigest: DIGEST_A,
      output: { scope: "A" },
    };
    const hitA = evaluateLocalIdempotencyCacheHit({
      record: recordA,
      currentCanonicalInputDigest: DIGEST_A,
    });
    assert.equal(hitA.kind, "reuse");

    // Distinct scope keys are not interchangeable: a record for scopeA must not
    // be treated as belonging to scopeB by callers (store isolation is TA007;
    // derivation collision is forbidden here).
    assert.notEqual(recordA.executionScopeKey, scopeB);
  });

  it("treats distinct namespaces as different ExecutionScopeKeys", () => {
    const scopeDev = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
    });
    const scopeOther = deriveExecutionScopeKey({
      namespace: "other-namespace",
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
    });
    assert.notEqual(scopeDev, scopeOther);
  });
});
