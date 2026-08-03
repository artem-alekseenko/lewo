import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { DecodeError } from "../src/decode/errors.js";
import { decodeFailedResult } from "../src/decode/results.js";

const SCOPE = "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ";
const DIGEST =
  "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

describe("FailedResult.failureEvidence decoding", () => {
  it("accepts valid ArtifactBinding", () => {
    const result = decodeFailedResult({
      outcome: "failed",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      attempts: 0,
      workflowFailureCode: "orchestration_invariant_failed",
      failureEvidence: { ref: "fail-ev-1", digest: DIGEST },
    });
    assert.equal(result.outcome, "failed");
    assert.ok(result.failureEvidence);
    assert.equal(result.failureEvidence.ref, "fail-ev-1");
  });

  it("accepts absent failureEvidence", () => {
    const result = decodeFailedResult({
      outcome: "failed",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      attempts: 0,
      workflowFailureCode: "artifact_digest_mismatch",
    });
    assert.equal(result.failureEvidence, undefined);
  });

  it("rejects bare artifact reference", () => {
    assert.throws(
      () =>
        decodeFailedResult({
          outcome: "failed",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          attempts: 0,
          workflowFailureCode: "artifact_digest_mismatch",
          failureEvidence: "bare-ref",
        }),
      DecodeError,
    );
  });

  it("rejects failureEvidenceRef field", () => {
    assert.throws(
      () =>
        decodeFailedResult({
          outcome: "failed",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          attempts: 0,
          workflowFailureCode: "artifact_digest_mismatch",
          failureEvidenceRef: "bare-ref",
        }),
      DecodeError,
    );
  });

  it("rejects malformed/missing digest on binding", () => {
    assert.throws(
      () =>
        decodeFailedResult({
          outcome: "failed",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          attempts: 0,
          workflowFailureCode: "artifact_digest_mismatch",
          failureEvidence: { ref: "fail-ev-1" },
        }),
      DecodeError,
    );
  });
});
