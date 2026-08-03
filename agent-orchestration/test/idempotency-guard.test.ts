import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decodeActivityInputDigest } from "../src/decode/digests.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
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
  });
});
