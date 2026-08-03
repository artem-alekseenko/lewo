import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { classifyTerminalFailure } from "../src/pure/failure-classifier.js";

/**
 * Full precedence matrix (FR-ORCH-095):
 * artifact_digest_mismatch > review_revision_mismatch > orchestration_invariant_failed
 *
 * Authorization payload/hash mismatch against AuthorizationDigest is a digest
 * signal (AC-ORCH-126 / FM-ORCH-030) — never remapped to orchestration_invariant_failed.
 */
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

  it("authorization digest mismatch signal classifies as artifact_digest_mismatch", () => {
    // Producer sets artifactDigestMismatch when authorization payload rehash
    // ≠ AuthorizationDigest (FR-ORCH-095 / FR-ORCH-113). Precedence must not
    // collapse this into orchestration_invariant_failed even if both fire.
    assert.equal(
      classifyTerminalFailure({
        artifactDigestMismatch: true,
        reviewRevisionMismatch: false,
        orchestrationInvariantFailed: true,
      }),
      "artifact_digest_mismatch",
    );
  });
});
