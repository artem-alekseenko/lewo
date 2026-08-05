import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { DecodeError } from "../src/decode/errors.js";
import {
  decodeValidatedAcceptedReview,
  decodeValidatedBlockedReview,
  decodeValidatedChangesRequiredReview,
  decodeValidatedReviewResult,
} from "../src/decode/review.js";
import {
  decodeValidatedBlockedImplementationReport,
  decodeValidatedCompletedImplementationReport,
  decodeValidatedImplementationReport,
} from "../src/decode/validation.js";
import {
  decodeExternalBlockedResult,
  decodeReadyForCommitResult,
  decodeRunTaskResult,
} from "../src/decode/results.js";

const DIGEST =
  "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DIGEST2 =
  "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const AUTH =
  "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const EVIDENCE =
  "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const SNAP =
  "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
const SCOPE = "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ";
const TREE = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CORR = "01234567-89ab-4cde-8901-23456789abcd";

function binding(ref: string, digest = DIGEST) {
  return { ref, digest };
}

function evidenceSet() {
  return {
    payload: {
      schemaVersion: "reviewer-evidence-set/1",
      items: [binding("ev-1")],
    },
    digest: EVIDENCE,
  };
}

function passedSource() {
  return {
    kind: "validation",
    validationKind: "passed",
    validationResult: binding("val-1"),
    treeRevision: TREE,
  };
}

function blockedExternalSource(
  codes: string[] = ["external_prerequisite"],
) {
  return {
    kind: "validation",
    validationKind: "blocked_external",
    validationResult: binding("val-1"),
    treeRevision: TREE,
    externalBlockCodes: codes,
  };
}

function completedImpl(overrides: Record<string, unknown> = {}) {
  return {
    status: "completed",
    report: binding("report-1"),
    executionScopeKey: SCOPE,
    taskKey: "demo-task",
    reportTaskId: "T006",
    requestCorrelationId: CORR,
    logicalImplementationAttempt: 0,
    source: passedSource(),
    validatedTreeRevision: TREE,
    reviewerEvidenceSet: evidenceSet(),
    policyVersion: "1.0.0",
    schemaVersion: "implementation-report/1",
    ...overrides,
  };
}

function blockedImpl(overrides: Record<string, unknown> = {}) {
  return {
    status: "blocked",
    report: binding("report-1"),
    executionScopeKey: SCOPE,
    taskKey: "demo-task",
    reportTaskId: "T006",
    requestCorrelationId: CORR,
    logicalImplementationAttempt: 0,
    source: blockedExternalSource(),
    validatedTreeRevision: TREE,
    reviewerEvidenceSet: evidenceSet(),
    policyVersion: "1.0.0",
    schemaVersion: "implementation-report/1",
    declaredExternalBlockCodes: ["external_prerequisite"],
    ...overrides,
  };
}

function reviewProvenance(overrides: Record<string, unknown> = {}) {
  return {
    review: binding("review-1"),
    executionScopeKey: SCOPE,
    reviewedEvidenceSetDigest: EVIDENCE,
    reviewedImplementationReport: binding("report-1"),
    reviewedTreeRevision: TREE,
    reviewedSnapshotId: "snap-1",
    reviewedSnapshotContentDigest: SNAP,
    reviewedSnapshotAuthorizationDigest: AUTH,
    taskKey: "demo-task",
    requestCorrelationId: CORR,
    logicalReviewAttempt: 0,
    renderAttempt: 0,
    policyVersion: "1.0.0",
    schemaVersion: "review-result/1",
    blockingFindingCount: 0,
    ...overrides,
  };
}

describe("ValidatedReviewResult decoding", () => {
  it("accepts accepted without codes", () => {
    const result = decodeValidatedAcceptedReview({
      verdict: "accepted",
      ...reviewProvenance(),
    });
    assert.equal(result.verdict, "accepted");
  });

  it("rejects accepted review + externalBlockCodes", () => {
    assert.throws(
      () =>
        decodeValidatedReviewResult({
          verdict: "accepted",
          ...reviewProvenance(),
          externalBlockCodes: ["external_prerequisite"],
        }),
      DecodeError,
    );
  });

  it("rejects changes_required review + externalBlockCodes", () => {
    assert.throws(
      () =>
        decodeValidatedChangesRequiredReview({
          verdict: "changes_required",
          ...reviewProvenance(),
          externalBlockCodes: ["environment_unavailable"],
        }),
      DecodeError,
    );
  });

  it("rejects blocked review without codes", () => {
    assert.throws(
      () =>
        decodeValidatedBlockedReview({
          verdict: "blocked",
          ...reviewProvenance(),
        }),
      DecodeError,
    );
  });

  it("rejects blocked review with empty codes", () => {
    assert.throws(
      () =>
        decodeValidatedBlockedReview({
          verdict: "blocked",
          ...reviewProvenance(),
          externalBlockCodes: [],
        }),
      DecodeError,
    );
  });

  it("rejects blocked review with duplicate / noncanonical / unknown codes", () => {
    assert.throws(
      () =>
        decodeValidatedBlockedReview({
          verdict: "blocked",
          ...reviewProvenance(),
          externalBlockCodes: ["external_prerequisite", "external_prerequisite"],
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeValidatedBlockedReview({
          verdict: "blocked",
          ...reviewProvenance(),
          externalBlockCodes: ["normative_conflict", "external_prerequisite"],
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeValidatedBlockedReview({
          verdict: "blocked",
          ...reviewProvenance(),
          externalBlockCodes: ["not_a_real_code"],
        }),
      DecodeError,
    );
  });

  it("accepts blocked review with canonical codes", () => {
    const result = decodeValidatedBlockedReview({
      verdict: "blocked",
      ...reviewProvenance({ blockingFindingCount: 1 }),
      externalBlockCodes: ["external_prerequisite"],
    });
    assert.equal(result.verdict, "blocked");
    assert.deepEqual(result.externalBlockCodes, ["external_prerequisite"]);
  });
});

describe("ValidatedImplementationReport decoding", () => {
  it("accepts completed with passed source", () => {
    const result = decodeValidatedCompletedImplementationReport(completedImpl());
    assert.equal(result.status, "completed");
  });

  it("rejects completed validated implementation + codes", () => {
    assert.throws(
      () =>
        decodeValidatedImplementationReport(
          completedImpl({
            declaredExternalBlockCodes: ["external_prerequisite"],
          }),
        ),
      DecodeError,
    );
  });

  it("rejects completed validated implementation + blocked source", () => {
    assert.throws(
      () =>
        decodeValidatedImplementationReport(
          completedImpl({ source: blockedExternalSource() }),
        ),
      DecodeError,
    );
  });

  it("rejects blocked validated implementation without codes", () => {
    const value = blockedImpl();
    delete (value as { declaredExternalBlockCodes?: unknown })
      .declaredExternalBlockCodes;
    assert.throws(
      () => decodeValidatedBlockedImplementationReport(value),
      DecodeError,
    );
  });

  it("rejects blocked validated implementation + passed source", () => {
    assert.throws(
      () =>
        decodeValidatedBlockedImplementationReport(
          blockedImpl({ source: passedSource() }),
        ),
      DecodeError,
    );
  });

  it("rejects blocked source codes inconsistent with declared codes", () => {
    assert.throws(
      () =>
        decodeValidatedBlockedImplementationReport(
          blockedImpl({
            source: blockedExternalSource(["environment_unavailable"]),
            declaredExternalBlockCodes: ["external_prerequisite"],
          }),
        ),
      DecodeError,
    );
  });

  it("accepts blocked with matching blocked-external source", () => {
    const result = decodeValidatedBlockedImplementationReport(blockedImpl());
    assert.equal(result.status, "blocked");
  });
});

describe("ReadyForCommit / ExternalBlocked structural decode", () => {
  it("valid ReadyForCommitResult shape → decode succeeds", () => {
    const result = decodeReadyForCommitResult({
      outcome: "ready_for_commit",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: CORR,
      attempts: 1,
      implementation: completedImpl(),
      review: { verdict: "accepted", ...reviewProvenance() },
      acceptedRevision: TREE,
    });
    assert.equal(result.outcome, "ready_for_commit");
    assert.equal(result.implementation.status, "completed");
    assert.equal(result.review.verdict, "accepted");
  });

  it("valid ExternalBlockedResult shape → decode succeeds", () => {
    const result = decodeExternalBlockedResult({
      outcome: "blocked",
      kind: "external",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: CORR,
      attempts: 1,
      implementation: blockedImpl(),
      review: {
        verdict: "blocked",
        ...reviewProvenance({ blockingFindingCount: 1 }),
        externalBlockCodes: ["external_prerequisite"],
      },
      externalBlockCodes: ["external_prerequisite"],
    });
    assert.equal(result.outcome, "blocked");
    assert.equal(result.kind, "external");
  });

  it("decodeRunTaskResult covers ready_for_commit and external blocked", () => {
    const ready = decodeRunTaskResult({
      outcome: "ready_for_commit",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: CORR,
      attempts: 1,
      implementation: completedImpl(),
      review: { verdict: "accepted", ...reviewProvenance() },
      acceptedRevision: TREE,
    });
    assert.equal(ready.outcome, "ready_for_commit");

    const blocked = decodeRunTaskResult({
      outcome: "blocked",
      kind: "external",
      executionScopeKey: SCOPE,
      taskKey: "demo-task",
      requestCorrelationId: CORR,
      attempts: 1,
      implementation: blockedImpl(),
      review: {
        verdict: "blocked",
        ...reviewProvenance({ blockingFindingCount: 1 }),
        externalBlockCodes: ["external_prerequisite"],
      },
      externalBlockCodes: ["external_prerequisite"],
    });
    assert.equal(blocked.outcome, "blocked");
    if (blocked.outcome === "blocked") {
      assert.equal(blocked.kind, "external");
    }
  });

  it("invalid Ready/External discriminated combinations → reject", () => {
    assert.throws(
      () =>
        decodeReadyForCommitResult({
          outcome: "ready_for_commit",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: CORR,
          attempts: 1,
          implementation: blockedImpl(),
          review: { verdict: "accepted", ...reviewProvenance() },
          acceptedRevision: TREE,
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        decodeReadyForCommitResult({
          outcome: "ready_for_commit",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: CORR,
          attempts: 1,
          implementation: completedImpl(),
          review: {
            verdict: "blocked",
            ...reviewProvenance(),
            externalBlockCodes: ["external_prerequisite"],
          },
          acceptedRevision: TREE,
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        decodeExternalBlockedResult({
          outcome: "blocked",
          kind: "external",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: CORR,
          attempts: 1,
          implementation: completedImpl(),
          review: {
            verdict: "blocked",
            ...reviewProvenance(),
            externalBlockCodes: ["external_prerequisite"],
          },
          externalBlockCodes: ["external_prerequisite"],
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        decodeExternalBlockedResult({
          outcome: "blocked",
          kind: "external",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: CORR,
          attempts: 1,
          implementation: blockedImpl(),
          review: { verdict: "accepted", ...reviewProvenance() },
          externalBlockCodes: ["external_prerequisite"],
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        decodeExternalBlockedResult({
          outcome: "blocked",
          kind: "external",
          executionScopeKey: SCOPE,
          taskKey: "demo-task",
          requestCorrelationId: CORR,
          attempts: 1,
          implementation: blockedImpl(),
          review: {
            verdict: "blocked",
            ...reviewProvenance(),
            externalBlockCodes: ["external_prerequisite"],
          },
          externalBlockCodes: [],
        }),
      DecodeError,
    );

    // unused DIGEST2 keeps fixture digests distinct for future extensions
    assert.notEqual(DIGEST, DIGEST2);
  });
});
