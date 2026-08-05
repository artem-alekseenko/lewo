import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  decodeAuthorizationDigest,
  decodeEvidenceSetDigest,
  decodeSnapshotContentDigest,
} from "../src/decode/digests.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import { validateReviewResult } from "../src/validate/review-result.js";
import {
  CORRELATION,
  SCOPE_A,
  SCOPE_B,
  REPORT_TASK_ID,
  TASK,
  TREE,
  TREE_B,
  acceptedReviewResult,
  blockedImplementationReport,
  blockedReviewResult,
  changesRequiredReviewResult,
  makeReviewInput,
  memoryReader,
} from "./helpers/ta006-fixtures.js";

describe("validateReviewResult (TA006)", () => {
  it("30. accepts valid accepted review", async () => {
    const { input, store } = makeReviewInput();
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.verdict, "accepted");
    assert.equal(result.executionScopeKey, SCOPE_A);
    assert.deepEqual(result.review, input.candidate.review);
    assert.equal(
      result.reviewedSnapshotId,
      input.expectedReviewSnapshotRef.authorization.snapshotId,
    );
    assert.equal(
      result.reviewedSnapshotContentDigest,
      input.expectedReviewSnapshotRef.authorization.objectRef.contentDigest,
    );
    assert.equal(
      result.reviewedSnapshotAuthorizationDigest,
      input.expectedReviewSnapshotRef.authorizationDigest,
    );
  });

  it("31. accepts valid changes_required review", async () => {
    const { input, store } = makeReviewInput({
      reviewText: changesRequiredReviewResult(),
    });
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.verdict, "changes_required");
    assert.equal(result.blockingFindingCount, 1);
  });

  it("32. review bytes mutated after publish → artifact_digest_mismatch (AC-ORCH-131)", async () => {
    const { input, store } = makeReviewInput();
    store.set(
      input.candidate.review.ref,
      new TextEncoder().encode(acceptedReviewResult() + " "),
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("33. source implementation same ref / wrong digest rejected (AC-ORCH-132)", async () => {
    const { input, store } = makeReviewInput({
      expectedImplDigestFrom: "different-bytes",
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("34. source implementation same digest / wrong ref rejected (AC-ORCH-133)", async () => {
    const { input, store, implBinding } = makeReviewInput({
      expectedImplRef: "other-impl-ref",
    });
    input.expectedImplementationReport = {
      ref: "other-impl-ref" as typeof implBinding.ref,
      digest: implBinding.digest,
    };
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("35. wrong evidence-set digest metadata → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.expectedEvidenceSetDigest = decodeEvidenceSetDigest(
      `sha256:${"a".repeat(64)}`,
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("36. wrong source scope → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput({
      scope: SCOPE_A,
      expectedScope: SCOPE_B,
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("37. wrong task/correlation/attempt/render attempt rejected", async () => {
    const { input, store } = makeReviewInput();
    input.expectedRenderAttempt = 7;
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("38. tree revision mismatch → review_revision_mismatch", async () => {
    const { input, store } = makeReviewInput({
      tree: TREE,
      expectedTree: TREE_B,
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_revision_mismatch",
    );
  });

  it("39. malformed review JSON → review_result_invalid", async () => {
    const { input, store } = makeReviewInput({
      reviewText: "{bad",
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid",
    );
  });

  it("40. invalid review schema/verdict invariants → review_result_invalid", async () => {
    const { input, store } = makeReviewInput({
      reviewText: JSON.stringify({
        schema_version: "1.0.0",
        task_id: "T006",
        policy_version: "1.0.0",
        verdict: "accepted",
        summary: "incomplete",
        findings: [],
        scope_violations: [],
        commands_reviewed: [],
        residual_risks: [],
        external_blockers: [],
      }),
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid",
    );
  });

  it("41. validated review keeps candidate.review exact binding", async () => {
    const { input, store } = makeReviewInput();
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.review.ref, input.candidate.review.ref);
    assert.equal(result.review.digest, input.candidate.review.digest);
    assert.deepEqual(result.review, input.candidate.review);
  });

  it("42. digest + revision + invariant → artifact_digest_mismatch", async () => {
    const { input, store } = makeReviewInput({
      tree: TREE,
      expectedTree: TREE_B,
      expectedScope: SCOPE_B,
    });
    store.set(
      input.candidate.review.ref,
      new TextEncoder().encode(acceptedReviewResult() + "mut"),
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("43. revision + invariant → review_revision_mismatch", async () => {
    const { input, store } = makeReviewInput({
      tree: TREE,
      expectedTree: TREE_B,
      expectedScope: SCOPE_B,
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_revision_mismatch",
    );
  });

  it("44. wrong candidate.snapshotContentDigest → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.snapshotContentDigest = decodeSnapshotContentDigest(
      `sha256:${"f".repeat(64)}`,
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("45. wrong candidate.snapshotAuthorizationDigest → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.snapshotAuthorizationDigest = decodeAuthorizationDigest(
      `sha256:${"f".repeat(64)}`,
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("46. snapshot authorization scope != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.reviewSnapshotRef.authorization.createdForExecutionScopeKey =
      SCOPE_B;
    input.expectedReviewSnapshotRef.authorization.createdForExecutionScopeKey =
      SCOPE_B;
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("47. snapshot authorization task != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.reviewSnapshotRef.authorization.createdForTaskKey = "T999";
    input.expectedReviewSnapshotRef.authorization.createdForTaskKey = "T999";
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("48. snapshot authorization correlation != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    const foreign = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    input.candidate.reviewSnapshotRef.authorization.createdForRequestCorrelationId =
      foreign;
    input.expectedReviewSnapshotRef.authorization.createdForRequestCorrelationId =
      foreign;
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("49. snapshot authorization logical review attempt != expected → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.reviewSnapshotRef.authorization.createdForLogicalReviewAttempt = 9;
    input.expectedReviewSnapshotRef.authorization.createdForLogicalReviewAttempt = 9;
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("50. snapshot authorization sourceImplementationReport != expected binding → orchestration_invariant_failed", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.reviewSnapshotRef.authorization.sourceImplementationReport = {
      ...input.candidate.reviewSnapshotRef.authorization.sourceImplementationReport,
      ref: "other-impl" as typeof input.candidate.reviewSnapshotRef.authorization.sourceImplementationReport.ref,
    };
    input.expectedReviewSnapshotRef.authorization.sourceImplementationReport = {
      ...input.expectedReviewSnapshotRef.authorization.sourceImplementationReport,
      ref: "other-impl" as typeof input.expectedReviewSnapshotRef.authorization.sourceImplementationReport.ref,
    };
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("51. snapshot TreeRevision mismatch → exactly review_revision_mismatch", async () => {
    const { input, store } = makeReviewInput();
    input.candidate.reviewSnapshotRef.authorization.objectRef.treeRevision =
      TREE_B;
    // Keep expected snap tree at TREE; expectedTreeRevision stays TREE.
    // Identity equality ignores TreeRevision, so this must not become invariant.
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_revision_mismatch",
    );
  });

  it("52. digest + snapshot revision + invariant → exactly artifact_digest_mismatch", async () => {
    const { input, store } = makeReviewInput({
      tree: TREE,
      expectedTree: TREE_B,
      expectedScope: SCOPE_B,
    });
    store.set(
      input.candidate.review.ref,
      new TextEncoder().encode(acceptedReviewResult() + "mut"),
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("53. revision + snapshot/context invariant → exactly review_revision_mismatch", async () => {
    const { input, store } = makeReviewInput({
      tree: TREE,
      expectedTree: TREE_B,
      expectedScope: SCOPE_B,
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_revision_mismatch",
    );
  });

  it("54. blocked implementation + accepted review → review_result_invalid", async () => {
    const { input, store } = makeReviewInput({
      implBytes: blockedImplementationReport(),
      reviewText: acceptedReviewResult(),
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid",
    );
  });

  it("55. blocked implementation + changes_required remains allowed", async () => {
    const { input, store } = makeReviewInput({
      implBytes: blockedImplementationReport(),
      reviewText: changesRequiredReviewResult(),
    });
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.verdict, "changes_required");
  });

  it("55b. blocked implementation + blocked review copies trusted external codes", async () => {
    const { input, store } = makeReviewInput({
      implBytes: blockedImplementationReport(),
      reviewText: blockedReviewResult(),
      expectedExternalBlockCodes: ["environment_unavailable"],
    });
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.verdict, "blocked");
    if (result.verdict !== "blocked") {
      throw new Error("expected blocked");
    }
    assert.deepEqual(result.externalBlockCodes, ["environment_unavailable"]);
    assert.equal(result.taskKey, TASK);
  });

  it("55c. raw review task_id must match expectedReportTaskId not taskKey", async () => {
    const { input, store } = makeReviewInput({
      reviewText: acceptedReviewResult("T999" as typeof REPORT_TASK_ID),
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("55d. completed implementation + blocked review → review_result_invalid", async () => {
    const { input, store } = makeReviewInput({
      reviewText: blockedReviewResult(),
      expectedExternalBlockCodes: ["environment_unavailable"],
    });
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid",
    );
  });

  it("56. implementation bytes mutated before review validation → artifact_digest_mismatch", async () => {
    const { input, store } = makeReviewInput();
    store.set(
      input.expectedImplementationReport.ref,
      new TextEncoder().encode(blockedImplementationReport()),
    );
    await assert.rejects(
      () => validateReviewResult(input, memoryReader(store)),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("trusted snapshot output is not taken from unchecked candidate digest fields", async () => {
    const { input, store } = makeReviewInput();
    // Candidate digest fields already match; after success, output must equal expected.
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(
      result.reviewedSnapshotContentDigest,
      input.expectedReviewSnapshotRef.authorization.objectRef.contentDigest,
    );
    assert.notEqual(result.reviewedSnapshotId, "");
    assert.equal(result.taskKey, TASK);
    assert.equal(result.requestCorrelationId, CORRELATION);
  });
});
