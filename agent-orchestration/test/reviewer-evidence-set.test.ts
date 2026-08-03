import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decodeEvidenceSetDigest } from "../src/decode/digests.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import {
  composeReviewerEvidenceSet,
  digestReviewerEvidenceSetPayload,
} from "../src/validate/evidence-set.js";
import { canonicalizeReviewerEvidenceSetPayloadV1 } from "../src/validate/canonicalize.js";
import { validateImplementationReport } from "../src/validate/implementation-report.js";
import {
  binding,
  makeExecutorBlockedInput,
  makePassedValidationInput,
  memoryReader,
} from "./helpers/ta006-fixtures.js";

describe("ReviewerEvidenceSet (TA006)", () => {
  it("23. same payload → same digest (deterministic)", () => {
    const a = binding("r1", "bytes-a");
    const b = binding("r2", "bytes-b");
    const first = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [a, b],
    });
    const second = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [a, b],
    });
    assert.equal(first.digest, second.digest);
    decodeEvidenceSetDigest(first.digest);
  });

  it("24. permuting evidence items changes digest (AC-ORCH-147)", () => {
    const a = binding("r1", "bytes-a");
    const b = binding("r2", "bytes-b");
    const ordered = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [a, b],
    });
    const permuted = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [b, a],
    });
    assert.notEqual(ordered.digest, permuted.digest);
  });

  it("25. duplicate binding rejected (AC-ORCH-148)", () => {
    const a = binding("r1", "bytes-a");
    assert.throws(
      () =>
        digestReviewerEvidenceSetPayload({
          schemaVersion: "reviewer-evidence-set/1",
          items: [a, a],
        }),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("26. binding ref change changes digest", () => {
    const a = binding("r1", "same-bytes");
    const b = binding("r2", "same-bytes");
    // Force same digest, different ref.
    const left = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [a],
    });
    const right = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [{ ref: b.ref, digest: a.digest }],
    });
    assert.notEqual(left.digest, right.digest);
  });

  it("27. binding digest change changes digest", () => {
    const a = binding("r1", "bytes-a");
    const b = binding("r1", "bytes-b");
    const left = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [a],
    });
    const right = digestReviewerEvidenceSetPayload({
      schemaVersion: "reviewer-evidence-set/1",
      items: [b],
    });
    assert.notEqual(left.digest, right.digest);
  });

  it("28. executor-blocked evidence order is stable", async () => {
    const { input, store } = makeExecutorBlockedInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    assert.equal(result.source.kind, "executor_blocked");
    if (result.source.kind !== "executor_blocked") {
      return;
    }
    const items = result.reviewerEvidenceSet.payload.items;
    assert.equal(items[0]?.ref, result.report.ref);
    assert.equal(items[1]?.ref, result.source.blockerEvidence.ref);
    assert.equal(
      items[2]?.ref,
      result.source.workspaceMeasurement.measurement.ref,
    );
    const recomposed = composeReviewerEvidenceSet({
      report: result.report,
      source: result.source,
    });
    assert.equal(recomposed.digest, result.reviewerEvidenceSet.digest);
  });

  it("29. caller cannot supply/rewrite evidence digest as authority", async () => {
    const { input, store } = makePassedValidationInput();
    const result = await validateImplementationReport(
      input,
      memoryReader(store),
    );
    const forged = decodeEvidenceSetDigest(`sha256:${"f".repeat(64)}`);
    // Workflow-style rewrite of digest without recomputing payload is detectable:
    // recomputed digest from payload must match stored digest.
    const recomputed = digestReviewerEvidenceSetPayload(
      result.reviewerEvidenceSet.payload,
    );
    assert.equal(recomputed.digest, result.reviewerEvidenceSet.digest);
    assert.notEqual(forged, result.reviewerEvidenceSet.digest);
  });

  it("digest is not self-referential", () => {
    const a = binding("r1", "bytes-a");
    const payload = {
      schemaVersion: "reviewer-evidence-set/1" as const,
      items: [a] as const,
    };
    const set = digestReviewerEvidenceSetPayload(payload);
    const canonical = canonicalizeReviewerEvidenceSetPayloadV1(set.payload);
    const parsed = JSON.parse(canonical) as Record<string, unknown>;
    // Payload may contain ArtifactBinding.digest fields, but must not embed
    // the EvidenceSetDigest of the envelope (no self-reference).
    assert.equal("digest" in parsed, false);
    assert.notEqual(canonical.includes(set.digest), true);
    decodeEvidenceSetDigest(set.digest);
  });
});
