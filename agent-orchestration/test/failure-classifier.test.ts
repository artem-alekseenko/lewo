import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { classifyTerminalFailure } from "../src/pure/failure-classifier.js";

describe("terminal failure classifier precedence", () => {
  it("digest only", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: true,
        reviewRevisionMismatch: false,
        orchestrationInvariantFailed: false,
      }),
      "artifact_digest_mismatch",
    );
  });

  it("revision only", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: false,
        reviewRevisionMismatch: true,
        orchestrationInvariantFailed: false,
      }),
      "review_revision_mismatch",
    );
  });

  it("invariant only", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: false,
        reviewRevisionMismatch: false,
        orchestrationInvariantFailed: true,
      }),
      "orchestration_invariant_failed",
    );
  });

  it("digest + revision → digest", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: true,
        reviewRevisionMismatch: true,
        orchestrationInvariantFailed: false,
      }),
      "artifact_digest_mismatch",
    );
  });

  it("digest + invariant → digest", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: true,
        reviewRevisionMismatch: false,
        orchestrationInvariantFailed: true,
      }),
      "artifact_digest_mismatch",
    );
  });

  it("revision + invariant → revision", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: false,
        reviewRevisionMismatch: true,
        orchestrationInvariantFailed: true,
      }),
      "review_revision_mismatch",
    );
  });

  it("all three → digest", () => {
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: true,
        reviewRevisionMismatch: true,
        orchestrationInvariantFailed: true,
      }),
      "artifact_digest_mismatch",
    );
  });
});
